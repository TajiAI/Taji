//! Frozen historical-window panes — pure decision functions.
//!
//! A frozen pane shows one authoritative range `[start, end]` plus a forward
//! pad (≈ 1× the window length) so the OUTCOME of the windowed setup is
//! on-chart without scrolling — that is the evidence exhibit's point. The
//! load covers `[start − pad, end + pad)`; the reveal anchors
//! `[start, min(end + pad, last loaded bar)]` BEFORE first paint
//! (no-viewport-snap). The pane holds NO pipeline subscription — one
//! [`load`] off the hub store on `spawn_blocking`, one
//! AtomicLoad-equivalent apply, then nothing: no dxLink, no seam.
//!
//! This module hosts the App-independent halves so they are unit-testable
//! without a window: the store reads ([`extent`], [`load`]), the pad math, the
//! reveal-anchor math, the validate-against-extent decision (reject-never-clamp),
//! and the render-ceiling estimate. The `spawn_blocking` and the `set_binding`/reveal sequencing live on `App`
//! in `kernel.rs`.

use taji_brokerage::{EquitySession, Interval, Subject};
use taji_trading::hub::products::bars_session_refusal;
use taji_trading::hub::store::{Provenance, Store};
use taji_types::{
    Adjustment, ExchangeCalendar, HistoricalWindow, MarketDay, OHLCV, Timeframe, UsEquitiesCalendar,
};

/// The series a frozen pane reads: the live pane's (split- and
/// spinoff-adjusted, regular session), off whichever provider reaches furthest.
fn held(store: &Store, item: &Subject, tf: Timeframe) -> Option<Provenance> {
    store.find(
        &item.key(),
        Interval::of_item(tf, item),
        Adjustment::SplitSpinoff,
        None,
        EquitySession::Regular,
    )
}

/// Why `set_view` refuses `adjust_dividends` on a pane, `None` where it
/// takes it: a frozen window reads [`held`]'s `split-spinoff` series alone, so
/// ADJ on would claim a basis it never draws. Off is always taken, so a pick
/// held from before clears.
#[must_use]
pub fn adj_refused(window: bool, adjust_dividends: Option<bool>) -> Option<&'static str> {
    (window && adjust_dividends == Some(true)).then_some(
        "adjust_dividends: an older day's window shows the stored bars, not adjusted for dividends",
    )
}

/// Why `set_view` refuses `session` on a pane, `None` where it takes it:
/// only an intraday stock's or future's bars have one, a future's alone of
/// [`taji_trading::hub::products::FUTURE_SESSIONS`], and a frozen window reads [`held`]'s regular session
/// alone.
#[must_use]
pub fn session_refused(
    window: bool,
    item: &Subject,
    tf: Timeframe,
    session: EquitySession,
) -> Option<String> {
    if window {
        Some("session: an older day's window shows the stored regular session".into())
    } else if !crate::data::chart_named(item, tf) {
        Some("session: applies to an intraday stock's or future's bars".into())
    } else {
        (item.class())
            .and_then(|class| bars_session_refusal(session, class, tf))
            .map(|why| format!("session: {why}"))
    }
}

/// The held span of `item` at `tf`'s base tier, UTC seconds; `None` when
/// the store holds no such series.
#[must_use]
pub fn extent(store: &Store, item: &Subject, tf: Timeframe) -> Option<(i64, i64)> {
    held(store, item, tf)?.hull()
}

/// `item`'s bars at `tf` over `[from, to)`, clipped to the held span: a
/// bucket `to` ends inside is no bar, as `get/bars` answers it.
///
/// # Errors
/// No series held, or the store's read failed.
pub fn load(
    store: &Store,
    item: &Subject,
    tf: Timeframe,
    from: i64,
    to: i64,
) -> Result<Vec<OHLCV>, String> {
    let p = held(store, item, tf).ok_or_else(|| format!("no {item} {tf} series is held"))?;
    let rows = store.read(&p, tf, from, to)?;
    let class = item.class().ok_or_else(|| format!("{item} has no bars"))?;
    let now = taji_types::clock::now().as_second();
    Ok(taji_trading::hub::store::knowable::whole(
        tf,
        &item.key(),
        class,
        EquitySession::default_for(class, tf),
        rows,
        to,
        now,
    ))
}

