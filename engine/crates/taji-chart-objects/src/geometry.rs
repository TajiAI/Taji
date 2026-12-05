//! Geometry primitives for chart-object positioning + manipulation.
//!
//! [`ChartPoint`] for chart-space points; [`ChartAabb`]
//! for `trait::aabb()` spatial-index keys (consumed by the R-tree);
//! [`AnchorDelta`] for the clone offset;
//! [`ChartCommandError`] for command apply errors; [`ChartObjectState`] as
//! the mutation target for `ChartCommand::apply` (wires `objects` +
//! [`SpatialIndex`] + [`UndoStack`]).
//!
//! All coordinates are in CHART SPACE (time-seconds × price). The R-tree
//! consumes [`ChartAabb`] directly.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::id::ObjectId;
use crate::registry::IndicatorRegistry;
use crate::spatial::SpatialIndex;
use crate::undo::UndoStack;

/// A point in chart space.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChartPoint {
    pub time_secs: f64,
    pub price: f64,
}

/// An axis-aligned bounding box in chart space — cheap to compute from a
/// `ChartObject`'s anchors and the R-tree key.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChartAabb {
    pub time_min: f64,
    pub time_max: f64,
    pub price_min: f64,
    pub price_max: f64,
}

/// A delta applied to ALL anchors of an object (`ChartCommand::Clone`'s offset).
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AnchorDelta {
    pub d_time_secs: f64,
    pub d_price: f64,
}

/// Errors that a `ChartCommand` may return from `apply()`.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum ChartCommandError {
    #[error("unknown chart object: {id:?}")]
    UnknownObject { id: ObjectId },

    /// Attempted to `add` an object whose `ObjectId` is already present in
    /// `objects`. The add is rejected (no silent overwrite, no spatial-index
    /// double-insert). For a legitimate undo→redo cycle this never fires (the
    /// inverse `remove`d the object first, freeing the id); it only fires on a
    /// blind double-apply — a caller bug worth surfacing.
    #[error("duplicate chart object id: {id:?}")]
    DuplicateObject { id: ObjectId },

    #[error("object {id:?} cannot be moved (locked or readonly)")]
    Locked { id: ObjectId },

    /// Structural invariant violation: an object lives in
    /// [`ChartObjectState::objects`] but has no matching entry in
    /// [`ChartObjectState::spatial_index`]. Indicates that something bypassed
    /// the [`ChartObjectState::add`] / [`ChartObjectState::mutate`] /
    /// [`ChartObjectState::remove`] helpers and manipulated the underlying
    /// maps directly without keeping them in sync. Caller bug — log + abort
    /// the apply cycle.
    #[error("spatial-index invariant violation for object {id:?} (out of sync with objects map)")]
    SpatialIndexInvariantViolation { id: ObjectId },

    /// An indicator-shaped `ChartCommand` (`AddIndicator` / `UpdateIndicator`) was applied without an
    /// [`IndicatorRegistry`][crate::registry::IndicatorRegistry]. The
    /// registry parameter on `apply()` is `Option<...>` so non-indicator
    /// callers don't have to thread one through — but the indicator
    /// variants require it and short-circuit here when missing. Caller bug
    /// — wire the host's registry into the dispatch site.
    #[error("chart command requires an IndicatorRegistry but apply() was called with None")]
    RegistryRequired,

    /// The [`IndicatorRegistry`][crate::registry::IndicatorRegistry] returned
    /// an error during apply — transparent wrapper so callers can match on
    /// the inner [`RegistryError`][crate::registry::RegistryError] when they
    /// care (e.g., distinguishing `HandleMissing` from `InvalidParams`).
    #[error(transparent)]
    Registry(#[from] crate::registry::RegistryError),

    /// A [`ChartCommand::SetAnchors`][crate::command::ChartCommand] supplied
    /// [`AnnotationAnchors`][crate::annotation::AnnotationAnchors] whose shape
    /// does not match the target annotation's primitive (e.g. `Rectangle`
    /// anchors against a `Horizontal` line). `SetAnchors` replaces coordinates
    /// but must not change an annotation's primitive shape. The agent path
    /// resolves the target id at runtime, so this is a recoverable malformed
    /// command (structured error → the model's self-correction loop), NOT a
    /// caller bug — rejected before any mutation, so the object is unchanged.
    #[error("anchors shape does not match the primitive of chart object {id:?}")]
    AnchorShapeMismatch { id: ObjectId },

    /// A `SetAnchors` on a position put its stop and target on the wrong sides
    /// of the entry for the position's side (a long needs stop < entry <
    /// target, a short target < entry < stop). Rejected before any mutation.
    #[error("position {id:?}: a long needs stop < entry < target, a short target < entry < stop")]
    PositionSideOrder { id: ObjectId },
}

