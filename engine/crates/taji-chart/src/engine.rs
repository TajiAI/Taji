use jiff::tz::TimeZone;

use taji_chart_objects::ChartObjectState;
use taji_types::ohlcv::OHLCV;
use taji_types::px;

use crate::time_format::TimeFormatter;
use crate::viewport::Viewport;

pub const DEFAULT_GUTTER_WIDTH: f64 = 100.0;
pub const DEFAULT_GUTTER_HEIGHT: f64 = 50.0;

/// Floor, in physical pixels, that every chart-extent computation in this
/// engine clamps to — the drawable area left after the gutters are taken out
/// of the pane rect. Named so another crate can cite the constraint.
///
/// **The clamp is not free — it is why the floor needs a name.** A pane rect
/// too short to pay for its own gutters does not shrink the chart below this
/// value; it makes the engine *claim height it was not given* and overdraw.
/// Any producer that hands `resize` a rect smaller than the pane's real extent
/// (see [`ChartEngine::resize`]) must therefore check that
/// `height − gutter_height` is still at least `MIN_CHART_EXTENT_PX` before
/// subtracting anything, and hand over the full rect when the check fails.
/// `taji-pane-layout`'s chart-bottom reserve
/// (`PaneLayout::set_chart_bottom_reserve_px`) is derived from exactly this
/// inequality — it is the one consumer, and it imports this constant rather
/// than restating the number.
pub const MIN_CHART_EXTENT_PX: f64 = 100.0;

/// Why [`ChartEngine::set_visible_time_window`] refused to navigate
/// (the explicit-navigation seam).
///
/// The seam REJECTS instead of clamping: an agent that asks for a window the
/// loaded data cannot show must learn the truth (and the available extent) so
/// it can self-correct — a silently clamped viewport would answer "applied"
/// for a view the model did not request. The same contract serves the
/// checkpoint-restore executor (a boundary whose window no longer resolves is
/// a counted failure, not a silent half-restore) and the frozen historical
/// panes (which reuse this seam).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum VisibleRangeError {
    /// The engine has no bars at all — nothing to navigate.
    #[error("no bars loaded — nothing to navigate")]
    NoData,
    /// The requested window is not fully inside the loaded data extent
    /// (first-bar time ..= last-bar time, UTC seconds). Carries the extent so
    /// the caller's rejection is model-actionable.
    #[error("window outside the loaded data extent [{data_start_utc}, {data_end_utc}] UTC seconds")]
    OutOfExtent {
        data_start_utc: i64,
        data_end_utc: i64,
    },
    /// The window is inside the extent but contains no bars (it falls
    /// entirely within a session gap — overnight, weekend, holiday).
    #[error("window contains no bars (falls in a session gap)")]
    NoBarsInWindow,
    /// The window spans more bars than the visible ceiling
    /// (`MAX_VISIBLE_BARS` — the same cap [`ChartEngine::zoom_time`]
    /// enforces against sub-pixel candle crush).
    #[error("window spans {bars} bars; at most {max} can be visible at once")]
    TooManyBars { bars: usize, max: usize },
}

fn next_bars_rev() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// The chart engine: bars, viewport, indicators and sub-pane layout.
///
/// Positions are in physical pixels.
pub struct ChartEngine {
    bars: Vec<OHLCV>,
    /// Moves at every write of `bars`, so a reader holding a copy of them
    /// (the wire tree's `Arc<[Bar]>`) knows when the copy is stale. Drawn
    /// from one process-wide counter, so a pane's replacement engine never
    /// repeats its predecessor's rev.
    bars_rev: u64,
    /// Moves when the history is set or merged, not when the last bar moves
    /// or a bar is pushed after it: while it holds, a copy of the bars is
    /// still the bars but for its own last one and what came after. From the
    /// same counter as `bars_rev`.
    history_rev: u64,
    viewport: Viewport,
    /// Right gutter width in physical pixels.
    gutter_width: f64,
    /// Bottom gutter height in physical pixels; `PaneLayout` sizes
    /// `chart_region_rect` off it.
    gutter_height: f64,
    /// **Per-pane** display timezone: the wire serves it per pane.
    /// Default: America/New_York.
    ///
    /// Not workspace-, session-, or `PaneLayout`-global: the timezone picker
    /// sets only the FOCUSED pane's engine (`App::popover_target_pane`), and
    /// the boot restore is the sole fan-out — so a pane created at runtime
    /// keeps the default regardless of what the user last selected.
    /// (`taji-pane-layout` owns no `display_tz` field at all.)
    ///
    /// Say FOCUSED or DESIGNATED PRIMARY here, never "active" — the codebase
    /// has both concepts (`PaneLayout::active_pane` vs
    /// `Session::primary_chart_pane_id`). Canonical model:
    /// `taji_chart::time_format`'s module doc.
    display_tz: TimeZone,
    /// Per-symbol exchange timezone. Drives `zoom_to_latest_day` session
    /// math and the session-shading boundaries. Default: America/New_York
    /// (US equities). Set via `set_exchange_tz` when the active symbol changes.
    exchange_tz: TimeZone,
    /// Closed-state of the most recent bar in `bars`. Set `true` by
    /// every path that writes a bar known to be closed (`append_bar`,
    /// `merge_historical`, `set_data`); set `false` by
    /// `update_bar` for same-time refinements. `update_bar`'s
    /// regression guard reads this to enforce the invariant:
    /// once a period is closed, an in-progress snapshot for the same
    /// time is dropped — a closed bar NEVER regresses to in-progress.
    ///
    /// The store's upsert enforces this at the 1m layer; this field
    /// enforces it at paths that bypass the store (Daily+, test fakes, future providers).
    ///
    /// Defaults to `false` (empty chart → nothing to regress).
    last_bar_is_closed: bool,
    /// Viewport is the deterministic output of `zoom_to_latest_day` and has
    /// not been disturbed by user pan/zoom.
    ///
    /// Set `true` at the end of `zoom_to_latest_day`. Cleared by `pan_time`,
    /// `zoom_time`, `viewport_mut`, and `set_data` (callers that want the
    /// auto-anchor re-run `zoom_to_latest_day` themselves).
    ///
    /// Read by `resize`: if true, `resize` re-runs `zoom_to_latest_day` so a
    /// width change refits to the same semantic bounds (`idx_min..idx_max`)
    /// at the new width instead of preserving the old `x_scale`. This fixes
    /// startup-width-jitter drift where the first width differs slightly
    /// between launches, `zoom_to_latest_day` binds `x_scale` to that transient
    /// width, then a later resize changes `viewport.width` without refitting —
    /// leaving the leftmost visible bar position width-dependent across runs.
    auto_anchored_to_latest: bool,
    /// Chart objects (indicators, annotations, future agent proposals).
    chart_objects: ChartObjectState,
    /// Prices `auto_fit_price` must keep on screen alongside the visible
    /// bars — a plan leg's stop/target or a working order. Sorted +
    /// deduped by [`Self::set_price_pins`] so re-fit only fires on a real
    /// change.
    price_pins: Vec<f64>,
}

impl ChartEngine {
    /// Create a chart engine. `width`/`height` are the full window physical pixel
    /// dimensions. The viewport is inset by axis gutter sizes.
    pub fn new(width: f64, height: f64) -> Self {
        let gw = DEFAULT_GUTTER_WIDTH;
        let gh = DEFAULT_GUTTER_HEIGHT;
        let chart_w = (width - gw).max(MIN_CHART_EXTENT_PX);
        let chart_h = (height - gh).max(MIN_CHART_EXTENT_PX);
        Self {
            bars: Vec::new(),
            bars_rev: next_bars_rev(),
            history_rev: next_bars_rev(),
            viewport: Viewport::fit(0.0, 1.0, 0.0, 1.0, chart_w, chart_h),
            gutter_width: gw,
            gutter_height: gh,
            display_tz: TimeZone::get("America/New_York").expect("tzdb has America/New_York"),
            exchange_tz: TimeZone::get("America/New_York").expect("tzdb has America/New_York"),
            last_bar_is_closed: false,
            auto_anchored_to_latest: false,
            chart_objects: ChartObjectState::new(),
            price_pins: Vec::new(),
        }
    }

