//! The canonical recording entry point.
//!
//! **Substrate-wide invariant: bare
//! `UndoStack::record*` has ZERO production callers outside this module.**
//! Every recorded mutation flows through [`record_and_apply`] (or
//! [`record_and_apply_from`], its step returning to given params) —
//! snapshot-capture → apply → **record only on Ok**. Eliminates the dud-entry
//! class substrate-wide: the previous record-before-apply discipline stranded
//! a no-op Cmd+Z entry whenever the apply failed, forcing every caller to peek
//! defensively first. It stamps an [`EditSeq`][crate::undo::EditSeq] like any
//! entry.

use crate::command::ChartCommand;
use crate::geometry::{ChartCommandError, ChartObjectState};
use crate::id::ObjectId;
use crate::registry::IndicatorRegistry;
use crate::snapshot::ChartObjectSnapshotPayload;
use crate::source::ChartObjectSource;

/// Which [`ChartCommand`] variants require a pre-mutation snapshot for
/// inverse synthesis, per the truth table in the `undo` module rustdoc.
/// Returns the id of the object that must be snapshotted BEFORE apply.
///
/// This is the canonical copy (it includes the indicator variants —
/// `UpdateIndicator` / `RemoveIndicator` — which the annotation-only
/// predecessor in `taji::annotation_apply` omitted as out-of-scope).
#[must_use]
pub fn needs_snapshot(cmd: &ChartCommand) -> Option<ObjectId> {
    match cmd {
        ChartCommand::Delete { id }
        | ChartCommand::SetZOrder { id, .. }
        // SetAnchors' inverse restores the prior anchors verbatim from the
        // snapshot.
        | ChartCommand::UpdateAnnotation { id, .. }
        | ChartCommand::SetAnchors { id, .. }
        | ChartCommand::UpdateIndicator { id, .. }
        | ChartCommand::RemoveIndicator { id } => Some(*id),
        _ => None,
    }
}

/// Snapshot-capture → apply → **record only on Ok**.
///
/// The pre-mutation snapshot is captured from `state.objects` before the
/// apply mutates / removes the target (the capture-order contract from the
/// undo truth table). A failed apply records NOTHING and propagates the
/// error — chart state and the undo log stay consistent by construction.
///
/// `registry` is forwarded to `apply` (indicator variants need the host's
/// [`IndicatorRegistry`]; annotation-only callers pass `None`).
///
/// # Errors
/// Propagates the [`ChartCommandError`] from `cmd.apply` verbatim (e.g.
/// `UnknownObject`, `Locked`, `RegistryRequired`).
pub fn record_and_apply(
    state: &mut ChartObjectState,
    cmd: &ChartCommand,
    source: ChartObjectSource,
    registry: Option<&dyn IndicatorRegistry>,
) -> Result<(), ChartCommandError> {
    let snapshot = needs_snapshot(cmd)
        .and_then(|id| state.objects.get(&id))
        .map(|obj| obj.snapshot());
    cmd.apply(state, registry)?;
    state
        .undo_stack
        .record_with_snapshot(cmd.clone(), source, snapshot);
    Ok(())
}

/// [`record_and_apply`] whose step returns to `was`: an indicator's params
/// before a run of [`apply_unrecorded`] previews, in place of the previewed
/// params the chart shows now. The settings dialog's Ok: one undo step back to
/// the params kept at open, its redo the draft. `was` is applied first, so the
/// registry refuses one it would not take; `was` on anything but an
/// `UpdateIndicator` is ignored.
///
/// # Errors
/// As [`record_and_apply`]: nothing recorded, and the binding's params as
/// they were, on a refused `was` or an apply error.
pub fn record_and_apply_from(
    state: &mut ChartObjectState,
    cmd: &ChartCommand,
    source: ChartObjectSource,
    registry: Option<&dyn IndicatorRegistry>,
    was: serde_json::Value,
) -> Result<(), ChartCommandError> {
    let mut snapshot = needs_snapshot(cmd)
        .and_then(|id| state.objects.get(&id))
        .map(|obj| obj.snapshot());
    if let ChartCommand::UpdateIndicator { id, .. } = cmd
        && let Some(ChartObjectSnapshotPayload::Indicator(binding)) =
            snapshot.as_mut().map(|pre| &mut pre.kind_payload)
    {
        let shown = std::mem::replace(&mut binding.params, was.clone());
        ChartCommand::UpdateIndicator {
            id: *id,
            new_params: Some(was),
        }
        .apply(state, registry)?;
        if let Err(error) = cmd.apply(state, registry) {
            // The params shown before `was` went on: valid, so this lands.
            let _ = ChartCommand::UpdateIndicator {
                id: *id,
                new_params: Some(shown),
            }
            .apply(state, registry);
            return Err(error);
        }
    } else {
        cmd.apply(state, registry)?;
    }
    state
        .undo_stack
        .record_with_snapshot(cmd.clone(), source, snapshot);
    Ok(())
}

/// Apply with NO undo step: the settings dialog's preview of an edit, and its
/// Cancel putting the kept params back. The edit lands in the log once, on Ok,
/// through [`record_and_apply_from`].
///
/// # Errors
/// Propagates the apply error verbatim.
pub fn apply_unrecorded(
    state: &mut ChartObjectState,
    cmd: &ChartCommand,
    registry: Option<&dyn IndicatorRegistry>,
) -> Result<(), ChartCommandError> {
    cmd.apply(state, registry)
}
