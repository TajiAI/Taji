//! The `Pane` trait and the pane vocabulary: ids, rects, dirty reasons,
//! bootstrap state, bindings and events. See the invariants
//! every implementor honors.

use std::any::Any;

use taji_types::ohlcv::Timeframe;

// ── Core identifiers ────────────────────────────────────────────────

/// Opaque pane identifier. Assigned by `PaneLayout` at insertion; monotonic,
/// not reused within a process. Wider than strictly
/// necessary so telemetry / author-HUD filters can reference panes across
/// frames without juggling aliasing.
pub type PaneId = u32;

// ── Geometry ────────────────────────────────────────────────────────

/// Axis-aligned rectangle in window-space **physical pixels**
/// (matches `ChartEngine::viewport` and `PaneLayout::on_window_resized` bounds).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        width: 0.0,
        height: 0.0,
    };

    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// True iff `(px, py)` lies within the half-open rect `[x, x+width) ×
    /// [y, y+height)`.
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.width && py >= self.y && py < self.y + self.height
    }
}

// ── Dirty reasons + author tagging ──────────────────────────────────

bitflags::bitflags! {
    /// What made this pane dirty this frame. Drives the debug HUD overlay
    /// and enables future reason-scoped partial rebuilds. Returned
    /// from `Pane::handle_event`; non-empty → caller bumps `version`
    /// (see the version-monotonicity invariant).
    ///
    /// `#[must_use]`: dropping the returned flags silently skips the
    /// version bump, which silently skips re-encode — exactly the
    /// failure mode the pane layer is designed to prevent.
    #[must_use]
    #[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
    pub struct DirtyReasons: u32 {
        /// New bars, ticks, or pipeline events arrived.
        const DATA          = 0x01;
        /// Pan, zoom, or resize changed the viewport transform.
        const VIEWPORT      = 0x02;
        /// ChartObject added, removed, or edited (indicators, annotations,
        /// agent proposals — one bit covers all three sources).
        const CHART_OBJECTS = 0x10;
    }
}

// ── PaneBootstrapState ──────────────────────────────────

/// Per-pane bootstrap lifecycle: whether the pane holds its first load yet.
///
/// State authority lives on each
/// `Pane` impl (e.g. `ChartPane.bootstrap_state: Cell<PaneBootstrapState>`),
/// read through `Pane::bootstrap_state()`.
///
/// **Transitions:**
/// - Construction → `Empty` (no subscription yet)
/// - On `set_observed`/`set_binding` to a non-empty key → `AwaitingFirstAtomicLoad`
/// - On first `AtomicLoad` data event → `Ready`
/// - On `set_observed`/`set_binding` to a *different* key while `Ready`:
///   regress to `AwaitingFirstAtomicLoad` (bootstrap regression rule)
/// - On re-`set_observed`/`set_binding` to the same key (no-op switch):
///   stay `Ready`
///
/// The wire format is the snake_case variant name.
#[derive(
    Copy, Clone, Debug, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum PaneBootstrapState {
    /// No subscription yet.
    #[default]
    Empty,
    /// Subscribed but no data.
    AwaitingFirstAtomicLoad,
    /// Has data.
    Ready,
}

// ── PaneEvent + event payloads ──────────────────────────────────────

/// Events the `PaneLayout` dispatches to panes. Panes see only the events for
/// which `Pane::subscribes_to(&event)` returns true. Pipeline data reaches a
/// chart pane through `PaneLayout::chart_pane_mut`, not an event.
///
/// `#[non_exhaustive]` so the follow-on agent plan can add new variants
/// (e.g. `AgentTool`, `PresenceUpdate`) without breaking external impls.
///
#[non_exhaustive]
pub enum PaneEvent {
    /// Window or pane bounds changed (window resize, split-handle drag).
    /// Carries the new pane-space rect. Routed to every pane by default —
    /// layout math depends on bounds. Bumps `DirtyReasons::VIEWPORT`.
    Resize(Rect),
}