    pub fn set_display_tz(&mut self, tz: TimeZone) {
        self.display_tz = tz;
    }

    pub fn display_tz(&self) -> TimeZone {
        self.display_tz.clone()
    }
    pub fn exchange_tz(&self) -> TimeZone {
        self.exchange_tz.clone()
    }

    /// Check whether the viewport's left edge is within `prefetch_buffer_bars`
    /// of `bars[0]`, signalling that a deep-history prefetch should be triggered.
    ///
    /// Returns `Some(bars[0].time)` when prefetch is warranted — the fence the
    /// pipeline's deep-history load reads back from. Returns `None` when the
    /// viewport is far enough from the left edge that no prefetch is needed, or
    /// when `bars` is empty.
    ///
    /// The X-axis is bar-index space (not timestamp), so the check uses the
    /// floating-point index range from `viewport.visible_time_range()`.
    pub fn leftmost_visible_gap(&self, prefetch_buffer_bars: usize) -> Option<i64> {
        if self.bars.is_empty() {
            return None;
        }
        let (idx_min, _) = self.viewport.visible_time_range();
        if idx_min >= prefetch_buffer_bars as f64 {
            return None;
        }
        Some(self.bars[0].time)
    }

    pub fn set_data(&mut self, bars: Vec<OHLCV>) {
        // Reset auto-anchor — new series invalidates any prior semantic
        // anchor; callers that want `zoom_to_latest_day` re-run it explicitly.
        self.auto_anchored_to_latest = false;
        self.bars_rev = next_bars_rev();
        self.history_rev = next_bars_rev();
        if bars.is_empty() {
            self.bars = bars;
            self.last_bar_is_closed = false;
            return;
        }
        // Parquet / historical bars are authoritative-closed by the
        // provider boundary. Mark the last bar closed so a subsequent
        // in-progress `update_bar` for the same time is dropped by
        // the regression guard.
        self.last_bar_is_closed = true;

        self.bars = bars;
        self.fit_viewport();
    }

    /// Merge bars before the tail into the series: a scroll-back's older
    /// chunk, or a gap's fill, whose bar replaces a held one at its time (a
    /// bucket re-folded with the minute it missed). Preserves the viewport
    /// position so the user's view doesn't jump.
    pub fn merge_historical(&mut self, historical: Vec<OHLCV>) {
        if historical.is_empty() {
            return;
        }
        if self.bars.is_empty() {
            self.set_data(historical);
            return;
        }

        // Remember viewport anchor so we can restore position after merge
        let anchor_time = self.bars.last().map(|b| b.time);
        let old_count = self.bars.len();

        let mut combined = historical;
        let held = std::mem::take(&mut self.bars);
        let seam = held.first().map_or(i64::MAX, |b| b.time);
        // A piece wholly before the held bars, in order, is prepended: its cost
        // is its own length. Its bar at the seam replaces the held one.
        if combined.is_sorted_by(|a, b| a.time < b.time)
            && combined.last().is_some_and(|b| b.time <= seam)
        {
            let skip = usize::from(combined.last().is_some_and(|b| b.time == seam));
            combined.extend_from_slice(&held[skip..]);
        } else {
            // Incoming first: stable sort + dedup_by_key keeps the first
            // occurrence of a time.
            combined.extend(held);
            combined.sort_by_key(|b| b.time);
            combined.dedup_by_key(|b| b.time);
        }

        let new_count = combined.len();
        self.bars = combined;
        self.bars_rev = next_bars_rev();
        self.history_rev = next_bars_rev();
        // Every bar is before the tail, so `last_bar_is_closed` is not touched.

        // Restore viewport: shift the x-offset so the same bars stay on screen.
        // The merge prepended (new_count - old_count) bars, which shifts all
        // existing bar indices rightward by that amount. Shift left by that
        // many bars (negative dx in screen space) to keep the same bars visible.
        let prepended = new_count.saturating_sub(old_count);
        if prepended > 0 && anchor_time.is_some() {
            let dx = -(prepended as f64 * self.viewport.x_scale);
            self.viewport.pan(dx, 0.0);
        }

        self.auto_fit_price();
    }

    /// Most recent bar in the series, if any. Used by snapshot tooling to
    /// surface `current_price` / `time_max` without exposing the full
    /// `bars` slice's stale region. Hot callers should use `bars()` directly.
    pub fn last_bar(&self) -> Option<&OHLCV> {
        self.bars.last()
    }

    /// Index range of bars currently visible in the viewport, as
    /// `[start, end_exclusive]`. Returns `[0, 0]` when the chart is empty
    /// or zoomed off-data. The X-axis is index-based per `fit_viewport`,
    /// so this is a direct clip — no time-search.
    pub fn viewport_bar_range(&self) -> [u32; 2] {
        let (start, end) = self.visible_bar_range();
        [start as u32, end as u32]
    }

    /// The first and last bar whose centre is inside the chart area, the price
    /// gutter excluded: the window [`Self::set_visible_time_window`] framed,
    /// read back exactly. `None` when no bar is in it.
    pub fn window_bars(&self) -> Option<(usize, usize)> {
        let last = self.bars.len().checked_sub(1)? as f64;
        let chart_w = (self.viewport.width - self.gutter_width).max(0.0);
        let (a, b) = (
            self.viewport.screen_to_time(0.0),
            self.viewport.screen_to_time(chart_w),
        );
        let start = a.min(b).ceil().max(0.0);
        let end = a.max(b).floor().min(last);
        (start <= end).then_some((start as usize, end as usize))
    }

    pub fn viewport(&self) -> &Viewport {
        &self.viewport
    }

    /// Pan the chart along the time axis by `dx` screen pixels.
    /// Price auto-fits to the visible bars.
    #[cfg(test)]
    fn pan_time(&mut self, dx: f64) {
        self.viewport.pan(dx, 0.0);
        self.clamp_time_bounds();
        self.auto_fit_price();
        self.auto_anchored_to_latest = false;
    }

