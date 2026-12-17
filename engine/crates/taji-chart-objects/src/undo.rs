//! HLC-tagged forward-op undo log.
//!
//! Records every applied [`ChartCommand`] with its HLC timestamp + provenance,
//! then synthesizes inverses lazily at [`undo`][UndoStack::undo] time. This
//! preserves CRDT forward-compat — the log can be replayed deterministically
//! without committing to specific inverse formulas at record time (pre-computed undo inverses are rejected).
//!
//! ## Inverse-synthesis truth table (scope)
//!
//! Twelve [`ChartCommand`] variants are in scope; their inverses
//! synthesize as follows:
//!
//! | Variant                | Inverse synthesis                                          | Requires snapshot |
//! |------------------------|------------------------------------------------------------|-------------------|
//! | `SetVisible`           | flip the bool                                              | no                |
//! | `SetLocked`            | flip the bool                                              | no                |
//! | `SetZOrder`            | `SetZOrder { id, z_index: pre.z_index }`                   | yes               |
//! | `Delete`               | indicator payloads → `AddIndicator { ... }`; annotation payloads → `AddAnnotation { annotation }` | yes |
//! | `Clone`                | `Delete { id: clone_record.new_id }`                       | no                |
//! | `AddIndicator`         | `RemoveIndicator { id }`                                   | no                |
//! | `UpdateIndicator`      | `UpdateIndicator { id, new_params: pre.params }`              | yes        |
//! | `RemoveIndicator`      | `AddIndicator { id, definition, params, source } from snapshot` | yes       |
//! | `AddAnnotation`        | `Delete { id: annotation.id }`                            | no                |
//! | `UpdateAnnotation`     | `UpdateAnnotation { id, patch: AnnotationPatch::inverse_from(pre, fwd) }` | yes |
//! | `SetAnchors`           | `SetAnchors { id, anchors: AnnotationAnchors::of(pre.primitive) }` (restore prior anchors verbatim) | yes |
//!
//! Variants requiring a snapshot expect the caller to capture
//! `obj.snapshot()` BEFORE applying `op` and pass it to
//! [`record_with_snapshot`][UndoStack::record_with_snapshot]. The indicator
//! payload variants read `IndicatorBindingSnapshot { definition, params }` out of
//! `snapshot.kind_payload`; the annotation payload variants read the full prior
//! [`Annotation`][crate::annotation::Annotation] out of `AnnotationSnapshot`;
//! `pre.source` carries the original provenance attribution.

use crate::command::ChartCommand;
use crate::geometry::{ChartCommandError, ChartObjectState};
use crate::hlc::{HlcClock, HybridLogicalClock};
use crate::registry::IndicatorRegistry;
use crate::snapshot::{ChartObjectSnapshot, ChartObjectSnapshotPayload};
use crate::source::ChartObjectSource;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};

/// Process-global mint for [`EditSeq`]. Starts at 1 so `EditSeq(0)` can never
/// collide with a recorded entry (useful as a pre-history watermark).
static NEXT_EDIT_SEQ: AtomicU64 = AtomicU64::new(1);

/// Cross-stack total-order stamp on every recorded mutation.
///
/// Per-stack HLC clocks are deliberately uncoordinated (each [`UndoStack`]
/// owns its own [`HlcClock`]), so no cross-symbol / cross-scope ordering
/// exists between stacks — but the Cmd+Z arbitration between the annotation
/// and pane-object stacks needs an exact total order. `EditSeq` provides it: minted from a process-global
/// `AtomicU64` inside [`UndoStack::record_with_snapshot`], so every entry in
/// the process is totally ordered with zero construction-site plumbing. The
/// HLC stamp is untouched — it remains the CRDT-forward-compat stamp.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EditSeq(pub u64);

impl EditSeq {
    /// Mint the next process-global sequence value. `Relaxed` suffices: the
    /// only invariant is uniqueness + total order of the values themselves
    /// (the atomic RMW provides both); no other memory is published under
    /// this counter.
    pub fn mint() -> Self {
        Self(NEXT_EDIT_SEQ.fetch_add(1, Ordering::Relaxed))
    }
}