/// A chart's `(symbol, timeframe)` binding: what the pane points at.
///
/// The `(symbol, timeframe)` pair maps onto a `data::SubscriptionKey` at the
/// pipeline boundary; this type is the consumer-side analog.
///
/// **Frozen historical windows.** `window`
/// joins the binding — and its [`key()`](Self::key) — so a frozen evidence
/// pane is a DIFFERENT binding identity from a live pane on the same
/// `(symbol, timeframe)`. This is the load-bearing mechanics decision:
/// `set_binding`'s full-state no-op short-circuit and its skeleton
/// regression both key on the binding, so live→frozen, frozen→frozen, and
/// frozen→live transitions all mechanically regress bootstrap to
/// `AwaitingFirstAtomicLoad` — no-stale-reveal holds by construction. (The
/// rejected App-side side-table alternative has a verified stale-bars hole:
/// a same-`(symbol, tf)` rebind is a full-state identity and silently keeps
/// the old window's bars under the new label.)
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ChartBinding {
    pub symbol: taji_brokerage::Subject,
    pub timeframe: Timeframe,
    /// `Some` = a frozen historical-window pane: bars come from ONE
    /// authoritative range load (no pipeline subscription, no dxLink, no
    /// seam, no countdown), the reveal
    /// anchors `[start, end + fwd_pad]` before first paint, and liveness is
    /// `Historical`. `None` = ordinary live pane. A user ticker/timeframe
    /// switch constructs a windowless binding (`ChartBinding::new`), so the
    /// window clears mechanically on the human switch path.
    pub window: Option<taji_types::HistoricalWindow>,
    /// The frozen window's agent-supplied
    /// outcome caption ("+1.3% in 80 bars"), rendered on the badge after
    /// the date range. **Render-only metadata**: it rides the derived
    /// `PartialEq`/`Hash` (so `set_binding`'s identity short-circuit and
    /// `FrozenWindowLoaded`'s full-binding routing stay coherent) but is
    /// deliberately EXCLUDED from [`Self::key`] (data identity) and read by
    /// neither [`Self::matches`] nor any load path. Meaningless without
    /// `window`; both constructors keep it `None` on live bindings.
    pub window_label: Option<String>,
}

impl ChartBinding {
    /// Construct a LIVE binding (no frozen window).
    pub fn new(symbol: taji_brokerage::Subject, timeframe: Timeframe) -> Self {
        Self {
            symbol,
            timeframe,
            window: None,
            window_label: None,
        }
    }

    /// Construct a FROZEN historical-window binding.
    /// `label` is the badge outcome caption — optional, render-only.
    pub fn frozen(
        symbol: taji_brokerage::Subject,
        timeframe: Timeframe,
        window: taji_types::HistoricalWindow,
        label: Option<String>,
    ) -> Self {
        Self {
            symbol,
            timeframe,
            window: Some(window),
            window_label: label,
        }
    }

    /// Tuple form for callsites that need the full binding identity together
    /// (cache key, log line, the `set_binding` regression compare).
    /// Avoids cloning the binding in read-only paths. The window is part
    /// of the key: two bindings on the same `(symbol, tf)` but a
    /// different window are DIFFERENT identities.
    pub fn key(
        &self,
    ) -> (
        &taji_brokerage::Subject,
        Timeframe,
        Option<taji_types::HistoricalWindow>,
    ) {
        (&self.symbol, self.timeframe, self.window)
    }
}

// ── Pane trait ──────────────────────────────────────────────────────

/// PaneLayout-level pane. Every chart, inspector, or shelf tab is a
/// `Pane` impl. Each owns a monotonic `version` counter that drives
/// dirty propagation.
///
/// # Thread-safety contract
///
/// Panes are **main-thread-only**: `PaneLayout` mutation and every `Pane`
/// method call run on the main Rust thread. The `Send` bound exists so a
/// future refinement could *move* panes between sessions (e.g., hosting a
/// dispatcher off the main thread), NOT because two threads ever
/// concurrently access the same pane.
///
/// `Sync` is deliberately NOT required: it would force every impl to wrap
/// interior state in `Mutex`/`RwLock` for no benefit.
///
/// Implementors may use `Cell` / `RefCell` without additional locking, so
/// long as they honor the main-thread-only invariant.
///
/// # Version-ordering contract (required for correctness)
///
/// Implementors MUST bump `version` **after** the mutated state has been
/// durably written. Use `Ordering::Release` on the bump and
/// `Ordering::Acquire` on the read, so a reader keyed on the version
/// observes the new state.
///
/// # `Any` supertrait
///
/// `Pane: Any` (which implies `'static`) exists so `PaneLayout` can offer
/// typed accessors (`PaneLayout::chart_pane_mut`, etc.) that downcast from
/// `Box<dyn Pane>` to the concrete impl. Callers never invoke
/// `as_any`/`as_any_mut` directly — the downcast is quarantined inside
/// the PaneLayout. Data ingestion (e.g., `ChartEngine::set_data`,
/// `append_bar`) is reached through that typed accessor.
///
/// All four fields of the standard `Box<dyn Pane + 'static>` default
/// are satisfied by `Pane: Any + Send`. `Any` is object-safe, so
/// `dyn Pane` stays object-safe.
pub trait Pane: Any + Send {
    /// Stable identifier assigned by `PaneLayout` at insertion.
    fn id(&self) -> PaneId;