    /// The **explicit-navigation seam** (
    /// `chart.set_visible_range`): zoom-to-fit the UTC-seconds window
    /// `[start_utc, end_utc]` so every bar inside it is fully visible, with
    /// half a bar of padding each side and the price axis auto-fit to the
    /// window's bars (the [`Self::zoom_to_latest_day`] fit pattern).
    ///
    /// Consumers: the agent's `chart.set_visible_range` nav tool, the
    /// checkpoint-restore executor's viewport-only rebind (the boundary
    /// [`VisibleRangeSnapshot`]'s `[start_utc, end_utc]` round-trips through
    /// here), and the frozen historical panes:
    /// a window-anchored zoom-to-fit reveal is exactly this call.
    ///
    /// **Validation, never clamping.** The window must lie fully inside the
    /// loaded data extent and resolve to ≥ 1 bar within the
    /// visible ceiling; otherwise a typed [`VisibleRangeError`] (carrying the
    /// extent) comes back and the viewport is untouched — no
    /// silently-different view. Inverted
    /// bounds are normalized defensively (the ingest gate rejects
    /// `start > end` for agent callers); `start == end` is a legal single-bar
    /// window — exactly what a boundary snapshot of a one-bar viewport holds.
    ///
    /// Capture note: [`Self::viewport_bar_range`]'s floor/ceil clip is
    /// deliberately generous (partially-visible edge bars count), so a
    /// boundary captured FROM this window may report one extra bar per edge.
    /// Applying that capture here shows a slightly wider window — a
    /// monotone, ≤ 1-bar-per-edge widening, never a drift loop the user can
    /// perceive.
    ///
    /// Releases `auto_anchored_to_latest` (explicit navigation, like every
    /// pan/zoom).
    ///
    /// [`VisibleRangeSnapshot`]: taji_chart_objects::VisibleRangeSnapshot
    ///
    /// # Errors
    /// See [`VisibleRangeError`] — no-data / out-of-extent (with the extent) /
    /// gap-only window / over the `MAX_VISIBLE_BARS` ceiling.
    pub fn set_visible_time_window(
        &mut self,
        start_utc: i64,
        end_utc: i64,
    ) -> Result<(), VisibleRangeError> {
        let (Some(first), Some(last)) = (self.bars.first(), self.bars.last()) else {
            return Err(VisibleRangeError::NoData);
        };
        let (data_start_utc, data_end_utc) = (first.time, last.time);
        let (lo, hi) = if start_utc <= end_utc {
            (start_utc, end_utc)
        } else {
            (end_utc, start_utc)
        };
        if lo < data_start_utc || hi > data_end_utc {
            return Err(VisibleRangeError::OutOfExtent {
                data_start_utc,
                data_end_utc,
            });
        }
        // First bar at-or-after `lo`; last bar at-or-before `hi`. Both
        // partition points are in range by the extent check above
        // (`lo <= last.time` and `hi >= first.time`).
        let i0 = self.bars.partition_point(|b| b.time < lo);
        let i1 = self.bars.partition_point(|b| b.time <= hi) - 1;
        if i0 > i1 {
            return Err(VisibleRangeError::NoBarsInWindow);
        }
        let bars_in_window = i1 - i0 + 1;
        if bars_in_window > Self::MAX_VISIBLE_BARS {
            return Err(VisibleRangeError::TooManyBars {
                bars: bars_in_window,
                max: Self::MAX_VISIBLE_BARS,
            });
        }

        // The zoom_to_latest_day fit pattern: index-space X over the chart
        // area (gutter excluded), price auto-fit to the window's bars with
        // 5% padding. Half a bar each side keeps the edge candles fully
        // on-screen.
        let chart_width = (self.viewport.width - self.gutter_width).max(MIN_CHART_EXTENT_PX);
        let idx_min = i0 as f64 - 0.5;
        let idx_max = i1 as f64 + 0.5;
        let mut price_min = f64::INFINITY;
        let mut price_max = f64::NEG_INFINITY;
        for bar in &self.bars[i0..=i1] {
            price_min = price_min.min(px::to_f64(bar.low));
            price_max = price_max.max(px::to_f64(bar.high));
        }
        let price_pad = (price_max - price_min) * 0.05;
        self.viewport = Viewport::fit(
            idx_min,
            idx_max,
            price_min - price_pad,
            price_max + price_pad,
            chart_width,
            self.viewport.height,
        );
        // Viewport::fit set width to chart_width — restore full window width
        // so the gutter renders correctly (same as zoom_to_latest_day).
        self.viewport.width = chart_width + self.gutter_width;
        self.auto_anchored_to_latest = false;
        Ok(())
    }

    /// Maximum number of bars visible at once. Prevents extreme zoom-out
    /// that crushes candles to sub-pixel width and tanks GPU performance.
    ///
    /// `pub` because the frozen-window validation at the
    /// agent dispatch seam pre-checks a requested window's estimated bar
    /// count against this SAME ceiling (one source of truth), so a window
    /// the reveal seam would refuse with [`VisibleRangeError::TooManyBars`]
    /// is rejected before any load is spawned.
    pub const MAX_VISIBLE_BARS: usize = 2000;

    /// Zoom the time axis by `scale_x`, anchored at screen position `anchor_x`.
    /// Price auto-fits to the visible bars.
    /// `scale_x > 1.0` = zoom in (bars get wider), `< 1.0` = zoom out.
    #[cfg(test)]
    fn zoom_time(&mut self, scale_x: f64, anchor_x: f64) {
        // Clamp scale_x to prevent zooming out beyond MAX_VISIBLE_BARS.
        // x_scale = pixels per bar. chart_width / x_scale = visible bars.
        // So min x_scale = chart_width / MAX_VISIBLE_BARS.
        let clamped = if !self.bars.is_empty() {
            let chart_width = (self.viewport.width - self.gutter_width).max(MIN_CHART_EXTENT_PX);
            let min_scale = chart_width / Self::MAX_VISIBLE_BARS as f64;
            let proposed = self.viewport.x_scale * scale_x;
            if proposed < min_scale {
                min_scale / self.viewport.x_scale // clamp to exactly MAX_VISIBLE_BARS
            } else {
                scale_x
            }
        } else {
            scale_x
        };

        self.viewport.zoom(clamped, 1.0, anchor_x, 0.0);
        self.clamp_time_bounds();
        self.auto_fit_price();
        self.auto_anchored_to_latest = false;
    }

    /// Prevent scrolling past the data bounds.
    /// X-axis is index-based: first bar = index 0, last bar = index len-1.
    #[cfg(test)]
    fn clamp_time_bounds(&mut self) {
        if self.bars.is_empty() {
            return;
        }
        let vp = &self.viewport;
        let first_x = vp.time_to_screen(0.0);
        let last_x = vp.time_to_screen((self.bars.len() - 1) as f64);

        if first_x > vp.width {
            self.viewport.x_offset -= first_x - vp.width;
        } else if last_x < 0.0 {
            self.viewport.x_offset -= last_x;
        }
    }

    /// Refit the Y axis (price scale) to show all bars in the current visible
    /// time range, with 5% padding above and below.
    ///
    /// Called after every zoom/pan operation to keep prices auto-scaled
    /// (the default behavior).
    fn auto_fit_price(&mut self) {
        let (start, end) = self.visible_bar_range();
        if start >= end {
            return;
        }

        let mut price_min = f64::INFINITY;
        let mut price_max = f64::NEG_INFINITY;
        for bar in &self.bars[start..end] {
            price_min = price_min.min(px::to_f64(bar.low));
            price_max = price_max.max(px::to_f64(bar.high));
        }
        // A plan leg or working order outside the visible bars still widens
        // the fit so it lands on screen (bars drive the fit; pins widen it —
        // an empty-bars pane returns above, before this loop runs).
        for &pin in &self.price_pins {
            if pin.is_finite() {
                price_min = price_min.min(pin);
                price_max = price_max.max(pin);
            }
        }

        let price_range = price_max - price_min;
        if price_range <= 0.0 {
            return;
        }

        let price_pad = price_range * 0.05;
        let padded_min = price_min - price_pad;
        let padded_max = price_max + price_pad;
        let padded_range = padded_max - padded_min;

        self.viewport.y_scale = -self.viewport.height / padded_range;
        self.viewport.y_offset = -padded_max * self.viewport.y_scale;
    }

    /// Set the prices `auto_fit_price` must keep on screen and re-fit if
    /// they changed. Sorted + deduped first: the caller's collection order
    /// is not stable, and re-fitting on a reorder would fight a manual zoom.
    pub fn set_price_pins(&mut self, mut pins: Vec<f64>) {
        pins.sort_by(f64::total_cmp);
        pins.dedup();
        if self.price_pins != pins {
            self.price_pins = pins;
            self.auto_fit_price();
        }
    }

    pub fn bars(&self) -> &[OHLCV] {
        &self.bars
    }

    /// Moves whenever [`Self::bars`] changes; no two engines share a rev, so
    /// an equal rev means the same bars.
    pub fn bars_rev(&self) -> u64 {
        self.bars_rev
    }

    /// Moves whenever [`Self::bars`] change but by a write of the last bar or
    /// a push after it (a forming tick, a bar closing, a late correction); no
    /// two engines share one. A reader holding a copy keeps all but its last
    /// bar while this holds, and the same count means the same bar times.
    pub fn history_rev(&self) -> u64 {
        self.history_rev
    }

    /// False while the last bar is still forming (`update_bar` moves it).
    pub fn last_bar_is_closed(&self) -> bool {
        self.last_bar_is_closed
    }

    /// Marks the last bar in progress, so `update_bar` moves it: a load whose
    /// newest period is still forming, which `set_data` marks
    /// closed.
    pub fn reopen_tail(&mut self) {
        self.last_bar_is_closed = false;
    }