/// One recorded mutation: the forward op + HLC stamp + provenance source +
/// optional pre-mutation snapshot.
#[derive(Clone, Debug)]
pub struct UndoLogEntry {
    /// The forward [`ChartCommand`] that was recorded.
    pub op: ChartCommand,
    /// HLC stamp assigned at record time (strictly monotonic within the stack).
    pub hlc: HybridLogicalClock,
    /// Process-global total-order stamp (strictly monotonic ACROSS stacks) —
    /// the cross-stack Cmd+Z arbitration key. See [`EditSeq`].
    pub seq: EditSeq,
    /// Provenance — user / agent / built-in attribution carried with the entry.
    pub source: ChartObjectSource,
    /// Pre-mutation snapshot, captured by the caller via
    /// [`ChartObject::snapshot`][crate::object::ChartObject::snapshot] BEFORE
    /// applying [`op`][Self::op].
    ///
    /// Required for `SetZOrder` + `Delete` inverse synthesis; `None` for
    /// variants whose inverse is derivable from the forward op alone
    /// (`SetVisible`, `SetLocked`, `Clone`).
    /// Callers that record via [`UndoStack::record`] supply `None`; the
    /// [`UndoStack::record_with_snapshot`] entry point is the canonical path
    /// for snapshot-requiring variants.
    pub pre_state: Option<ChartObjectSnapshot>,
}

/// A chart step in the words `chart/undo` and `chart/redo` answer it with.
#[derive(Copy, Clone, Debug, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
pub enum UndoAct {
    #[serde(rename = "add indicator")]
    AddIndicator,
    #[serde(rename = "edit indicator")]
    EditIndicator,
    #[serde(rename = "remove indicator")]
    RemoveIndicator,
    #[serde(rename = "add drawing")]
    AddDrawing,
    #[serde(rename = "restyle drawing")]
    RestyleDrawing,
    #[serde(rename = "move drawing")]
    MoveDrawing,
    #[serde(rename = "delete drawing")]
    DeleteDrawing,
    #[serde(rename = "copy drawing")]
    CopyDrawing,
    #[serde(rename = "show")]
    Show,
    #[serde(rename = "hide")]
    Hide,
    #[serde(rename = "lock")]
    Lock,
    #[serde(rename = "unlock")]
    Unlock,
    #[serde(rename = "reorder")]
    Reorder,
    #[serde(rename = "move pane")]
    MovePane,
    #[serde(rename = "move indicator")]
    MoveIndicator,
    #[serde(rename = "log scale")]
    LogScale,
    #[serde(rename = "resize pane")]
    ResizePane,
    #[serde(rename = "collapse pane")]
    CollapsePane,
    #[serde(rename = "maximize pane")]
    MaximizePane,
    #[serde(rename = "restore pane")]
    RestorePane,
    #[serde(rename = "edit settings")]
    EditSettings,
}

impl UndoLogEntry {
    /// The change in a user's words, for the note an undo or redo shows.
    #[must_use]
    pub fn act(&self) -> UndoAct {
        match &self.op {
            ChartCommand::SetVisible { visible: true, .. } => UndoAct::Show,
            ChartCommand::SetVisible { .. } => UndoAct::Hide,
            ChartCommand::SetLocked { locked: true, .. } => UndoAct::Lock,
            ChartCommand::SetLocked { .. } => UndoAct::Unlock,
            ChartCommand::SetZOrder { .. } => UndoAct::Reorder,
            ChartCommand::Delete { .. } => match self.pre_state.as_ref().map(|s| &s.kind_payload) {
                Some(ChartObjectSnapshotPayload::Indicator(_)) => UndoAct::RemoveIndicator,
                _ => UndoAct::DeleteDrawing,
            },
            ChartCommand::Clone { .. } => UndoAct::CopyDrawing,
            ChartCommand::AddIndicator { .. } => UndoAct::AddIndicator,
            ChartCommand::UpdateIndicator { .. } => UndoAct::EditIndicator,
            ChartCommand::RemoveIndicator { .. } => UndoAct::RemoveIndicator,
            ChartCommand::AddAnnotation { .. } => UndoAct::AddDrawing,
            ChartCommand::UpdateAnnotation { .. } => UndoAct::RestyleDrawing,
            ChartCommand::SetAnchors { .. } => UndoAct::MoveDrawing,
        }
    }
}

