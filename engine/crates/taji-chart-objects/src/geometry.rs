//! Geometry primitives for chart-object positioning + manipulation.
//!
//! [`ChartPoint`] for chart-space points; [`ChartAabb`]
//! for an object's bounds (`ChartObject::aabb`);
//! [`AnchorDelta`] for the clone offset;
//! [`ChartCommandError`] for command apply errors; [`ChartObjectState`] as
//! the mutation target for `ChartCommand::apply` (wires `objects` +
//! [`UndoStack`]).
//!
//! All coordinates are in CHART SPACE (time-seconds × price).

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::id::ObjectId;
use crate::registry::IndicatorRegistry;
use crate::undo::UndoStack;

/// A point in chart space.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChartPoint {
    pub time_secs: f64,
    pub price: f64,
}

/// An axis-aligned bounding box in chart space — cheap to compute from a
/// `ChartObject`'s anchors.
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
    /// `objects`. The add is rejected (no silent overwrite). For a legitimate
    /// undo→redo cycle this never fires (the inverse `remove`d the object
    /// first, freeing the id); it only fires on a blind double-apply — a
    /// caller bug worth surfacing.
    #[error("duplicate chart object id: {id:?}")]
    DuplicateObject { id: ObjectId },

    #[error("object {id:?} cannot be moved (locked or readonly)")]
    Locked { id: ObjectId },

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
/// trait-object collection and an [`UndoStack`] (HLC-tagged forward-op log).
///
/// **HLC clock model**: the `undo_stack` carries
/// its own [`HlcClock`][crate::hlc::HlcClock] (constructed in
/// [`UndoStack::new`]) — monotonic within its own stream, which is all
/// process-local undo requires. CRDT cross-node ordering would revisit
/// via `Arc<HlcClock>` sharing per the rustdoc on
/// [`UndoStack::new_with_clock`].
#[derive(Debug)]
pub struct ChartObjectState {
    /// Heterogeneous collection of all live `ChartObject`s keyed by
    /// [`ObjectId`].
    pub objects: HashMap<ObjectId, Box<dyn crate::object::ChartObject>>,
    /// HLC-tagged forward-op undo log. Carries its own HLC clock
    pub undo_stack: UndoStack,
}

// `ChartObjectState` follows the engine-only-minter discipline established by
// `ObjectId` / `UndoStack` — `Default` is deliberately not derived.
// `UndoStack` suppresses `clippy::new_without_default` (see `undo.rs`); this
// struct inherits that discipline so a `#[derive(Default)]` on a parent struct
// can't silently fire and produce an orphan empty state.
#[allow(clippy::new_without_default)]
impl ChartObjectState {
    /// Construct an empty state with an empty object map and an empty undo
    /// stack.
    #[must_use]
    pub fn new() -> Self {
        Self {
            objects: HashMap::new(),
            undo_stack: UndoStack::new(),
        }
    }

    /// Insert `obj` into `objects`. Returns the inserted [`ObjectId`].
    ///
    /// # Errors
    /// [`ChartCommandError::DuplicateObject`] if an object with the same
    /// `ObjectId` is already present; the existing object is unchanged.
    pub fn add(
        &mut self,
        obj: Box<dyn crate::object::ChartObject>,
    ) -> Result<ObjectId, ChartCommandError> {
        let id = obj.id();
        match self.objects.entry(id) {
            Entry::Occupied(_) => Err(ChartCommandError::DuplicateObject { id }),
            Entry::Vacant(slot) => {
                slot.insert(obj);
                Ok(id)
            }
        }
    }

    /// Remove `id` from `objects`. Returns the removed object if it existed,
    /// or `None` if `id` was unknown.
    pub fn remove(&mut self, id: ObjectId) -> Option<Box<dyn crate::object::ChartObject>> {
        self.objects.remove(&id)
    }

    /// Apply a mutation closure to the object at `id`.
    ///
    /// # Errors
    /// [`ChartCommandError::UnknownObject`] if `id` is not in `objects`.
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
    /// `state.objects` (via the synthesized inverse's `apply`) — never
    /// `state.undo_stack` — so the temporarily-empty placeholder is never
    /// observed by the operation, and the cursor/entries the operation
    /// advances live on `stack`, which we write back verbatim.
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
    /// only `objects`, never `undo_stack`).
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
    //! These exercise the wrappers' end-to-end effect on `objects` + the
    //! embedded `undo_stack` cursor. The `UndoStack` inverse-synthesis itself is
    //! covered in `tests/undo.rs`; here we prove the `mem::replace` split applies
    //! inverses to `self` and writes the advanced stack back.

    use super::*;
    use crate::{
        Anchor, Annotation, AnnotationScope, AnnotationStyle, ChartCommand, ChartObjectSource,
        DeskId, LineStyle, ObjectOwner,
    };

    fn mk_source() -> ChartObjectSource {
        ChartObjectSource {
            owner: ObjectOwner::User,
            desk_id: DeskId(taji_types::ids::mint("desk")),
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

    #[test]
    fn undo_and_redo_move_the_objects_and_the_cursor_and_stop_at_each_end() {
        let mut state = ChartObjectState::new();
        assert!(state.undo(None).is_ok(), "undo on empty stack is Ok");
        assert_eq!(state.undo_stack.cursor(), 0);
        assert!(state.redo(None).is_ok(), "redo past the end is Ok");
        assert_eq!(state.undo_stack.cursor(), 0);

        // Apply AddAnnotation against state, then record it on the embedded
        // stack (mirrors the production gesture-release recording contract).
        let ann = mk_trendline();
        let id = ann.id;
        ChartCommand::AddAnnotation {
            annotation: ann.clone(),
        }
        .apply(&mut state, None)
        .expect("add applied");
        state
            .undo_stack
            .record(ChartCommand::AddAnnotation { annotation: ann }, mk_source());
        assert!(state.objects.contains_key(&id), "present after add");
        assert_eq!(state.undo_stack.cursor(), 1);

        state.undo(None).expect("undo via wrapper");
        assert!(!state.objects.contains_key(&id), "objects gone after undo");
        assert_eq!(state.undo_stack.cursor(), 0, "cursor retreats to 0");
        state.undo(None).expect("second undo is no-op");
        assert_eq!(state.undo_stack.cursor(), 0, "cursor pinned at 0");

        state.redo(None).expect("redo via wrapper");
        assert!(state.objects.contains_key(&id), "objects back after redo");
        assert_eq!(state.undo_stack.cursor(), 1, "cursor advances back to 1");
        state.redo(None).expect("redo past end is no-op");
        assert_eq!(state.undo_stack.cursor(), 1, "cursor pinned at len");
    }
}