    /// Apply a streaming update for the in-progress (current) candle.
    ///
    /// Each call is a full OHLCV snapshot. Cases:
    /// - **Empty bars**: push as the first bar.
    /// - **`bar.time < last.time`**: stale, drop.
    /// - **`bar.time == last.time`**: same period — overwrite the in-progress bar.
    /// - **`bar.time > last.time`**: a new period started — the previous bar is
    ///   implicitly closed; append `bar` as the new in-progress bar. (Without
    ///   this branch we'd overwrite the previous closed bar — the bug that caused
    ///   today's daily candle to clobber yesterday's close.)
    ///
    /// Auto-fits price axis to keep new highs/lows visible.
    pub fn update_bar(&mut self, bar: OHLCV) {
        let Some(last) = self.bars.last() else {
            self.bars.push(bar);
            self.bars_rev = next_bars_rev();
            self.last_bar_is_closed = false;
            self.fit_viewport();

            self.auto_fit_price();
            return;
        };
        if bar.time < last.time {
            return; // stale
        }
        if bar.time == last.time {
            // Regression guard:
            // if the existing bar at this time was written as
            // closed (parquet set_data, append_bar,
            // merge_historical), drop the incoming in-progress
            // snapshot. A closed period NEVER regresses to
            // in-progress — the provider's wire format cannot
            // distinguish "late correction" from "fresh tick", so
            // stability over drift is the safer default.
            if self.last_bar_is_closed {
                return;
            }
            *self.bars.last_mut().unwrap() = bar;
            self.bars_rev = next_bars_rev();
            // Stays in-progress.
            self.last_bar_is_closed = false;
        } else {
            // New period started; previous bar is now final.
            self.bars.push(bar);
            self.bars_rev = next_bars_rev();
            // The new appended bar is in-progress (update_bar
            // semantics). The prior bar is implicitly closed, but
            // we only track the TAIL's state — and the tail is now
            // the new in-progress bar.
            self.last_bar_is_closed = false;
        }
        self.auto_fit_price();
    }

    /// Append a closed (finalized) bar from streaming.
    ///
    /// Cases:
    /// - **`bar.time < last.time`**: stale, drop.
    /// - **`bar.time == last.time`**: late correction (RH resends closed bars
    ///   with adjusted volume up to ~30s post-close). Overwrite to keep the
    ///   most recent snapshot.
    /// - **`bar.time > last.time`**: new closed bar — append.
    ///
    /// Does not refit the time axis — the viewport stays where the user left it.
    pub fn append_bar(&mut self, bar: OHLCV) {
        let Some(last) = self.bars.last() else {
            self.bars.push(bar);
            self.bars_rev = next_bars_rev();
            self.last_bar_is_closed = true;
            self.fit_viewport();

            self.auto_fit_price();
            return;
        };
        if bar.time < last.time {
            return; // stale
        }
        if bar.time == last.time {
            // Late correction
            *self.bars.last_mut().unwrap() = bar;
        } else {
            self.bars.push(bar);
        }
        self.bars_rev = next_bars_rev();
        // Closed bar: regression guard now blocks any subsequent
        // `update_bar` at this time.
        self.last_bar_is_closed = true;

        self.auto_fit_price();
    }

    /// Switch displayed timeframe. Full bar replacement + viewport reset.
    pub fn set_timeframe(&mut self, bars: Vec<OHLCV>) {
        self.set_data(bars);
    }

    /// Zoom the viewport to show only the latest trading day.
    ///
    /// For intraday data, finds the most recent `exchange_tz` midnight and
    /// shows all bars from there onward. Provides a comfortable density of
    /// 60–200 visible bars. For very short timeframes with few bars in the
    /// latest day, falls back to showing the last 100 bars.
    ///
    /// "Latest day" is exchange-relative (NYSE midnight for US equities, TSE
    /// midnight for Tokyo, etc.) — DST-aware via `jiff`.
    pub fn zoom_to_latest_day(&mut self) {
        if self.bars.len() < 2 {
            return;
        }

        let last_bar = self.bars.last().unwrap();
        // UTC instant of the most recent exchange-TZ midnight relative to the
        // last bar. Replaces the buggy hardcoded ET offset arithmetic.
        let last_day_utc =
            TimeFormatter::new(self.exchange_tz.clone()).session_midnight(last_bar.time);

        // Find the first bar on the latest ET day
        let day_start_idx = self
            .bars
            .iter()
            .rposition(|b| b.time < last_day_utc)
            .map(|i| i + 1)
            .unwrap_or(0);

        let bars_in_day = self.bars.len() - day_start_idx;

        // Ensure we show enough bars for context (at least 30, at most all-of-day)
        let visible_start = if bars_in_day < 30 {
            self.bars.len().saturating_sub(100)
        } else {
            day_start_idx
        };

        // Refit viewport to chart area (excluding gutter) with right padding for live candle
        let chart_width = (self.viewport.width - self.gutter_width).max(MIN_CHART_EXTENT_PX);
        let idx_min = visible_start as f64 - 0.5;
        let idx_max = self.bars.len() as f64 + 5.0;

        let mut price_min = f64::INFINITY;
        let mut price_max = f64::NEG_INFINITY;
        for bar in &self.bars[visible_start..] {
            price_min = price_min.min(px::to_f64(bar.low));
            price_max = price_max.max(px::to_f64(bar.high));
        }
        let price_pad = (price_max - price_min) * 0.05;

        self.viewport = Viewport::fit(
            idx_min,
            idx_max,
            price_min - price_pad,
            price_max + price_pad,
            chart_width,
            self.viewport.height,
        );
        // Viewport::fit sets width to chart_width — restore full window width
        // so the gutter renders correctly. The x_scale/x_offset are already correct.
        self.viewport.width = chart_width + self.gutter_width;
        self.auto_anchored_to_latest = true;
    }

    /// Whether the viewport is still the load's [`Self::zoom_to_latest_day`] fit: no range set since.
    #[must_use]
    pub fn auto_anchored_to_latest(&self) -> bool {
        self.auto_anchored_to_latest
    }

    /// The chart PLOTTING AREA's right edge in bar-index space: excludes the
    /// price-gutter band, matching the `chart_width` `zoom_to_latest_day` fits to.
    fn visible_right_edge_idx(&self) -> f64 {
        let chart_w = (self.viewport.width - self.gutter_width).max(0.0);
        self.viewport.screen_to_time(chart_w)
    }

    /// Call AFTER a data-advancing mutation (the `BarUpdate`
    /// append stream) with `bars_before` captured immediately before it. When
    /// the net-new bars land past the visible right edge and the viewport is
    /// still the output of [`Self::zoom_to_latest_day`], it re-runs it;
    /// a viewport the user has moved (`auto_anchored_to_latest == false`)
    /// stays, and in-place overwrites or bars inside the window move nothing.
    pub fn edge_follow_advance(&mut self, bars_before: usize) {
        let len = self.bars.len();
        if len <= bars_before {
            return;
        }
        let last_idx = (len - 1) as f64;
        if last_idx > self.visible_right_edge_idx() && self.auto_anchored_to_latest {
            self.zoom_to_latest_day();
        }
    }

    pub fn gutter_height(&self) -> f64 {
        self.gutter_height
    }

    // ── Event-scoped apply API ────────────────────────
    //
    // Event-scoped entry points that `ChartPane::handle_event`
    // dispatches `PaneEvent` variants into. Each method reports the dirty
    // scope it produced (or, for methods whose dirty scope is hard-coded
    // at the call-site, returns unit); `DirtyReasons` is `#[must_use]`
    // so dropping the return value is a compile-time warning.