/// Maximum number of entries retained in the undo log. Bounded
/// guidance — old entries fall off the front when capacity is reached.
pub const UNDO_STACK_CAPACITY: usize = 200;

/// Forward-op undo log with cursor for redo. Bounded at [`UNDO_STACK_CAPACITY`].
///
/// The cursor distinguishes "what's been recorded" from "what's currently
/// applied to state": after [`undo`][Self::undo] decrements the cursor, the
/// entry past the cursor is still in the log (so [`redo`][Self::redo] can
/// re-apply it). A new [`record`][Self::record] after [`undo`][Self::undo]
/// truncates the redo tail.
pub struct UndoStack {
    entries: VecDeque<UndoLogEntry>,
    /// Cursor position: index of the entry that [`redo`][Self::redo] would
    /// re-apply next. Equals `entries.len()` when no redo is pending (cursor
    /// is at the end of the log). [`undo`][Self::undo] targets the entry at
    /// `cursor - 1`.
    cursor: usize,
    clock: HlcClock,
}

// Manual `Debug` impl because `HlcClock` holds a `Box<dyn Fn>` for the
// injectable wall clock and cannot itself derive `Debug`. We elide the
// clock body and surface only the stack shape, which is what consumers
// actually want to print.
impl std::fmt::Debug for UndoStack {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UndoStack")
            .field("entries", &self.entries)
            .field("cursor", &self.cursor)
            .field("clock", &"HlcClock { .. }")
            .finish()
    }
}

// `UndoStack` follows the same engine-only-minter discipline as `ObjectId` /
// `SpatialIndex` — `Default` is deliberately not derived. Beyond
// the general rationale (see `id.rs`), `Default` here would silently mint a
// fresh `HlcClock` that doesn't coordinate with the engine's primary clock,
// breaking the global HLC ordering invariant the moment a parent struct
// `#[derive(Default)]`s.
#[allow(clippy::new_without_default)]
impl UndoStack {
    /// Construct an empty undo stack with its own internal HLC clock.
    #[must_use]
    pub fn new() -> Self {
        Self {
            entries: VecDeque::with_capacity(UNDO_STACK_CAPACITY),
            cursor: 0,
            clock: HlcClock::new(),
        }
    }

    /// Construct an undo stack with an external HLC clock — for tests that
    /// need to coordinate clock ticks across multiple stacks against a single
    /// frozen DI clock.
    ///
    /// **Note on production clock ownership**: `HlcClock` is intentionally
    /// neither `Clone` nor wrapped in `Arc` (see `hlc.rs`) — each stack owns
    /// an independent clock (monotonic within itself, no cross-stack
    /// ordering; the process-global [`EditSeq`] is the cross-stack order).
    /// `Arc<HlcClock>` sharing is the CRDT-cross-node scope.
    #[must_use]
    pub fn new_with_clock(clock: HlcClock) -> Self {
        Self {
            entries: VecDeque::with_capacity(UNDO_STACK_CAPACITY),
            cursor: 0,
            clock,
        }
    }

    /// Record a forward op + source — no pre-state snapshot.
    ///
    /// **Recording primitive — production code MUST NOT call this directly.**
    /// All recorded mutations flow through
    /// [`record_and_apply`][crate::recording::record_and_apply].
    /// The no-snapshot form is sufficient for
    /// variants whose inverse is derivable from the forward op alone
    /// (`SetVisible`, `SetLocked`, `Clone`); a
    /// snapshot-requiring variant recorded through here gets a `None` inverse
    /// at undo time (cursor decrements without applying anything).
    ///
    /// Returns the HLC stamped onto this entry. See
    /// [`record_with_snapshot`][Self::record_with_snapshot] for the full
    /// capacity / redo-truncation semantics.
    pub fn record(&mut self, op: ChartCommand, source: ChartObjectSource) -> HybridLogicalClock {
        self.record_with_snapshot(op, source, None)
    }