    /// Monotonic version counter. Every mutation that affects rendering
    /// must bump this (typically via `handle_event` → non-empty
    /// `DirtyReasons`).
    ///
    /// **Invariant:** `version()` is monotonically non-decreasing
    /// and starts at `1` (not `0`) so a fresh pane whose cache key is
    /// absent correctly encodes on first frame.
    fn version(&self) -> u64;

    /// Handle a workspace-dispatched event. Returns the `DirtyReasons`
    /// this event produced; `empty()` means "no re-encode needed".
    ///
    /// Callers bump `version` iff the returned set is non-empty (the
    /// dispatcher loop).
    ///
    /// Takes `&PaneEvent` (not owned) so one broadcast event (e.g.
    /// `PaneEvent::Resize`) can fan out to every pane without cloning.
    #[must_use = "the returned DirtyReasons decides whether the dispatcher \
                  bumps Pane::version; dropping it silently skips re-encode"]
    fn handle_event(&mut self, event: &PaneEvent) -> DirtyReasons;

    /// Does this pane subscribe to this event? The dispatcher filters with
    /// this before calling `handle_event` (per-pane opt-in
    /// filtering, not a central registry).
    ///
    /// Default: receive `Resize` (every pane cares about it); opt out of
    /// `Data` unless the impl overrides. Stubs are one-liners (`impl Pane for Stub { ... }`
    /// without overriding this method).
    fn subscribes_to(&self, event: &PaneEvent) -> bool {
        matches!(event, PaneEvent::Resize(_))
    }

    /// Downcast support. Every impl writes `fn as_any(&self) -> &dyn Any { self }`
    /// / `fn as_any_mut(&mut self) -> &mut dyn Any { self }`. Enables
    /// `PaneLayout::chart_pane_mut` and friends to recover a typed reference
    /// from `Box<dyn Pane>`. See the trait-level doc "Any supertrait" note.
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;

    /// Per-pane bootstrap state.
    ///
    /// **Default `Ready`** — panes without a subscription lifecycle are
    /// always ready. Only
    /// `ChartPane` overrides to track `Empty → AwaitingFirstAtomicLoad →
    /// Ready` transitions.
    fn bootstrap_state(&self) -> PaneBootstrapState {
        PaneBootstrapState::Ready
    }

    /// Minimum readable size for this pane kind, as a [`MinSize`] hint.
    /// A hint, not a contract:
    ///
    /// - **Splitter drag clamp** (`PaneLayout::update_splitter_drag`) DOES enforce this as a hard limit per
    ///   `compute_subtree_axis_min` aggregation. The closure resolves
    ///   [`MinSize::resolve(viewport)`] before clamping — clamping at the
    ///   boundary feels deterministic.
    /// - **Window-too-small** (a 3-row layout in a 200 px-tall window) does
    ///   NOT — the layout solver shrinks proportionally past `min_size`, and
    ///   panes receive `PaneEvent::TooSmall(true)` so each impl decides its
    ///   own degraded render (e.g., ChartPane shows "—"). Rejecting the
    ///   resize is user-hostile.
    ///
    /// **Why a per-axis enum and not a `(f32, f32)` tuple**: a pane kind may
    /// need a viewport-relative width and an absolute pixel height at once,
    /// which a tuple cannot express.
    ///
    /// Default [`MinSize::DEFAULT`] = `(240 × 180)` absolute, a generic
    /// readable floor for any pane kind. `ChartPane` overrides to
    /// `(Absolute(280), Absolute(200))`.
    ///
    /// Returning [`MinSize::absolute(0.0, 0.0)`] approaches but does NOT
    /// reach 0 px during drag — the workspace's defensive weight guard
    /// (`new_w_i <= 0.0` bail in `update_splitter_drag`) prevents a
    /// zero-weight pane from being committed since zero weights would
    /// trip the equal-share fallback in `compute_layout_rects_into`.
    /// Not recommended for any visible pane; reserved for phantom
    /// placeholder panes (sentinel `PANE_ID_NONE`).
    ///
    /// Returning a min larger than realistic window dimensions is
    /// undefined behavior — the clamp uses `max(0, current - min)` so an
    /// over-sized min produces a no-room-to-shrink condition that locks
    /// the splitter at the current position.
    ///
    /// [`MinSize`]: crate::MinSize
    /// [`MinSize::DEFAULT`]: crate::MinSize::DEFAULT
    /// [`MinSize::resolve(viewport)`]: crate::MinSize::resolve
    /// [`MinSize::absolute(0.0, 0.0)`]: crate::MinSize::absolute
    /// [`AxisMin::Absolute`]: crate::AxisMin::Absolute
    /// [`AxisMin::Proportion`]: crate::AxisMin::Proportion
    fn min_size(&self) -> crate::MinSize {
        crate::MinSize::DEFAULT
    }
}