/// Why a requested frozen window is refused at the dispatch seam — BEFORE any
/// load is spawned. Reject-never-clamp: the model fixes the window
/// off the message; the engine never silently truncates one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrozenWindowError {
    /// The window is not a positive-length range (`start >= end`). The agent
    /// ingest gate's Layer B normally rejects this first; kept here so
    /// programmatic callers (dev hatch, restore) share the same defense.
    EmptyWindow,
    /// The store holds no series for this symbol/timeframe, or the window
    /// falls (partly) outside the held extent. `extent` is `Some((first,
    /// last))` UTC seconds when a series is held; `None` when none is. Maps to the pinned
    /// `range_unavailable` runtime rejection code.
    RangeUnavailable { extent: Option<(i64, i64)> },
    /// The reveal anchor `[start, end + pad]` would span more bars than the
    /// engine's render ceiling (`ChartEngine::MAX_VISIBLE_BARS`) — the reveal
    /// seam would refuse it with `TooManyBars` after the load, leaving a
    /// stuck skeleton. `estimated` is a calendar-aware UPPER bound on the
    /// bar count (trading days × max bars/day), so an accepted window is
    /// guaranteed renderable.
    TooManyBars { estimated: u64, max: usize },
}

/// The forward/backward pad in seconds for `window` at `tf`: 1× the window
/// length ("fwd_pad ≈ 1× window so the outcome is on-chart"),
/// floored at one bar so a degenerate short window still loads context.
#[must_use]
pub fn frozen_pad_secs(window: HistoricalWindow, tf: Timeframe) -> i64 {
    window.len_secs().max(tf.seconds())
}

/// The span a frozen pane's [`load`] reads, half-open: `[start − pad, end +
/// pad)` plus one bar so the last padded bar stays inside it.
#[must_use]
pub fn load_span(window: HistoricalWindow, tf: Timeframe) -> (i64, i64) {
    let pad = frozen_pad_secs(window, tf);
    (
        window.start_utc.saturating_sub(pad),
        window.end_utc.saturating_add(pad + tf.seconds()),
    )
}

/// The reveal-anchor end for a frozen pane: `end + pad`, clamped to the last
/// LOADED bar (a window at the store's newest bar has less forward data than the
/// pad asks for — the anchor degrades to the available extent rather than
/// asking the seam for times past the data, which it would reject), and
/// floored at the window end's own bar so the anchor never collapses below
/// the exhibit itself.
#[must_use]
pub fn frozen_anchor_end(window: HistoricalWindow, pad_secs: i64, last_bar_utc: i64) -> i64 {
    (window.end_utc + pad_secs)
        .min(last_bar_utc)
        .max(window.start_utc)
}

/// Calendar-aware UPPER bound on the number of bars at `tf` in
/// `[start_utc, end_utc]` (inclusive): US-equities trading days in the span ×
/// the maximum bars one trading day can hold at `tf` (full 04:00–20:00 ETH
/// session; half-days and intraday gaps only reduce the actual count). For
/// daily+ timeframes the bound divides trading days by the MINIMUM trading
/// days per bar (week = 4, month = 18, year = 248), which keeps it an upper
/// bound through short weeks/months.
///
/// Used by [`validate_frozen_window`] against the engine render ceiling: the
/// estimate over-counting can only cause a (rare, honest, message-carrying)
/// conservative rejection — never an accepted window the reveal seam then
/// refuses.
#[must_use]
pub fn estimated_max_bars(tf: Timeframe, start_utc: i64, end_utc: i64) -> u64 {
    if end_utc < start_utc {
        return 0;
    }
    let cal = UsEquitiesCalendar::INSTANCE;
    // Count trading days over the UTC date span. Exchange-local vs UTC date
    // drift is ±1 day at the edges — absorbed by counting both end dates
    // inclusively (a wider span only raises the upper bound).
    let mut trading_days: u64 = 0;
    let start_date = chrono::DateTime::from_timestamp(start_utc, 0)
        .map(|dt| dt.date_naive())
        .unwrap_or_default();
    let end_date = chrono::DateTime::from_timestamp(end_utc, 0)
        .map(|dt| dt.date_naive())
        .unwrap_or_default();
    let mut day = start_date;
    while day <= end_date {
        match cal.classify(day) {
            MarketDay::Weekend | MarketDay::Holiday => {}
            // FullSession / EarlyClose (+ future non-closed variants —
            // `MarketDay` is #[non_exhaustive]) count as trading days.
            _ => trading_days += 1,
        }
        day = match day.succ_opt() {
            Some(next) => next,
            None => break, // NaiveDate::MAX — unreachable for sane inputs.
        };
    }

    // Max ETH bars per FULL trading day at an intraday tf: 16 h (04:00–20:00).
    const ETH_SECS_PER_DAY: i64 = 16 * 3600;
    let tf_secs = tf.seconds().max(1);
    if tf.is_intraday() {
        let bars_per_day = (ETH_SECS_PER_DAY / tf_secs).max(1) as u64;
        trading_days.saturating_mul(bars_per_day)
    } else {
        // Daily+: divide trading days by the minimum trading days one bar
        // covers (upper bound through short weeks/months/years).
        let min_days_per_bar = match tf_secs {
            // Daily (and any sub-week multi-day) — one bar per trading day.
            s if s <= 86_400 * 5 => 1,
            // Weekly-class.
            s if s <= 86_400 * 28 => 4,
            // Monthly-class.
            s if s <= 86_400 * 365 => 18,
            // Yearly-class.
            _ => 248,
        };
        trading_days.div_ceil(min_days_per_bar)
    }
}

