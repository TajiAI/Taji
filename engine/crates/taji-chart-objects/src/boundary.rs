//! A pane's view state — binding + viewport — captured for the live tree.
//!
//! [`PaneViewSnapshot`] is the vocabulary [`crate`]'s callers use to report a
//! chart pane's current binding (symbol/timeframe/frozen window) plus its
//! visible time range; `taji-pane-layout::context::capture_pane_view_snapshots`
//! builds one per pane for the wire's `chart/view` node.
//!
//! `pane` keys are `u32` — the engine-wide `taji_chart::PaneId` alias. This
//! crate stays independent of `taji-chart`, so the alias cannot be named
//! here; the values are the same ids.

use taji_types::Timeframe;

/// A pane's visible time window, UTC seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VisibleRangeSnapshot {
    pub start_utc: i64,
    pub end_utc: i64,
}

/// One pane's **view state**: binding + viewport.
#[derive(Clone, Debug, PartialEq)]
pub struct PaneViewSnapshot {
    /// `taji_chart::PaneId` (u32 alias — see module rustdoc).
    pub pane_id: u32,
    pub symbol: taji_brokerage::Subject,
    pub timeframe: Timeframe,
    /// The pane's FROZEN historical window, when it is a frozen evidence
    /// pane. Part of the binding identity.
    pub window: Option<taji_types::HistoricalWindow>,
    /// The window's badge outcome caption.
    /// `Some` only when `window` is.
    pub window_label: Option<String>,
    /// `None` when the pane had no authoritative viewport yet (pre-reveal).
    pub visible_range: Option<VisibleRangeSnapshot>,
}