/// Engine-managed state for all `ChartObject`s in a chart pane. Holds the
/// trait-object collection, a chart-space [`SpatialIndex`] (R-tree cull for
/// hit-test + region queries), and an [`UndoStack`] (HLC-tagged forward-op log).
///
/// **HLC clock model**: the `undo_stack` carries
/// its own [`HlcClock`][crate::hlc::HlcClock] (constructed in
/// [`UndoStack::new`]) — monotonic within its own stream, which is all
/// process-local undo requires. CRDT cross-node ordering would revisit
/// via `Arc<HlcClock>` sharing per the rustdoc on
/// [`UndoStack::new_with_clock`].
///
/// **Mutation discipline**: all three fields are kept in sync by the
/// [`add`][Self::add] / [`remove`][Self::remove] / [`mutate`][Self::mutate]
/// helper methods. Direct field manipulation is supported (`pub` fields per
/// engine convention) but callers MUST maintain the invariant that every
/// object in `objects` has a matching entry in `spatial_index`. Use the
/// helpers when possible.
#[derive(Debug)]
pub struct ChartObjectState {
    /// Heterogeneous collection of all live `ChartObject`s keyed by
    /// [`ObjectId`]. Ownership lives here; the spatial index only carries the
    /// AABB key.
    pub objects: HashMap<ObjectId, Box<dyn crate::object::ChartObject>>,
    /// Chart-space R-tree cull for hit-test + marquee-select / lasso queries
    /// Sync with `objects` is the [`mutate`][Self::mutate] /
    /// [`add`][Self::add] / [`remove`][Self::remove] helpers' responsibility.
    pub spatial_index: SpatialIndex,
    /// HLC-tagged forward-op undo log. Carries its own HLC clock
    pub undo_stack: UndoStack,
}

// `ChartObjectState` follows the engine-only-minter discipline established by
// `ObjectId` / `SpatialIndex` / `UndoStack` — `Default` is
// deliberately not derived. `SpatialIndex` + `UndoStack` both suppress
// `clippy::new_without_default` (see `spatial.rs` + `undo.rs`); this struct
// inherits that discipline so a `#[derive(Default)]` on a parent struct can't
// silently fire and produce an orphan empty state.
#[allow(clippy::new_without_default)]
impl ChartObjectState {
    /// Construct an empty state with an empty object map, empty spatial index,
    /// and empty undo stack. Each component carries its own HLC clock per the
    /// two-independent-clocks discipline.
    #[must_use]
    pub fn new() -> Self {
        Self {
            objects: HashMap::new(),
            spatial_index: SpatialIndex::new(),
            undo_stack: UndoStack::new(),
        }
    }