    /// Record a forward op + source + optional pre-mutation snapshot.
    ///
    /// **Recording primitive — production code MUST NOT call this directly**
    /// (see [`record`][Self::record]; the canonical entry points in
    /// `recording.rs` own the snapshot capture-order contract: the snapshot is
    /// taken from live state BEFORE the apply mutates / removes the target).
    ///
    /// Returns the HLC stamped onto this entry. If the stack is at capacity,
    /// evicts the oldest entry. Recording invalidates any pending redo —
    /// entries past the current cursor are truncated before the new entry
    /// lands. Snapshot-requiring variants per the truth table: `SetZOrder`
    /// (needs `pre.z_index`), `Delete` (full payload to revive the object),
    /// `UpdateAnnotation` / `SetAnchors` (prior annotation state),
    /// `UpdateIndicator` / `RemoveIndicator` (prior binding).
    pub fn record_with_snapshot(
        &mut self,
        op: ChartCommand,
        source: ChartObjectSource,
        pre_state: Option<ChartObjectSnapshot>,
    ) -> HybridLogicalClock {
        let hlc = self.clock.now();
        // Truncate any pending redo entries past the cursor.
        if self.cursor < self.entries.len() {
            self.entries.truncate(self.cursor);
        }
        if self.entries.len() >= UNDO_STACK_CAPACITY && self.entries.pop_front().is_some() {
            // The popped entry shifts the cursor down by one to preserve
            // its meaning (index of the next-to-redo entry). When the cursor
            // is already at 0 the saturating sub keeps it pinned there.
            self.cursor = self.cursor.saturating_sub(1);
        }
        self.entries.push_back(UndoLogEntry {
            op,
            hlc,
            seq: EditSeq::mint(),
            source,
            pre_state,
        });
        self.cursor = self.entries.len();
        hlc
    }

    /// Undo the most recent op. Moves the cursor back one. Synthesizes the
    /// inverse via the private `synthesize_inverse` helper (see module
    /// rustdoc for the inverse truth table) and applies it; returns `Err`
    /// only when the underlying apply fails. Variants whose inverse is
    /// derivable as `None` (a snapshot-requiring
    /// op the caller fed `None` for) decrement the cursor without applying anything — the redo cursor
    /// accounting remains consistent.
    ///
    /// `registry` is forwarded to `inverse.apply` to satisfy indicator-shape
    /// inverses (`RemoveIndicator`'s inverse is `AddIndicator`, which needs
    /// the host's `IndicatorRegistry` to rehydrate the binding). Non-indicator
    /// callers pass `None`.
    ///
    /// Calling [`undo`][Self::undo] on an empty stack (or with the cursor
    /// already at 0) is a silent no-op — callers may check
    /// [`cursor`][Self::cursor] first if they want to differentiate.
    ///
    /// # Errors
    /// Propagates any [`ChartCommandError`] returned by the inverse's
    /// `apply`, e.g., `UnknownObject` when the target was already deleted
    /// outside the undo log's view, or `RegistryRequired` when an indicator
    /// inverse needs a registry that wasn't supplied.
    pub fn undo(
        &mut self,
        state: &mut ChartObjectState,
        registry: Option<&dyn IndicatorRegistry>,
    ) -> Result<(), ChartCommandError> {
        if self.cursor == 0 {
            return Ok(());
        }
        let entry = &self.entries[self.cursor - 1];
        let inverse = synthesize_inverse(&entry.op, entry.pre_state.as_ref());
        self.cursor -= 1;
        if let Some(inv) = inverse {
            inv.apply(state, registry)?;
        }
        Ok(())
    }

    /// Redo the next forward op past the cursor — re-applies it
    /// (borrow-not-consume) and advances the cursor.
    ///
    /// The cursor advances before `apply` is invoked, mirroring the
    /// [`undo`][Self::undo] cursor discipline: a failed apply is still
    /// "redo-attempted" from the log's accounting perspective. This keeps
    /// the framework testable end-to-end.
    ///
    /// `registry` is forwarded to `op.apply` (indicator variants need it).
    ///
    /// Calling [`redo`][Self::redo] when the cursor is already at the end
    /// of the log is a silent no-op.
    ///
    /// # Errors
    /// Propagates any [`ChartCommandError`] returned by the forward op's
    /// `apply`. The cursor still advances on error — the caller decides
    /// whether to roll back via a subsequent [`undo`][Self::undo].
    pub fn redo(
        &mut self,
        state: &mut ChartObjectState,
        registry: Option<&dyn IndicatorRegistry>,
    ) -> Result<(), ChartCommandError> {
        if self.cursor >= self.entries.len() {
            return Ok(());
        }
        // Clone the op out of the entry so we can advance the cursor before
        // calling apply (no borrow-and-mutate conflict on `self`).
        let op = self.entries[self.cursor].op.clone();
        self.cursor += 1;
        op.apply(state, registry)
    }