    /// Update pane bounds from a workspace-dispatched `PaneEvent::Resize(rect)`.
    ///
    /// `rect` is the **chart-region rect** in **window-space physical
    /// pixels** — the region of the pane this engine may draw into. It is
    /// computed by `PaneLayout::recompute_and_dispatch_resizes`, which is the
    /// sole producer of `PaneEvent::Resize`.
    ///
    /// **It is not necessarily the full pane rect.** `PaneLayout` may reserve a strip at the
    /// bottom of a chart pane's tile for chrome the engine does not draw — see
    /// `PaneLayout::set_chart_bottom_reserve_px` for the model and the
    /// suppression rule; do not restate it here. The shipped macOS app runs
    /// with a non-zero reserve, so the
    /// two genuinely differ there; where the reserve is zero they are
    /// identical. Either way the UNITS below are the same — the reserve is a
    /// height, not a coordinate system:
    /// - `ChartEngine::viewport` (physical-pixel extent)
    /// - `PaneLayout::on_window_resized` bounds
    ///
    /// Converts the region's physical extent to chart-area physical extent by
    /// subtracting `self.gutter_width`/`self.gutter_height`, clamped at
    /// [`MIN_CHART_EXTENT_PX`] (same floor as `ChartEngine::new`). The clamp means a rect too short for its own
    /// gutters silently becomes overdraw, so the producer — not this method —
    /// owns the check that keeps the handed-over rect payable.
    /// `rect.x`/`rect.y` remain ignored — `viewport` is pane-local; pane-in-
    /// window placement is a `PaneLayout` concern, and the reserve is
    /// bottom-anchored so the origin is unaffected either way.
    ///
    /// `Rect` is physical pixels, matching the physical-pixel
    /// convention used throughout the layout pipeline, so
    /// `PaneLayout::on_window_resized(chart_viewport_physical)` flows
    /// through to `engine.resize` without a double-scale bug on Retina.
    pub fn resize(&mut self, rect: crate::pane::Rect) {
        self.viewport.width = (f64::from(rect.width) - self.gutter_width).max(MIN_CHART_EXTENT_PX);
        let total_h = (f64::from(rect.height) - self.gutter_height).max(MIN_CHART_EXTENT_PX);
        self.viewport.height = total_h;
        // Auto-anchor refit. While the viewport is the deterministic output of
        // `zoom_to_latest_day` (no pan/zoom since), a width change must refit
        // to the same semantic bounds (`idx_min..idx_max`) at the new width,
        // not preserve the stale `x_scale`. Without this, startup size
        // jitter causes the leftmost visible bar to drift between launches.
        // Exits this mode on the first user pan/zoom so the
        // "wider window shows more history" behavior takes over.
        if self.auto_anchored_to_latest && self.bars.len() >= 2 {
            self.zoom_to_latest_day();
        }
    }

    // ── end event-scoped apply API ─────────────────────

    /// Borrow the chart-objects state — the heterogeneous trait-object map +
    /// spatial index + undo stack that
    /// [`ChartCommand`][taji_chart_objects::ChartCommand] mutations target.
    ///
    /// Read-only access for hit-test callers (`spatial_index.objects_near`
    /// for cursor-radius queries that future annotation primitives consume).
    /// Mutations route through `ChartCommand::apply` against the engine's
    /// private `&mut` borrow (not exposed yet — mutation API ships alongside
    /// the picker dispatch path).
    #[must_use]
    pub fn chart_objects(&self) -> &ChartObjectState {
        &self.chart_objects
    }

    /// Mutable access to the chart-objects state for command dispatch.
    pub fn chart_objects_mut(&mut self) -> &mut ChartObjectState {
        &mut self.chart_objects
    }

    // ── Private ─────────────────────────────────────────────────────

    /// Fit viewport to show all bars. X-axis is INDEX-BASED (not time-based)
    /// to eliminate overnight/weekend gaps in intraday data.
    fn fit_viewport(&mut self) {
        let idx_min = -0.5; // half-bar padding left
        let idx_max = (self.bars.len() as f64) - 0.5; // half-bar padding right

        let mut price_min = f64::INFINITY;
        let mut price_max = f64::NEG_INFINITY;
        for bar in &self.bars {
            price_min = price_min.min(px::to_f64(bar.low));
            price_max = price_max.max(px::to_f64(bar.high));
        }
        let price_pad = (price_max - price_min) * 0.05;

        self.viewport = Viewport::fit(
            idx_min,
            idx_max,
            price_min - price_pad,
            price_max + price_pad,
            self.viewport.width,
            self.viewport.height,
        );
    }

    /// Visible bar range from the index-based viewport. Direct index clip — no search needed.
    pub fn visible_bar_range(&self) -> (usize, usize) {
        let (idx_min, idx_max) = self.viewport.visible_time_range(); // X-axis is index space
        let start = (idx_min.floor() as isize).max(0) as usize;
        let end = ((idx_max.ceil() as usize) + 1).min(self.bars.len());
        (start, end)
    }
}

#[cfg(test)]
mod tests {
    use rust_decimal::Decimal;

    use super::*;

    fn d(v: f64) -> Decimal {
        taji_types::px::from_f64(v).unwrap()
    }

    fn rev_bar(time: i64) -> OHLCV {
        OHLCV {
            time,
            open: d(1.0),
            high: d(1.0),
            low: d(1.0),
            close: d(1.0),
            volume: d(1.0),
            ..OHLCV::default()
        }
    }

    /// Runs `write` on an engine holding bars at 60 and 120 and says which
    /// revs moved, `(bars_rev, history_rev)`; reading the bars in between must
    /// move neither.
    fn moves_rev(write: impl FnOnce(&mut ChartEngine)) -> (bool, bool) {
        let mut engine = ChartEngine::new(800.0, 600.0);
        engine.set_data(vec![rev_bar(60), rev_bar(120)]);
        let before = (engine.bars_rev(), engine.history_rev());
        let _ = (
            engine.bars().len(),
            engine.last_bar(),
            engine.viewport_bar_range(),
        );
        assert_eq!(
            (engine.bars_rev(), engine.history_rev()),
            before,
            "a read moves no rev"
        );
        write(&mut engine);
        (
            engine.bars_rev() != before.0,
            engine.history_rev() != before.1,
        )
    }

    /// Both revs of an empty engine moved by `write`.
    fn moves_empty(write: impl FnOnce(&mut ChartEngine)) -> (bool, bool) {
        let mut empty = ChartEngine::new(800.0, 600.0);
        let before = (empty.bars_rev(), empty.history_rev());
        write(&mut empty);
        (
            empty.bars_rev() != before.0,
            empty.history_rev() != before.1,
        )
    }

    const BOTH: (bool, bool) = (true, true);
    /// A write at the tail: the last bar, or a bar after it.
    const TAIL: (bool, bool) = (true, false);
    const NEITHER: (bool, bool) = (false, false);

    /// A rev is one engine's bars as one write left them: a write moves both,
    /// one at the tail `bars_rev` alone and a dropped one neither, and no
    /// other engine holds it, the same bars held or not.
    #[test]
    fn a_rev_names_one_engines_bars_as_of_one_write() {
        for (case, moved, want) in [
            (
                "set_data",
                moves_rev(|e| e.set_data(vec![rev_bar(60)])),
                BOTH,
            ),
            (
                "set_data, a clear",
                moves_rev(|e| e.set_data(Vec::new())),
                BOTH,
            ),
            (
                "set_timeframe",
                moves_rev(|e| e.set_timeframe(vec![rev_bar(60)])),
                BOTH,
            ),
            (
                "merge_historical, an older bar",
                moves_rev(|e| e.merge_historical(vec![rev_bar(0)])),
                BOTH,
            ),
            (
                "merge_historical, no bars",
                moves_rev(|e| e.merge_historical(Vec::new())),
                NEITHER,
            ),
            (
                "merge_historical, into an empty engine",
                moves_empty(|e| e.merge_historical(vec![rev_bar(0)])),
                BOTH,
            ),
            (
                "update_bar, the forming bar moves",
                moves_rev(|e| {
                    e.reopen_tail();
                    e.update_bar(rev_bar(120))
                }),
                TAIL,
            ),
            (
                "update_bar, a new period",
                moves_rev(|e| e.update_bar(rev_bar(180))),
                TAIL,
            ),
            (
                "update_bar, a stale bar",
                moves_rev(|e| e.update_bar(rev_bar(0))),
                NEITHER,
            ),
            (
                "update_bar, a closed tail",
                moves_rev(|e| e.update_bar(rev_bar(120))),
                NEITHER,
            ),
            (
                "update_bar, the first bar",
                moves_empty(|e| e.update_bar(rev_bar(60))),
                TAIL,
            ),
            (
                "append_bar, a late correction",
                moves_rev(|e| e.append_bar(rev_bar(120))),
                TAIL,
            ),
            (
                "append_bar, a new bar",
                moves_rev(|e| e.append_bar(rev_bar(180))),
                TAIL,
            ),
            (
                "append_bar, a stale bar",
                moves_rev(|e| e.append_bar(rev_bar(0))),
                NEITHER,
            ),
            (
                "append_bar, the first bar",
                moves_empty(|e| e.append_bar(rev_bar(60))),
                TAIL,
            ),
        ] {
            assert_eq!(moved, want, "{case}");
        }

        let mut a = ChartEngine::new(800.0, 600.0);
        let mut b = ChartEngine::new(800.0, 600.0);
        assert_ne!(a.bars_rev(), b.bars_rev(), "two empty engines");
        assert_ne!(a.history_rev(), b.history_rev(), "two empty engines");
        a.set_data(vec![rev_bar(60)]);
        b.set_data(vec![rev_bar(60)]);
        assert_ne!(a.bars_rev(), b.bars_rev(), "two of the same bars");
        assert_ne!(a.history_rev(), b.history_rev(), "two of the same bars");
    }