/// Validate a requested frozen window against the store's held extent + the render
/// ceiling — the dispatch-seam decision (pure; the caller supplies the probed
/// extent). Reject-never-clamp:
///
/// - `extent == None` (no series held for the symbol at this tier) →
///   [`FrozenWindowError::RangeUnavailable`] with no extent.
/// - Window not fully inside `[first, last + tf)` (bar-start extents; the
///   last bar COVERS `[last, last + tf)`) → `RangeUnavailable` carrying the
///   extent so the model can re-pick.
/// - Estimated anchor-span bars over [`ChartEngine::MAX_VISIBLE_BARS`]
///   (`taji_chart`) → [`FrozenWindowError::TooManyBars`] — rejected HERE so
///   the post-load reveal can never strand a skeleton on a `TooManyBars`
///   seam refusal.
///
/// [`ChartEngine::MAX_VISIBLE_BARS`]: taji_chart::ChartEngine::MAX_VISIBLE_BARS
pub fn validate_frozen_window(
    window: HistoricalWindow,
    tf: Timeframe,
    extent: Option<(i64, i64)>,
) -> Result<(), FrozenWindowError> {
    if window.end_utc <= window.start_utc {
        return Err(FrozenWindowError::EmptyWindow);
    }
    let Some((first, last)) = extent else {
        return Err(FrozenWindowError::RangeUnavailable { extent: None });
    };
    // The last bar covers [last, last + tf): a window end inside that bar is
    // still fully served by the store.
    if window.start_utc < first || window.end_utc >= last + tf.seconds() {
        return Err(FrozenWindowError::RangeUnavailable {
            extent: Some((first, last)),
        });
    }
    let pad = frozen_pad_secs(window, tf);
    let estimated = estimated_max_bars(tf, window.start_utc, window.end_utc + pad);
    if estimated > taji_chart::ChartEngine::MAX_VISIBLE_BARS as u64 {
        return Err(FrozenWindowError::TooManyBars {
            estimated,
            max: taji_chart::ChartEngine::MAX_VISIBLE_BARS,
        });
    }
    Ok(())
}

/// Human prose for a [`FrozenWindowError`] — the runtime rejection `message`
/// (`range_unavailable` carries the available extent ; the
/// `TooManyBars` case rides the structured-rejection channel at the dispatch seam).
#[must_use]
pub fn frozen_window_error_message(
    item: &Subject,
    tf: Timeframe,
    err: &FrozenWindowError,
) -> String {
    match err {
        FrozenWindowError::EmptyWindow => {
            "the window is empty — end_utc must be after start_utc".to_string()
        }
        FrozenWindowError::RangeUnavailable { extent: None } => {
            format!("no historical data is available for {item} at {tf}")
        }
        FrozenWindowError::RangeUnavailable {
            extent: Some((first, last)),
        } => format!(
            "the window is outside the available {item} {tf} history — data covers \
             [{first}, {last}] UTC seconds; the window is never clamped, request one inside \
             the extent"
        ),
        FrozenWindowError::TooManyBars { estimated, max } => format!(
            "the window (plus its forward outcome pad) spans an estimated {estimated} bars at \
             {tf}; at most {max} can be shown — narrow the window or use a coarser timeframe"
        ),
    }
}