    /// Insert `obj` into both `objects` and `spatial_index` atomically.
    /// Returns the inserted [`ObjectId`] on success, or
    /// [`ChartCommandError::DuplicateObject`] if an object with the same
    /// `ObjectId` is already present.
    ///
    /// Maintains the invariant that every object in `objects` has a matching
    /// entry in `spatial_index`. Prefer this over manual `objects.insert` +
    /// `spatial_index.insert`.
    ///
    /// **Uniqueness guard (guard-first ordering):** the `contains_key` check
    /// runs BEFORE any `spatial_index.insert`, so a rejected add leaves NOTHING
    /// behind — no overwrite of the existing object, no polluted spatial entry.
    /// The pre-guard code silently overwrote `objects` AND double-inserted into
    /// the spatial index (the R-tree has no dedup), corrupting both maps.
    ///
    /// **Idempotency / undo→redo:** a legitimate redo-after-undo never trips
    /// this — the undo inverse `remove`s the object first, freeing the id, so
    /// the redo's `add` sees a vacant slot. `DuplicateObject` only fires on a
    /// blind double-apply (the same forward command applied twice without an
    /// intervening remove) — a caller bug worth surfacing loudly.
    ///
    /// Insertion order (on the success path): `spatial_index` first, then
    /// `objects`. Both `insert` calls are infallible once past the guard
    /// (`HashMap` + R-tree both grow without fallible error paths). The
    /// ordering matches the "spatial index mirrors the authoritative objects
    /// map" discipline. If a future panic between the two ever occurs, the
    /// surviving spatial entry is a noise hit that `mutate` / `remove` will
    /// fail to resolve in `objects` (an explicit error surface), versus the
    /// inverse ordering where the noise would be a silent miss (harder to
    /// diagnose).
    pub fn add(
        &mut self,
        obj: Box<dyn crate::object::ChartObject>,
    ) -> Result<ObjectId, ChartCommandError> {
        let id = obj.id();
        if self.objects.contains_key(&id) {
            return Err(ChartCommandError::DuplicateObject { id });
        }
        let aabb = obj.aabb();
        self.spatial_index
            .insert(crate::spatial::SpatialEntry { id, aabb });
        self.objects.insert(id, obj);
        Ok(id)
    }

    /// Remove `id` from both `objects` and `spatial_index` atomically.
    /// Returns the removed object if it existed, or `None` if `id` was
    /// unknown.
    ///
    /// Maintains the invariant that every object in `objects` has a matching
    /// entry in `spatial_index`. Prefer this over manual `objects.remove` +
    /// `spatial_index.remove`.
    pub fn remove(&mut self, id: ObjectId) -> Option<Box<dyn crate::object::ChartObject>> {
        let removed = self.objects.remove(&id);
        if removed.is_some() {
            self.spatial_index.remove(id);
        }
        removed
    }

    /// Apply a mutation closure to the object at `id`, then atomically update
    /// the spatial index with the (possibly changed) `aabb()`. Use this for
    /// any in-place mutation that may change the object's bounding box
    /// (`SetAnchors`, anchor reflow, etc.).
    ///
    /// The post-mutation
    /// [`SpatialIndex::update`][crate::spatial::SpatialIndex::update] call is
    /// the atomic remove+reinsert that prevents a ghost-object hit-test race
    /// between separate `remove` / `insert` calls.
    ///
    /// # Errors
    /// - [`ChartCommandError::UnknownObject`] if `id` is not in `objects`.
    /// - [`ChartCommandError::SpatialIndexInvariantViolation`] if `id` is in
    ///   `objects` but not in `spatial_index` — a structural invariant
    ///   violation indicating something bypassed the helpers and manipulated
    ///   the underlying maps directly. Caller bug; log + abort the apply
    ///   cycle.
    ///
    /// # Panics during the mutation closure
    /// If the closure panics, the spatial index is NOT updated and may
    /// transiently disagree with the mutated object's new aabb (which the
    /// closure may have partially written via interior mutability). This is
    /// "best-effort before panic" — `ChartObjectState` is single-threaded
    /// (`&mut self` discipline mirroring `taji-chart::pane::Pane`), so the
    /// caller's panic unwinds to a single root which can choose to drop the
    /// whole state or restore from a snapshot. v1 does not attempt
    /// `catch_unwind`-based partial-rollback.
    pub fn mutate(
        &mut self,
        id: ObjectId,
        mutation: impl FnOnce(&mut dyn crate::object::ChartObject),
    ) -> Result<(), ChartCommandError> {
        let obj = self
            .objects
            .get_mut(&id)
            .ok_or(ChartCommandError::UnknownObject { id })?;
        mutation(obj.as_mut());
        let new_aabb = obj.aabb();
        // `spatial_index.update` may return `SpatialIndexError::NotFound` if
        // the object was somehow added to `objects` without being added to
        // the index — that's a structural invariant violation, not a
        // recoverable condition. Surface it as a `ChartCommandError` variant
        // so callers can log + abort the apply cycle.
        self.spatial_index
            .update(id, new_aabb)
            .map_err(|_| ChartCommandError::SpatialIndexInvariantViolation { id })?;
        Ok(())
    }