    /// An older piece is prepended, its bar at the seam replacing the held
    /// one; a piece overlapping the held bars merges by time, incoming first;
    /// a series set whole, on this timeframe or another, leaves none of them.
    #[test]
    fn a_piece_joins_the_held_bars_by_time_where_a_whole_series_replaces_them() {
        let bar = |time: i64, close: f64| OHLCV {
            time,
            open: d(close),
            high: d(close),
            low: d(close),
            close: d(close),
            volume: d(1.0),
            ..OHLCV::default()
        };
        let mut engine = ChartEngine::new(800.0, 600.0);
        engine.set_data((10..20).map(|t| bar(t * 60, 1.0)).collect());
        engine.merge_historical((5..=10).map(|t| bar(t * 60, 2.0)).collect());
        let times: Vec<i64> = engine.bars().iter().map(|b| b.time).collect();
        assert_eq!(times, (5..20).map(|t| t * 60).collect::<Vec<_>>());
        assert_eq!(
            engine.bars()[5].close,
            d(2.0),
            "the seam's bar is the piece's"
        );
        assert_eq!(engine.bars()[6].close, d(1.0));

        engine.merge_historical(vec![bar(12 * 60, 3.0), bar(3 * 60, 3.0)]);
        let times: Vec<i64> = engine.bars().iter().map(|b| b.time).collect();
        assert_eq!(
            times,
            [3].into_iter()
                .chain(5..20)
                .map(|t| t * 60)
                .collect::<Vec<_>>()
        );
        assert_eq!(
            engine.bars()[8].close,
            d(3.0),
            "an overlap's bar replaces the held one"
        );

        engine.set_data(sample_bars());
        assert_eq!(engine.bars().len(), 5);

        // Switch to a different timeframe with 3 bars
        let weekly_bars = vec![
            OHLCV {
                time: 1735084800,
                open: d(32.0),
                high: d(36.5),
                low: d(31.5),
                close: d(35.5),
                volume: d(50_000_000.0),
                vwap: None,
                ..OHLCV::default()
            },
            OHLCV {
                time: 1735689600,
                open: d(35.5),
                high: d(38.0),
                low: d(34.0),
                close: d(37.0),
                volume: d(45_000_000.0),
                vwap: None,
                ..OHLCV::default()
            },
            OHLCV {
                time: 1736294400,
                open: d(37.0),
                high: d(39.5),
                low: d(36.0),
                close: d(38.5),
                volume: d(55_000_000.0),
                vwap: None,
                ..OHLCV::default()
            },
        ];
        engine.set_timeframe(weekly_bars);

        assert_eq!(engine.bars().len(), 3);
        assert_eq!(engine.bars()[0].time, 1735084800);
    }

    /// A plan leg's stop priced outside the visible bars would pin at the
    /// pane edge with no way to reach it — `set_price_pins` widens
    /// `auto_fit_price` so it lands on screen. The caller collects pins from
    /// a `HashMap`, so their order is not stable — `set_price_pins` must
    /// normalize before comparing, or a same-set reorder looks like a change
    /// and re-fits on every call.
    #[test]
    fn price_pins_widen_the_price_fit_and_a_reorder_of_them_does_not_refit() {
        let mut engine = ChartEngine::new(800.0, 600.0);
        let bars: Vec<OHLCV> = (0..5)
            .map(|i| OHLCV {
                time: 1735689600 + i * 86_400,
                open: d(100.0 + i as f64),
                high: d(100.0 + i as f64 + 1.0),
                low: d(100.0 + i as f64),
                close: d(100.0 + i as f64),
                volume: d(1_000_000.0),
                vwap: None,
                ..OHLCV::default()
            })
            .collect();
        engine.set_data(bars);
        let height = engine.viewport().height;

        // Before the pin: 90.0 is below the fitted [100, 105] range (lower
        // price = higher screen y), so it maps past the bottom of the pane.
        let y_before = engine.viewport().price_to_screen(90.0);
        assert!(
            !(0.0..=height).contains(&y_before),
            "90.0 is off-screen before the pin: {y_before} vs [0, {height}]"
        );

        engine.set_price_pins(vec![90.0]);
        let y = engine.viewport().price_to_screen(90.0);
        assert!(
            (0.0..=height).contains(&y),
            "the pinned price is on screen: {y} vs [0, {height}]"
        );

        engine.set_price_pins(vec![90.0, 95.0]);
        engine.zoom_time(1.0, 0.0);

        // A sentinel a real re-fit would overwrite — nothing auto_fit_price
        // computes from these bars/pins lands anywhere near it.
        engine.viewport.y_scale = -1234.5;
        engine.viewport.y_offset = 6789.0;

        engine.set_price_pins(vec![95.0, 90.0]);
        assert_eq!(engine.viewport().y_scale, -1234.5, "no re-fit ran");
        assert_eq!(engine.viewport().y_offset, 6789.0, "no re-fit ran");

        engine.set_price_pins(vec![95.0]);
        assert_ne!(engine.viewport().y_scale, -1234.5, "another set re-fits");
    }

    fn sample_bars() -> Vec<OHLCV> {
        vec![
            OHLCV {
                time: 1735689600,
                open: d(33.20),
                high: d(34.10),
                low: d(32.80),
                close: d(33.90),
                volume: d(8_500_000.0),
                vwap: None,
                ..OHLCV::default()
            },
            OHLCV {
                time: 1735776000,
                open: d(33.90),
                high: d(35.20),
                low: d(33.50),
                close: d(34.80),
                volume: d(9_200_000.0),
                vwap: None,
                ..OHLCV::default()
            },
            OHLCV {
                time: 1735862400,
                open: d(34.80),
                high: d(36.10),
                low: d(34.50),
                close: d(35.90),
                volume: d(11_000_000.0),
                vwap: None,
                ..OHLCV::default()
            },
            OHLCV {
                time: 1735948800,
                open: d(35.90),
                high: d(36.50),
                low: d(35.00),
                close: d(35.20),
                volume: d(7_800_000.0),
                vwap: None,
                ..OHLCV::default()
            },
            OHLCV {
                time: 1736035200,
                open: d(35.20),
                high: d(35.80),
                low: d(34.60),
                close: d(35.50),
                volume: d(6_500_000.0),
                vwap: None,
                ..OHLCV::default()
            },
        ]
    }

    // ── Incremental update tests ──────────────────────────

    /// A door a streamed bar comes in by.
    type Write = fn(&mut ChartEngine, OHLCV);