    /// Number of recorded entries (does not change on [`undo`][Self::undo] —
    /// only on [`record`][Self::record] and capacity eviction).
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True if the stack has no recorded entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns the cursor position — index of the entry
    /// [`redo`][Self::redo] would re-apply next. Equals [`len`][Self::len]
    /// when no redo is pending.
    #[must_use]
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Read-only iterator over recorded entries in oldest→newest order.
    /// Allows tests + future agent-proposal flows to inspect the log without
    /// granting mutation rights to `entries` or `cursor`.
    pub fn entries(&self) -> impl Iterator<Item = &UndoLogEntry> {
        self.entries.iter()
    }

    /// [`EditSeq`] of the entry [`undo`][Self::undo] would target next
    /// (`cursor − 1`), if any — the cross-stack Cmd+Z arbitration input
    /// .
    #[must_use]
    pub fn peek_undo_seq(&self) -> Option<EditSeq> {
        self.peek(false).map(|e| e.seq)
    }

    /// [`EditSeq`] of the entry [`redo`][Self::redo] would re-apply next
    /// (`cursor`), if any.
    #[must_use]
    pub fn peek_redo_seq(&self) -> Option<EditSeq> {
        self.peek(true).map(|e| e.seq)
    }

    /// The entry [`undo`][Self::undo] (or, with `redo`, [`redo`][Self::redo])
    /// would act on next.
    #[must_use]
    pub fn peek(&self, redo: bool) -> Option<&UndoLogEntry> {
        if redo {
            self.entries.get(self.cursor)
        } else {
            self.cursor.checked_sub(1).and_then(|i| self.entries.get(i))
        }
    }
}

