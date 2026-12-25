//! [`ChartObject`] trait — the `dyn`-compatible base for indicators +
//! annotations + any future ChartObject variant.
//!
//! `dyn`-compatible (not enum) because heterogeneous collections of `Box<dyn
//! ChartObject>` live in `ChartObjectState.objects`. The trait is intentionally
//! `Send` (not `Sync`) — main-thread-only mutation, mirroring the `Pane` trait
//! discipline in `taji-chart::pane` (which carries the same rationale per the
//! engine's existing main-thread invariant).
//!
//! Beyond the minimum the trait carries `snapshot`, which `SetZOrder` /
//! `Delete` inverse synthesis in [`crate::undo`] uses.

use static_assertions::{assert_impl_all, assert_obj_safe};

use crate::geometry::{AnchorDelta, ChartAabb};
use crate::id::ObjectId;
use crate::snapshot::ChartObjectSnapshot;
use crate::source::ChartObjectSource;

/// One OHLCV bar. `#[repr(C)]` 48-byte layout (`i64 + 5×f64`).
#[derive(Copy, Clone, Debug, PartialEq)]
#[repr(C)]
pub struct Bar {
    pub time: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
}

/// Rendering destination: overlay on price chart or dedicated sub-pane with
/// independent Y-axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Placement {
    Overlay,
    Subplot,
}

/// Anchor-based, inspectable chart object — annotation, indicator, or future
/// variant. `dyn`-compatible.
pub trait ChartObject: Send + std::fmt::Debug {
    /// Globally-unique identity (UUID v7).
    fn id(&self) -> ObjectId;

    /// Provenance — owner (`User` / `Agent` / `Builtin`), desk, model, turn.
    fn source(&self) -> &ChartObjectSource;

    /// Cheap axis-aligned bounding box in chart-space coords (time-seconds ×
    /// price). Captured in the object's [`snapshot`](Self::snapshot).
    fn aabb(&self) -> ChartAabb;

    /// Capture the object's pre-mutation state for inverse synthesis (Delete +
    /// SetZOrder undo).
    ///
    /// Default impl is `todo!()` so any uncovered variant panics
    /// loudly with a clear "not implemented" message rather than the
    /// generic `unimplemented!()` text. Concrete `ChartObject` impls MUST
    /// override — the indicator-binding and annotation impls do.
    ///
    /// Callers (the undo log via
    /// [`UndoStack::record_with_snapshot`][crate::undo::UndoStack::record_with_snapshot])
    /// invoke this BEFORE applying a mutating [`ChartCommand`][crate::command::ChartCommand]
    /// so the returned snapshot reflects the pre-state.
    fn snapshot(&self) -> ChartObjectSnapshot {
        todo!("snapshot is not implemented for this ChartObject variant")
    }

    /// Display label for the legend chrome (e.g. "EMA(20)", "BB(20, 2.0)").
    /// Default returns an empty string; indicator bindings override with
    /// `metadata.name(params)` summary.
    fn display_label(&self) -> String {
        String::new()
    }

    /// Whether this object is currently visible (legend eye-toggle state).
    fn visible(&self) -> bool {
        true
    }

    /// Toggle visibility. Default flips the stored flag; concrete impls with
    /// custom storage override.
    fn set_visible(&mut self, _visible: bool) {}

    /// Lock state (manipulation guard). Default false; concrete impls with a
    /// `locked` field override.
    fn locked(&self) -> bool {
        false
    }

    /// Set lock state. Default no-op; concrete impls with a `locked` field
    /// override.
    fn set_locked(&mut self, _locked: bool) {}

    /// Render z-order within the chart-objects layer. Default 0; impls with a
    /// `z_index` field override.
    fn z_index(&self) -> i16 {
        0
    }

    /// Set render z-order. Default no-op; impls with a `z_index` field
    /// override.
    fn set_z_index(&mut self, _z_index: i16) {}

    /// Shift ALL anchors by `delta` (`ChartCommand::Clone`'s offset). Default
    /// no-op: bar-pinned objects like indicators have no chart-space anchors.
    fn translate(&mut self, _delta: AnchorDelta) {}

    /// Deep-copy this object with a fresh identity `new_id` at the SAME
    /// position (the caller applies any offset via [`translate`](Self::translate)
    /// afterward). For `ChartCommand::Clone`.
    ///
    /// Default `todo!()` — paired with [`snapshot`](Self::snapshot)'s
    /// loud-panic discipline: clone-ability is per-variant (not universal
    /// plumbing like [`as_any_mut`](Self::as_any_mut)), so an un-overridden
    /// variant panics loudly with a clear message rather than the trait forcing
    /// every test-double to implement it. `IndicatorBinding` and
    /// the annotation primitives override. dyn-safe (`&self`,
    /// returns `Box<dyn ChartObject>`).
    fn clone_with(&self, _new_id: ObjectId) -> Box<dyn ChartObject> {
        todo!("clone_with not implemented for this ChartObject variant")
    }

    /// Rendering destination: overlay on price chart or dedicated sub-pane.
    /// Default is `Overlay` — only indicator bindings override to `Subplot`.
    fn pane_kind(&self) -> Placement {
        Placement::Overlay
    }

    /// A stable hash of ALL visible state (identity, geometry, style, flags), so
    /// an edit that leaves the AABB untouched (a color/width/label/opacity
    /// tweak) still reads as a change. Default `0` opts out. `f64` fields are
    /// hashed via `to_bits()` (no `Hash` for floats).
    fn content_hash(&self) -> u64 {
        0
    }

    /// Mutable `Any` downcast hook — required for variant-specific apply
    /// paths that need to mutate concrete fields (e.g.
    /// `ChartCommand::UpdateIndicator` downcasts to `IndicatorBinding` and
    /// rewrites `params`). There is intentionally NO
    /// default impl: missing the override is a compile error, not a silent
    /// panic at the downcast call site. Every `ChartObject` impl writes the
    /// same one-liner `{ self }`.
    fn as_any_mut(&mut self) -> &mut dyn core::any::Any;

    /// Immutable `Any` downcast hook — the read-side mirror of `as_any_mut`,
    /// required by read-only consumers (`AnnotationStore::list`/`get`) that
    /// downcast `&dyn ChartObject` to a concrete type without a `&mut` borrow.
    /// REQUIRED (no default): a missing override is a
    /// compile error, not a silent panic. Every impl writes `{ self }`.
    fn as_any(&self) -> &dyn core::any::Any;
}

// Compile-time guarantees for the trait surface.
assert_obj_safe!(ChartObject);
assert_impl_all!(Box<dyn ChartObject>: Send);

#[cfg(test)]
mod tests {
    use super::Bar;

    #[test]
    fn bar_is_48_bytes() {
        assert_eq!(core::mem::size_of::<Bar>(), 48);
    }
}