    /// An engine's bars once it held `held`, its last bar closed unless
    /// `reopened`, and `write` took each of `bars` in turn.
    fn streamed(held: &[OHLCV], reopened: bool, write: Write, bars: &[OHLCV]) -> Vec<OHLCV> {
        let mut engine = ChartEngine::new(800.0, 600.0);
        engine.set_data(held.to_vec());
        if reopened {
            engine.reopen_tail();
        }
        for bar in bars {
            write(&mut engine, *bar);
        }
        engine.bars().to_vec()
    }

    /// `held` and then `bar`.
    fn then(held: &[OHLCV], bar: OHLCV) -> Vec<OHLCV> {
        [held, &[bar]].concat()
    }

    /// A bar past the last one's time must append, not overwrite: today's
    /// daily candle once clobbered yesterday's close. At a closed bar's time
    /// the doors differ. A tick (`update_bar`) is dropped, so a closed bar
    /// never regresses at a path that bypasses the IntradayStore (Daily+, test
    /// fakes, future providers); a closed bar (`append_bar`) is a late
    /// correction: RH resends closed bars with adjusted volume up to ~30s
    /// post-close.
    #[test]
    fn a_streamed_bar_starts_a_period_or_replaces_the_last_bar_and_a_stale_one_is_dropped() {
        let held = sample_bars();
        let last = held[4];
        let bar = |time: i64, [open, high, low, close, volume]: [f64; 5]| OHLCV {
            time,
            open: d(open),
            high: d(high),
            low: d(low),
            close: d(close),
            volume: d(volume),
            vwap: None,
            ..OHLCV::default()
        };
        let first = bar(1736035200, [35.0, 36.0, 34.0, 35.5, 1_000_000.0]);
        let today = bar(last.time + 86400, [100.0, 101.0, 99.5, 100.5, 500_000.0]);
        let forming = bar(last.time + 86400, [35.20, 35.50, 34.80, 35.10, 1_000_000.0]);
        let refined = bar(last.time + 86400, [35.20, 37.00, 34.60, 36.80, 8_000_000.0]);
        let wild = bar(last.time, [0.0, 999.0, 0.0, 999.0, 0.0]);
        let stale = bar(held[0].time - 1, [999.0, 999.0, 999.0, 999.0, 0.0]);
        let moved = OHLCV {
            close: last.close + Decimal::ONE,
            ..last
        };
        // next day
        let next = bar(1736121600, [35.50, 36.20, 35.10, 35.80, 7_000_000.0]);
        // adjusted volume
        let corrected = bar(last.time, [35.20, 36.50, 34.80, 36.00, 9_999_999.0]);
        let (tick, closed): (Write, Write) = (ChartEngine::update_bar, ChartEngine::append_bar);
        for (case, write, held, reopened, bars, want) in [
            (
                "the first tick",
                tick,
                &held[..0],
                false,
                vec![first],
                vec![first],
            ),
            (
                "a tick of a new period after a closed bar",
                tick,
                &held[..],
                false,
                vec![today],
                then(&held, today),
            ),
            (
                "a tick of a new period, before its refinement",
                tick,
                &held[..],
                false,
                vec![forming],
                then(&held, forming),
            ),
            (
                "a refinement of the forming bar",
                tick,
                &held[..],
                false,
                vec![forming, refined],
                then(&held, refined),
            ),
            (
                "a tick on a loaded tail reopened",
                tick,
                &held[..],
                true,
                vec![moved],
                then(&held[..4], moved),
            ),
            (
                "a tick at a closed bar's time",
                tick,
                &held[..],
                false,
                vec![wild],
                held.clone(),
            ),
            (
                "a tick older than the oldest bar",
                tick,
                &held[..],
                false,
                vec![stale],
                held.clone(),
            ),
            (
                "the next closed bar",
                closed,
                &held[..],
                false,
                vec![next],
                then(&held, next),
            ),
            (
                "a late correction of the last one",
                closed,
                &held[..],
                false,
                vec![corrected],
                then(&held[..4], corrected),
            ),
            (
                "a closed bar older than the oldest",
                closed,
                &held[..],
                false,
                vec![stale],
                held.clone(),
            ),
        ] {
            let bars = streamed(held, reopened, write, &bars);
            assert_eq!(bars, want, "{case}");
        }
    }

    // ---- set_visible_time_window (the explicit-navigation seam) ----

    /// 60 daily bars starting 2025-01-01, prices keyed off the index so the
    /// price auto-fit is assertable.
    fn daily_bars(n: i64) -> Vec<OHLCV> {
        (0..n)
            .map(|i| OHLCV {
                time: 1_735_689_600 + i * 86_400,
                open: d(10.0 + i as f64),
                high: d(11.0 + i as f64),
                low: d(9.0 + i as f64),
                close: d(10.5 + i as f64),
                volume: d(1.0),
                vwap: None,
                ..OHLCV::default()
            })
            .collect()
    }

    #[test]
    fn a_requested_window_is_fit_with_half_a_bar_each_side() {
        let mut engine = ChartEngine::new(800.0, 600.0);
        let bars = daily_bars(60);
        engine.set_data(bars.clone());
        engine.zoom_to_latest_day();
        assert!(engine.auto_anchored_to_latest);

        // Request bars 10..=19 by their UTC times.
        engine
            .set_visible_time_window(bars[10].time, bars[19].time)
            .expect("in-extent window applies");

        // Zoom-to-fit with half a bar of padding each side: the CHART AREA
        // (window width minus the price gutter) maps exactly to indices
        // [9.5, 19.5] — the gutter band to the right shows past idx 19.5,
        // same as zoom_to_latest_day's fit.
        let chart_width = engine.viewport().width - engine.gutter_width;
        let (v0, v1) = (
            engine.viewport().screen_to_time(0.0),
            engine.viewport().screen_to_time(chart_width),
        );
        assert!(
            (v0 - 9.5).abs() < 1e-9 && (v1 - 19.5).abs() < 1e-9,
            "chart area must fit indices [9.5, 19.5], got [{v0:.3}, {v1:.3}]"
        );
        // Every requested bar is inside the render clip.
        let [s, e] = engine.viewport_bar_range();
        assert!(s <= 10 && 20 <= e, "bars 10..=19 visible, got [{s}, {e})");
        // Price axis auto-fit to the WINDOW's bars (lows 19..28, highs
        // 21..30 with 5% padding), not the whole series.
        let (p_min, p_max) = engine.viewport().visible_price_range();
        assert!(
            p_min > 18.0 && p_max < 31.0,
            "price fit to window bars, got [{p_min:.2}, {p_max:.2}]"
        );
        // Explicit navigation releases the latest-bar anchor.
        assert!(!engine.auto_anchored_to_latest);

        // start == end on a bar time = a legal one-bar window (exactly what
        // a one-bar boundary snapshot holds).
        engine
            .set_visible_time_window(bars[7].time, bars[7].time)
            .expect("single-bar window applies");
        let chart_width = engine.viewport().width - engine.gutter_width;
        let (v0, v1) = (
            engine.viewport().screen_to_time(0.0),
            engine.viewport().screen_to_time(chart_width),
        );
        assert!(
            (v0 - 6.5).abs() < 1e-9 && (v1 - 7.5).abs() < 1e-9,
            "one-bar window fits [6.5, 7.5] over the chart area, got [{v0:.3}, {v1:.3}]"
        );

        // Inverted bounds normalize defensively (the ingest gate rejects
        // them for agent callers).
        engine
            .set_visible_time_window(bars[19].time, bars[10].time)
            .expect("inverted bounds normalize");
        let (v0, v1) = (
            engine.viewport().screen_to_time(0.0),
            engine.viewport().screen_to_time(chart_width),
        );
        assert!(
            (v0 - 9.5).abs() < 1e-9 && (v1 - 19.5).abs() < 1e-9,
            "inverted bounds fit [9.5, 19.5], got [{v0:.3}, {v1:.3}]"
        );
    }