/// Lazy inverse synthesis.
///
/// Returns `None` when a snapshot-requiring variant was recorded without one. Snapshot-requiring variants (`SetZOrder`,
/// `UpdateIndicator`, `RemoveIndicator`, `Delete`, `UpdateAnnotation`,
/// `SetAnchors`) also guard against `pre.id != op.id` mismatches (caller-bug
/// malformed entries) by returning `None` rather than panicking, and against a
/// payload-kind mismatch (an indicator command against an annotation snapshot,
/// or vice versa) the same way.
fn synthesize_inverse(
    op: &ChartCommand,
    pre_state: Option<&ChartObjectSnapshot>,
) -> Option<ChartCommand> {
    match op {
        ChartCommand::SetVisible { id, visible } => Some(ChartCommand::SetVisible {
            id: *id,
            visible: !*visible,
        }),
        ChartCommand::SetLocked { id, locked } => Some(ChartCommand::SetLocked {
            id: *id,
            locked: !*locked,
        }),
        ChartCommand::SetZOrder { id, z_index: _ } => {
            // Forward z_index is intentionally ignored — the inverse restores
            // `pre.z_index`. Snapshot/id sanity check below guards against
            // wrong-object mutation on caller-bug mismatched snapshots.
            let pre = pre_state?;
            if pre.id != *id {
                return None;
            }
            Some(ChartCommand::SetZOrder {
                id: *id,
                z_index: pre.z_index,
            })
        }
        ChartCommand::Clone { new_id, .. } => Some(ChartCommand::Delete { id: *new_id }),
        ChartCommand::Delete { id } => {
            // Indicator-payload `Delete`s undo via
            // `AddIndicator` reconstructed from the snapshot; annotation-payload
            // `Delete`s undo via `AddAnnotation` reviving the full prior
            // annotation. The explicit `match` (no wildcard) is deliberate — a
            // future `ChartObjectSnapshotPayload` variant fails to compile here
            // and forces a deliberate undo-synthesis decision (vs a wildcard
            // that would silently no-op the new variant's undo). Same pattern in
            // `UpdateIndicator` / `RemoveIndicator` / `UpdateAnnotation` arms.
            let pre = pre_state?;
            if pre.id != *id {
                return None;
            }
            match &pre.kind_payload {
                ChartObjectSnapshotPayload::Indicator(ind) => Some(ChartCommand::AddIndicator {
                    id: *id,
                    definition: ind.definition.clone(),
                    params: ind.params.clone(),
                    source: pre.source.clone(),
                }),
                ChartObjectSnapshotPayload::Annotation(ann) => Some(ChartCommand::AddAnnotation {
                    annotation: ann.annotation.clone(),
                }),
            }
        }
        ChartCommand::AddIndicator { id, .. } => {
            // No snapshot needed — the inverse is "remove the object we just
            // added," and the id alone identifies it.
            Some(ChartCommand::RemoveIndicator { id: *id })
        }
        ChartCommand::UpdateIndicator { id, .. } => {
            let pre = pre_state?;
            if pre.id != *id {
                return None;
            }
            match &pre.kind_payload {
                ChartObjectSnapshotPayload::Indicator(ind) => Some(ChartCommand::UpdateIndicator {
                    id: *id,
                    new_params: Some(ind.params.clone()),
                }),
                // An indicator command recorded against an annotation snapshot
                // is a caller bug (mismatched op/snapshot) → no inverse.
                ChartObjectSnapshotPayload::Annotation(_) => None,
            }
        }
        ChartCommand::RemoveIndicator { id } => {
            let pre = pre_state?;
            if pre.id != *id {
                return None;
            }
            match &pre.kind_payload {
                ChartObjectSnapshotPayload::Indicator(ind) => Some(ChartCommand::AddIndicator {
                    id: *id,
                    definition: ind.definition.clone(),
                    params: ind.params.clone(),
                    source: pre.source.clone(),
                }),
                // An indicator command recorded against an annotation snapshot
                // is a caller bug (mismatched op/snapshot) → no inverse.
                ChartObjectSnapshotPayload::Annotation(_) => None,
            }
        }
        ChartCommand::AddAnnotation { annotation } => {
            // No snapshot needed — the inverse is "delete the object we just
            // added," and the annotation's id identifies it.
            Some(ChartCommand::Delete { id: annotation.id })
        }
        ChartCommand::UpdateAnnotation { id, patch } => {
            let pre = pre_state?;
            if pre.id != *id {
                return None;
            }
            match &pre.kind_payload {
                ChartObjectSnapshotPayload::Annotation(ann) => {
                    Some(ChartCommand::UpdateAnnotation {
                        id: *id,
                        patch: crate::annotation::AnnotationPatch::inverse_from(
                            &ann.annotation,
                            patch,
                        ),
                    })
                }
                // An annotation command recorded against an indicator snapshot
                // is a caller bug (mismatched op/snapshot) → no inverse.
                ChartObjectSnapshotPayload::Indicator(_) => None,
            }
        }
        ChartCommand::SetAnchors { id, anchors: _ } => {
            // Snapshot-based inverse: restore the prior anchors VERBATIM. The
            // forward `anchors` are intentionally ignored — the inverse is
            // `SetAnchors(of(pre.primitive))`. Absolute restore is byte-identical because `SetAnchors` touches
            // ONLY anchors and the `Annotation` is clockless (no `modified_at`
            // drifts under the write — see the `Annotation` struct rustdoc), so
            // re-setting the prior anchors fully reverses the forward op. Guards
            // mirror the other snapshot arms (id mismatch / indicator payload →
            // caller bug → None).
            let pre = pre_state?;
            if pre.id != *id {
                return None;
            }
            match &pre.kind_payload {
                ChartObjectSnapshotPayload::Annotation(ann) => Some(ChartCommand::SetAnchors {
                    id: *id,
                    anchors: crate::annotation::AnnotationAnchors::of(&ann.annotation.primitive),
                }),
                // A `SetAnchors` recorded against an indicator snapshot is a
                // caller bug (mismatched op/snapshot) → no inverse.
                ChartObjectSnapshotPayload::Indicator(_) => None,
            }
        }
    }
}