    /// Undo the most recent recorded mutation — borrow-split wrapper over
    /// [`UndoStack::undo`].
    ///
    /// **Why the split exists:** [`UndoStack::undo`] takes `&mut self` (the
    /// stack) AND `&mut ChartObjectState` (this struct), but the stack is a
    /// `pub` field of this struct. A naive `self.undo_stack.undo(self, …)`
    /// borrows `self` mutably twice (once for `self.undo_stack`, once for the
    /// `self` argument) and will not compile. We resolve it by
    /// [`std::mem::replace`]-ing the live stack out behind a fresh
    /// [`UndoStack::new`] placeholder, running the undo against the now
    /// stack-free `self`, then restoring the real stack. The split is SOUND
    /// because [`UndoStack::undo`]/[`UndoStack::redo`] mutate only
    /// `state.objects` + `state.spatial_index` (via the synthesized inverse's
    /// `apply`) — never `state.undo_stack` — so the temporarily-empty
    /// placeholder is never observed by the operation, and the cursor/entries
    /// the operation advances live on `stack`, which we write back verbatim.
    /// (`mem::replace` is used rather than `Default` because `UndoStack`
    /// deliberately does not derive `Default`; the placeholder is discarded.)
    ///
    /// `registry` is forwarded to the inverse's `apply`; annotation callers
    /// pass `None` (only indicator inverses need a registry).
    ///
    /// # Errors
    /// Propagates any [`ChartCommandError`] from the synthesized inverse's
    /// `apply` (see [`UndoStack::undo`]). Undo on an empty / exhausted stack is
    /// `Ok(())`.
    pub fn undo(
        &mut self,
        registry: Option<&dyn IndicatorRegistry>,
    ) -> Result<(), ChartCommandError> {
        let mut stack = std::mem::replace(&mut self.undo_stack, UndoStack::new());
        let r = stack.undo(self, registry);
        self.undo_stack = stack;
        r
    }

    /// Redo the next forward op past the undo cursor — borrow-split wrapper
    /// over [`UndoStack::redo`]. See [`undo`][Self::undo] for why the
    /// `mem::replace` split is required and why it is sound (the redo touches
    /// only `objects` + `spatial_index`, never `undo_stack`).
    ///
    /// # Errors
    /// Propagates any [`ChartCommandError`] from the forward op's `apply` (see
    /// [`UndoStack::redo`]). Redo at the end of the log is `Ok(())`.
    pub fn redo(
        &mut self,
        registry: Option<&dyn IndicatorRegistry>,
    ) -> Result<(), ChartCommandError> {
        let mut stack = std::mem::replace(&mut self.undo_stack, UndoStack::new());
        let r = stack.redo(self, registry);
        self.undo_stack = stack;
        r
    }
}

#[cfg(test)]
mod undo_redo_wrapper_tests {
    //! T12c-2 — `ChartObjectState::{undo, redo}` borrow-split wrappers.
    //!
    //! These exercise the wrappers' end-to-end effect on `objects` +
    //! `spatial_index` + the embedded `undo_stack` cursor. The `UndoStack`
    //! inverse-synthesis itself is covered in `tests/undo.rs`; here we prove the
    //! `mem::replace` split applies inverses to `self` and writes the advanced
    //! stack back.

    use super::*;
    use crate::{
        Anchor, Annotation, AnnotationScope, AnnotationStyle, ChartCommand, ChartObjectSource,
        DeskId, LineStyle, ObjectOwner,
    };
    use uuid::Uuid;

    fn mk_source() -> ChartObjectSource {
        ChartObjectSource {
            owner: ObjectOwner::User,
            desk_id: DeskId(Uuid::now_v7()),
            model: None,
            turn_id: None,
        }
    }