/// What [`apply_frozen_load`] did with the loaded bars — drives the pane's
/// bootstrap transition at the call site (the ONLY writer of `Ready`).
#[derive(Debug)]
pub enum FrozenApplyOutcome {
    /// Data set AND the exhibit anchor applied — the pane may reveal
    /// (`Ready`). Carries the applied anchor for the log line.
    Revealed { anchor_start: i64, anchor_end: i64 },
    /// The reveal seam refused the anchor — the bars are in the engine but
    /// the pane MUST stay skeletoned (`AwaitingFirstAtomicLoad`): revealing
    /// at any other anchor would violate no-viewport-snap, and revealing
    /// nothing is the honest degradation (escape: a ticker/tf switch clears
    /// the window).
    Refused(taji_chart::VisibleRangeError),
}

/// The frozen pane's AtomicLoad-equivalent: `set_data(bars)` then anchor the
/// exhibit window `[start, min(end + pad, last bar)]` via the
/// explicit-navigation seam — BOTH before the caller flips the pane to
/// `Ready`, so the skeleton drops onto final data at the final anchor in one
/// step (no-stale-reveal + no-viewport-snap).
///
/// Pure over the engine — pane bootstrap/atomic-load flags are the caller's
/// (the `UserEvent::FrozenWindowLoaded` handler in `kernel.rs`, which also owns
/// the staleness filter). `bars` must be non-empty (caller-checked — an
/// empty load never reaches the engine).
pub fn apply_frozen_load(
    engine: &mut taji_chart::ChartEngine,
    window: HistoricalWindow,
    tf: Timeframe,
    bars: Vec<taji_types::OHLCV>,
) -> FrozenApplyOutcome {
    debug_assert!(!bars.is_empty(), "caller filters empty loads");
    let pad = frozen_pad_secs(window, tf);
    let last_bar_utc = bars.last().map(|b| b.time).unwrap_or(window.end_utc);
    let first_bar_utc = bars.first().map(|b| b.time).unwrap_or(window.start_utc);
    let anchor_end = frozen_anchor_end(window, pad, last_bar_utc);
    // Anchor start: the window start, clamped INTO the loaded extent for the
    // degenerate first-bar-after-start case (the seam validates bounds
    // against the loaded bars; partition_point handles in-between times).
    let anchor_start = window.start_utc.max(first_bar_utc.min(anchor_end));
    engine.set_data(bars);
    match engine.set_visible_time_window(anchor_start, anchor_end) {
        Ok(()) => FrozenApplyOutcome::Revealed {
            anchor_start,
            anchor_end,
        },
        Err(e) => FrozenApplyOutcome::Refused(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::Decimal;

    fn d(v: f64) -> rust_decimal::Decimal {
        taji_types::px::from_f64(v).unwrap()
    }

    fn it(text: &str) -> Subject {
        taji_brokerage::parse_item(text).expect(text)
    }

    /// ADJ on a window pane answered 200 and drew raw bars. It
    /// is refused there, taken on a live pane, and off is taken anywhere.
    #[test]
    fn adj_is_refused_on_a_frozen_window_alone() {
        assert!(
            adj_refused(true, Some(true)).is_some_and(|why| why.starts_with("adjust_dividends"))
        );
        assert_eq!(adj_refused(true, Some(false)), None);
        assert_eq!(adj_refused(true, None), None);
        assert_eq!(adj_refused(false, Some(true)), None);
    }

    /// A session pick is an intraday stock's or future's alone, a future's
    /// `regular` or `extended`, and never a frozen window's.
    #[test]
    fn a_session_is_refused_where_the_panes_item_does_not_take_it() {
        let five = Timeframe::FiveMinute;
        for (symbol, session) in [
            ("equity:AAPL", EquitySession::H24),
            ("future:ESZ26", EquitySession::Regular),
            ("future:ESZ26", EquitySession::Extended),
        ] {
            assert_eq!(
                session_refused(false, &it(symbol), five, session),
                None,
                "{symbol}"
            );
        }
        for (window, symbol, tf, session, why) in [
            (
                false,
                "equity:AAPL",
                Timeframe::Daily,
                EquitySession::Extended,
                "an intraday stock's or future's bars",
            ),
            (
                false,
                "crypto:BTC/USD",
                five,
                EquitySession::Extended,
                "an intraday stock's or future's bars",
            ),
            (
                false,
                "future:ESZ26",
                Timeframe::Daily,
                EquitySession::Regular,
                "an intraday stock's or future's bars",
            ),
            (
                false,
                "future:ESZ26",
                five,
                EquitySession::H24,
                "regular (RTH) or extended",
            ),
            (
                false,
                "future:ESZ26",
                five,
                EquitySession::Pre,
                "regular (RTH) or extended",
            ),
            (
                true,
                "equity:AAPL",
                five,
                EquitySession::Extended,
                "older day's window",
            ),
        ] {
            let refused = session_refused(window, &it(symbol), tf, session);
            assert!(
                refused
                    .as_ref()
                    .is_some_and(|r| r.starts_with("session:") && r.contains(why)),
                "{symbol} {tf} {session:?} {window}: {refused:?}"
            );
        }
    }

    const DAY: i64 = 86_400;
    /// 2024-01-08 (Mon) 00:00 UTC.
    const MON: i64 = 1_704_672_000;

    /// A store holding Synthetic SIMAI at its 1m and 5m tiers: 30 minutes
    /// from 14:30 UTC on each of 2025-03-03..07. Returns the store, the span,
    /// the minutes.
    fn simai_store(dir: &std::path::Path) -> (Store, (i64, i64), Vec<OHLCV>) {
        use taji_brokerage::ProviderId;
        use taji_trading::hub::store::{Fetch, Series};
        let monday = chrono::NaiveDate::from_ymd_opt(2025, 3, 3)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp();
        let bars: Vec<OHLCV> = (0..5)
            .flat_map(|d| (0..30).map(move |m| monday + d * DAY + 14 * 3600 + 1800 + m * 60))
            .enumerate()
            .map(|(i, time)| OHLCV {
                time,
                open: d(100.0 + i as f64),
                high: d(101.0 + i as f64),
                low: d(99.0 + i as f64),
                close: d(100.5 + i as f64),
                volume: d(1_000.0),
                vwap: None,
                ..OHLCV::default()
            })
            .collect();
        let span = (monday, monday + 5 * DAY);
        let store = Store::new(dir.to_path_buf());
        let class = taji_brokerage::InstrumentClass::Equity;
        let fives = taji_trading::hub::aggregate_session(
            &bars,
            Timeframe::FiveMinute,
            "SIMAI",
            class,
            EquitySession::Regular,
        );
        for (interval, rows) in [(Interval::OneMinute, &bars), (Interval::FiveMinute, &fives)] {
            store
                .seed(
                    &Series {
                        symbol: "SIMAI".into(),
                        class,
                        interval,
                        adjustment: Adjustment::SplitSpinoff,
                        provider: ProviderId::SYNTHETIC,
                        session: EquitySession::Regular,
                    },
                    rows,
                    span,
                    false,
                    Fetch {
                        at_utc: 0,
                        from: span.0,
                        to: span.1,
                        rows: rows.len(),
                        cost_usd: Decimal::ZERO,
                    },
                    None,
                    None,
                )
                .expect("the store writes");
        }
        (store, span, bars)
    }

    #[test]
    fn a_frozen_extent_is_the_held_span() {
        let tmp = tempfile::tempdir().unwrap();
        let (store, span, _) = simai_store(tmp.path());
        assert_eq!(
            extent(&store, &it("equity:SIMAI"), Timeframe::OneMinute),
            Some(span)
        );
        assert_eq!(
            extent(&store, &it("equity:NOPE"), Timeframe::OneMinute),
            None
        );
        assert_eq!(
            extent(&store, &it("equity:SIMAI"), Timeframe::FiveMinute),
            Some(span)
        );
    }

    /// A frozen load ends as `get/bars` does: a bucket its `to` ends inside
    /// is no bar, and a whole minute a `to` reaches into is.
    #[test]
    fn a_frozen_load_holds_no_bucket_its_to_ends_inside() {
        let tmp = tempfile::tempdir().unwrap();
        let (store, span, _) = simai_store(tmp.path());
        let first = span.0 + 14 * 3600 + 1800; // 14:30 UTC
        let times = |tf, to| {
            load(&store, &it("equity:SIMAI"), tf, first, to)
                .expect("loads")
                .iter()
                .map(|b| b.time)
                .collect::<Vec<_>>()
        };
        let inside = first + 720 + 1; // a second into 14:42, inside the 14:40 bucket
        assert_eq!(times(Timeframe::FiveMinute, inside), [first, first + 300]);
        assert_eq!(
            times(Timeframe::OneMinute, inside).last(),
            Some(&(first + 720))
        );
    }

    /// A snapshot boot's frozen load reads the in-memory store: none of the
    /// store's files appears under `TAJI_STORE_DIR`, and no lock is taken.
    #[test]
    fn a_snapshot_frozen_load_opens_no_store_file() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("store");
        let out = std::process::Command::new(std::env::current_exe().expect("this binary"))
            .args([
                "--exact",
                "frozen::tests::a_snapshot_frozen_load_in_a_child",
                "--ignored",
                "--nocapture",
            ])
            .env("TAJI_SNAPSHOT", tmp.path().join("snapshot"))
            .env("TAJI_STORE_DIR", &root)
            .output()
            .expect("a child");
        assert!(
            out.status.success() && String::from_utf8_lossy(&out.stdout).contains("1 passed"),
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        for file in taji_trading::hub::store::FILES {
            assert!(!root.join(file).exists(), "{file}");
        }
    }

    #[test]
    #[ignore = "a_snapshot_frozen_load_opens_no_store_file's child"]
    fn a_snapshot_frozen_load_in_a_child() {
        let store = Store::new(taji_trading::hub::store::root());
        assert!(load(&store, &it("equity:SPY"), Timeframe::Daily, 0, DAY).is_err());
        let root = std::env::var_os("TAJI_STORE_DIR").expect("TAJI_STORE_DIR");
        for file in taji_trading::hub::store::FILES {
            assert!(!std::path::Path::new(&root).join(file).exists(), "{file}");
        }
    }

    #[test]
    fn a_frozen_load_reads_the_held_series() {
        let tmp = tempfile::tempdir().unwrap();
        let (store, span, bars) = simai_store(tmp.path());
        let (from, to) = (span.0 + DAY, span.0 + 3 * DAY);
        let got = load(&store, &it("equity:SIMAI"), Timeframe::OneMinute, from, to).expect("loads");
        let want: Vec<i64> = bars
            .iter()
            .map(|b| b.time)
            .filter(|t| (from..to).contains(t))
            .collect();
        assert_eq!(got.iter().map(|b| b.time).collect::<Vec<_>>(), want);
        assert_eq!(want.len(), 60);

        let five = load(
            &store,
            &it("equity:SIMAI"),
            Timeframe::FiveMinute,
            span.0,
            span.1,
        )
        .expect("loads");
        assert!(
            !five.is_empty() && five.len() < bars.len(),
            "{}",
            five.len()
        );
        assert_eq!(five[0].open, bars[0].open);
        assert!(
            load(
                &store,
                &it("equity:NOPE"),
                Timeframe::OneMinute,
                span.0,
                span.1
            )
            .is_err()
        );
    }

    #[test]
    fn pad_is_window_length_floored_at_one_bar() {
        let w = HistoricalWindow::new(MON, MON + 2 * DAY);
        assert_eq!(frozen_pad_secs(w, Timeframe::Daily), 2 * DAY);
        // Degenerate short window: floored at one bar period.
        let tiny = HistoricalWindow::new(MON, MON + 60);
        assert_eq!(frozen_pad_secs(tiny, Timeframe::Daily), DAY);
    }

    #[test]
    fn anchor_end_clamps_to_loaded_extent_and_never_below_start() {
        let w = HistoricalWindow::new(1000, 2000);
        // Full forward pad available.
        assert_eq!(frozen_anchor_end(w, 1000, 5000), 3000);
        // Store-tail match: forward data ends early — anchor degrades.
        assert_eq!(frozen_anchor_end(w, 1000, 2400), 2400);
        // Pathological last-bar-before-start: floored at the window start.
        assert_eq!(frozen_anchor_end(w, 1000, 500), 1000);
    }

    #[test]
    fn estimate_counts_trading_days_not_calendar_days() {
        // Mon..Sun (7 calendar days, 5 trading days), daily bars.
        let est = estimated_max_bars(Timeframe::Daily, MON, MON + 6 * DAY);
        assert_eq!(est, 5, "weekend days do not count");
    }

    #[test]
    fn estimate_intraday_uses_full_eth_session_upper_bound() {
        // One trading day at 1m: 16 h ETH = 960 bars max.
        let est = estimated_max_bars(Timeframe::OneMinute, MON, MON + DAY - 1);
        // Mon..Tue date span counts 2 trading days (UTC-edge inclusive
        // upper bound) — still an upper bound, never an undercount.
        assert!(est >= 960, "at least one full ETH day: {est}");
        assert!(est <= 1920, "no more than the 2-day date-span bound: {est}");
    }

    #[test]
    fn weekend_spanning_intraday_window_is_not_overcounted() {
        // Fri 00:00 .. Mon 23:59 — 4 calendar days but only 2 trading days,
        // so a 1m window crossing a weekend stays renderable. (This is the
        // case a naive calendar-seconds estimate falsely rejects.)
        let fri = MON - 3 * DAY;
        let est = estimated_max_bars(Timeframe::OneMinute, fri, MON + DAY - 1);
        assert!(est <= 3 * 960, "weekend days must not count: {est}");
    }

    #[test]
    fn validate_rejects_empty_window() {
        let w = HistoricalWindow::new(MON, MON);
        assert_eq!(
            validate_frozen_window(w, Timeframe::Daily, Some((0, i64::MAX / 2))),
            Err(FrozenWindowError::EmptyWindow)
        );
    }

    #[test]
    fn validate_rejects_a_series_the_store_does_not_hold() {
        let w = HistoricalWindow::new(MON, MON + DAY);
        assert_eq!(
            validate_frozen_window(w, Timeframe::Daily, None),
            Err(FrozenWindowError::RangeUnavailable { extent: None })
        );
    }

    #[test]
    fn validate_rejects_out_of_extent_carrying_the_extent_never_clamps() {
        let extent = (MON, MON + 10 * DAY);
        // Start before the held extent.
        let w = HistoricalWindow::new(MON - 5 * DAY, MON + DAY);
        assert_eq!(
            validate_frozen_window(w, Timeframe::Daily, Some(extent)),
            Err(FrozenWindowError::RangeUnavailable {
                extent: Some(extent)
            })
        );
        // End past the held extent (beyond the last bar's coverage).
        let w = HistoricalWindow::new(MON, MON + 12 * DAY);
        assert_eq!(
            validate_frozen_window(w, Timeframe::Daily, Some(extent)),
            Err(FrozenWindowError::RangeUnavailable {
                extent: Some(extent)
            })
        );
    }

    #[test]
    fn validate_accepts_window_ending_inside_the_last_bars_coverage() {
        let extent = (MON, MON + 10 * DAY);
        // End lands inside the last daily bar's [last, last + 1D) coverage.
        let w = HistoricalWindow::new(MON, MON + 10 * DAY + 3600);
        assert_eq!(
            validate_frozen_window(w, Timeframe::Daily, Some(extent)),
            Ok(())
        );
    }

    #[test]
    fn validate_rejects_over_render_ceiling_with_estimate() {
        // ~12 years of daily bars ≈ 3000 trading days > 2000 ceiling
        // (window + 1× forward pad doubles the span; use ~6y window).
        let extent = (0, MON + 20_000 * DAY);
        let w = HistoricalWindow::new(MON, MON + 2200 * DAY);
        match validate_frozen_window(w, Timeframe::Daily, Some(extent)) {
            Err(FrozenWindowError::TooManyBars { estimated, max }) => {
                assert_eq!(max, taji_chart::ChartEngine::MAX_VISIBLE_BARS);
                assert!(estimated > max as u64);
            }
            other => panic!("expected TooManyBars, got {other:?}"),
        }
    }

    #[test]
    fn validate_accepts_typical_analog_window() {
        // An analog exhibit: 2 trading days of 5m bars + pad.
        let extent = (MON - 365 * DAY, MON + 365 * DAY);
        let w = HistoricalWindow::new(MON, MON + 2 * DAY);
        assert_eq!(
            validate_frozen_window(w, Timeframe::FiveMinute, Some(extent)),
            Ok(())
        );
    }

    #[test]
    fn an_empty_store_answers_range_unavailable() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path().join("store"));
        let extent = extent(&store, &it("equity:SPY"), Timeframe::Daily);
        assert_eq!(extent, None);
        let w = HistoricalWindow::new(MON, MON + DAY);
        assert_eq!(
            validate_frozen_window(w, Timeframe::Daily, extent),
            Err(FrozenWindowError::RangeUnavailable { extent: None })
        );
        assert!(load(&store, &it("equity:SPY"), Timeframe::Daily, MON, MON + DAY).is_err());
    }
}