    /// Refused, never clamped, and the viewport untouched: no stale render.
    #[test]
    fn a_window_the_bars_cannot_show_is_refused_and_leaves_the_viewport() {
        let n = ChartEngine::MAX_VISIBLE_BARS as i64 + 100;
        let (few, many) = (daily_bars(60), daily_bars(n));
        let out_of_extent = VisibleRangeError::OutOfExtent {
            data_start_utc: few[0].time,
            data_end_utc: few[59].time,
        };
        for (case, bars, (start, end), why) in [
            ("no bars held", &few[..0], (0, 1), VisibleRangeError::NoData),
            (
                "one second past the last bar",
                &few[..],
                (few[0].time, few[59].time + 1),
                out_of_extent,
            ),
            (
                "one second before the first bar",
                &few[..],
                (few[0].time - 1, few[5].time),
                out_of_extent,
            ),
            (
                "between two bars",
                &few[..],
                (few[3].time + 100, few[3].time + 200),
                VisibleRangeError::NoBarsInWindow,
            ),
            (
                "over the ceiling",
                &many[..],
                (many[0].time, many[(n - 1) as usize].time),
                VisibleRangeError::TooManyBars {
                    bars: n as usize,
                    max: ChartEngine::MAX_VISIBLE_BARS,
                },
            ),
        ] {
            let mut engine = ChartEngine::new(800.0, 600.0);
            engine.set_data(bars.to_vec());
            engine.zoom_to_latest_day();
            let before = *engine.viewport();
            assert_eq!(
                engine.set_visible_time_window(start, end),
                Err(why),
                "{case}"
            );
            assert_eq!(engine.viewport(), &before, "{case}: the viewport moved");
        }

        let mut engine = ChartEngine::new(800.0, 600.0);
        engine.set_data(many.clone());
        engine.zoom_to_latest_day();
        let before = *engine.viewport();
        engine
            .set_visible_time_window(many[0].time, many[ChartEngine::MAX_VISIBLE_BARS - 1].time)
            .expect("ceiling-sized window applies");
        assert_ne!(engine.viewport(), &before, "an applied window moves it");
    }

    // ── Edge-follow doctrine ─────

    /// The bar `daily_bars` would have produced at index `i` — for appending
    /// past the end of a `daily_bars(n)` fixture.
    fn nth_daily_bar(i: i64) -> OHLCV {
        OHLCV {
            time: 1_735_689_600 + i * 86_400,
            open: d(10.0 + i as f64),
            high: d(11.0 + i as f64),
            low: d(9.0 + i as f64),
            close: d(10.5 + i as f64),
            volume: d(1.0),
            vwap: None,
            ..OHLCV::default()
        }
    }

    /// Engine parked FOLLOWING at the latest edge over `daily_bars(60)`.
    fn following_engine() -> ChartEngine {
        let mut engine = ChartEngine::new(800.0, 600.0);
        engine.set_data(daily_bars(60));
        engine.zoom_to_latest_day();
        assert!(
            engine.auto_anchored_to_latest,
            "zoom_to_latest_day ⇒ following"
        );
        engine
    }

    /// Engine HELD in history: `following_engine()` panned back by 200 px
    /// (well past the half-bar tolerance at the fixture's ~10 px/bar scale).
    fn held_engine() -> ChartEngine {
        let mut engine = following_engine();
        engine.pan_time(200.0);
        assert!(!engine.auto_anchored_to_latest, "pan releases following");
        engine
    }

    /// The chart-area right edge in bar-index space — the deterministic
    /// output of `zoom_to_latest_day` is `bars.len() + 5` here (idx_max
    /// maps exactly to the chart-area width; the gutter extends past it).
    fn chart_area_right_edge_idx(engine: &ChartEngine) -> f64 {
        engine.visible_right_edge_idx()
    }

    #[test]
    fn edge_follow_following_advance_reanchors_instantly() {
        let mut engine = following_engine();
        // zoom_to_latest_day fit: plot-area right edge at idx len+5 = 65.
        assert!((chart_area_right_edge_idx(&engine) - 65.0).abs() < 1e-9);
        let vp_after_zoom = *engine.viewport();

        // Appends INSIDE the visible window (the +5 whitespace margin plus
        // the edge bar itself: indices 60..=65 vs edge 65.0) are not "data
        // advancing past the visible right edge" — the viewport must not
        // move (append never moves the time viewport).
        for i in 60..=65 {
            let before = engine.bars().len();
            engine.append_bar(nth_daily_bar(i));
            engine.edge_follow_advance(before);
        }
        // TIME transform untouched ("append_bar never moves the
        // time viewport"). The PRICE axis may re-fit — that is append_bar's
        // own shipped auto_fit_price over the now-visible new bars, not an
        // edge-follow effect.
        assert_eq!(engine.viewport().x_scale, vp_after_zoom.x_scale);
        assert_eq!(
            engine.viewport().x_offset,
            vp_after_zoom.x_offset,
            "within-window appends leave the following time viewport untouched"
        );
        assert!(engine.auto_anchored_to_latest);

        // The next bar (idx 66 > edge 65.0) advances past the visible right
        // edge: following → instant re-anchor to zoom_to_latest_day over the
        // ADVANCED series (67 bars → plot edge at 67 + 5 = 72).
        let before = engine.bars().len();
        engine.append_bar(nth_daily_bar(66));
        engine.edge_follow_advance(before);
        assert!(
            engine.auto_anchored_to_latest,
            "following survives an advance"
        );
        assert!(
            (chart_area_right_edge_idx(&engine) - 72.0).abs() < 1e-9,
            "following viewport re-anchors to the new edge, got {}",
            chart_area_right_edge_idx(&engine)
        );
    }

    /// Each row's batches are appended to a held viewport, an advance after
    /// each; the hold alone keeps it, so following again moves it.
    #[test]
    fn a_held_viewport_never_moves_under_arriving_bars() {
        // An in-place correction of the existing last bar: same time,
        // refined close — NOT new data.
        let mut corrected_last = nth_daily_bar(59);
        corrected_last.close += d(0.25);
        let rows: [(&str, Vec<Vec<OHLCV>>); 3] = [
            (
                "a bar at a time",
                (0..3).map(|i| vec![nth_daily_bar(60 + i)]).collect(),
            ),
            (
                "a burst: a correction and four new bars",
                vec![vec![
                    corrected_last,
                    nth_daily_bar(60),
                    nth_daily_bar(61),
                    nth_daily_bar(62),
                    nth_daily_bar(63),
                ]],
            ),
            ("the last bar resent", vec![vec![nth_daily_bar(59)]]),
        ];
        for (case, batches) in rows {
            let mut engine = held_engine();
            let vp_before = *engine.viewport();
            for batch in batches {
                let before = engine.bars().len();
                for bar in batch {
                    engine.append_bar(bar);
                }
                engine.edge_follow_advance(before);
            }
            // Provably no motion: full Viewport equality (x AND y transforms).
            assert_eq!(*engine.viewport(), vp_before, "{case}");
            assert!(!engine.auto_anchored_to_latest, "{case}: still held");

            engine.auto_anchored_to_latest = true;
            engine.edge_follow_advance(0);
            assert_ne!(*engine.viewport(), vp_before, "{case}: following");
        }
    }

    #[test]
    fn set_data_and_merge_historical_write_nothing_to_stderr() {
        if std::env::var_os("TAJI_CHART_STDERR_PROBE").is_some() {
            let mut engine = ChartEngine::new(800.0, 600.0);
            engine.set_data((10..20).map(nth_daily_bar).collect());
            engine.merge_historical((0..10).map(nth_daily_bar).collect());
            return;
        }
        let out = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .env("TAJI_CHART_STDERR_PROBE", "1")
            .args([
                "--exact",
                "engine::tests::set_data_and_merge_historical_write_nothing_to_stderr",
                "--nocapture",
            ])
            .output()
            .expect("spawn stderr probe");
        assert!(out.status.success(), "probe failed: {out:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.is_empty(),
            "set_data/merge_historical wrote to stderr: {stderr}"
        );
    }
}