    fn mk_style() -> AnnotationStyle {
        AnnotationStyle {
            color: 0xFF_FF_FF_FF,
            width: 2.0,
            line_style: LineStyle::Solid,
            opacity: 1.0,
            text: None,
        }
    }

    /// A bare (non-extended) trendline so the aabb is finite endpoint bounds —
    /// `objects_near` distance queries return it (an extended/horizontal line
    /// has an infinite-time aabb that breaks squared-distance culling).
    fn mk_trendline() -> Annotation {
        Annotation::trendline(
            Anchor::TimePrice {
                time: 10.0,
                price: 5.0,
            },
            Anchor::TimePrice {
                time: 90.0,
                price: 25.0,
            },
            false,
            false,
            mk_style(),
            AnnotationScope::Desk,
            mk_source(),
        )
    }

    /// True if the spatial index returns `id` when queried near the midpoint of
    /// the bare trendline's [10,90]×[5,25] aabb.
    fn spatial_has(state: &ChartObjectState, id: ObjectId) -> bool {
        state
            .spatial_index
            .objects_near([50.0, 15.0], 100.0)
            .contains(&id)
    }

    #[test]
    fn undo_add_then_redo_roundtrips_objects_and_spatial_index() {
        let mut state = ChartObjectState::new();
        let ann = mk_trendline();
        let id = ann.id;

        // Apply AddAnnotation against state, then record it on the embedded
        // stack (mirrors the production gesture-release recording contract).
        ChartCommand::AddAnnotation {
            annotation: ann.clone(),
        }
        .apply(&mut state, None)
        .expect("add applied");
        state
            .undo_stack
            .record(ChartCommand::AddAnnotation { annotation: ann }, mk_source());
        assert!(state.objects.contains_key(&id), "present after add");
        assert!(spatial_has(&state, id), "indexed after add");
        assert_eq!(state.undo_stack.cursor(), 1);

        // Undo removes from BOTH objects and spatial_index, and retreats cursor.
        state.undo(None).expect("undo via wrapper");
        assert!(!state.objects.contains_key(&id), "objects gone after undo");
        assert!(!spatial_has(&state, id), "spatial entry gone after undo");
        assert_eq!(state.undo_stack.cursor(), 0, "cursor retreats to 0");

        // Redo re-applies the AddAnnotation, restoring both maps + cursor.
        state.redo(None).expect("redo via wrapper");
        assert!(state.objects.contains_key(&id), "objects back after redo");
        assert!(spatial_has(&state, id), "spatial entry back after redo");
        assert_eq!(state.undo_stack.cursor(), 1, "cursor advances back to 1");
    }

    #[test]
    fn undo_redo_on_fresh_and_exhausted_stack_is_ok_noop() {
        let mut state = ChartObjectState::new();
        // Fresh stack: undo + redo are silent no-ops at the ends.
        assert!(state.undo(None).is_ok(), "undo on empty stack is Ok");
        assert_eq!(state.undo_stack.cursor(), 0);
        assert!(state.redo(None).is_ok(), "redo past the end is Ok");
        assert_eq!(state.undo_stack.cursor(), 0);

        // With one recorded entry already undone, a second undo and a redo
        // past the end are both Ok no-ops.
        let ann = mk_trendline();
        ChartCommand::AddAnnotation {
            annotation: ann.clone(),
        }
        .apply(&mut state, None)
        .expect("add");
        state
            .undo_stack
            .record(ChartCommand::AddAnnotation { annotation: ann }, mk_source());
        state.undo(None).expect("undo");
        assert_eq!(state.undo_stack.cursor(), 0);
        state.undo(None).expect("second undo is no-op");
        assert_eq!(state.undo_stack.cursor(), 0, "cursor pinned at 0");
        state.redo(None).expect("redo");
        assert_eq!(state.undo_stack.cursor(), 1);
        state.redo(None).expect("redo past end is no-op");
        assert_eq!(state.undo_stack.cursor(), 1, "cursor pinned at len");
    }
}
