//! `record_and_apply`: snapshot-capture → apply →
//! record only on Ok (the dud-entry class is eliminated substrate-wide).

use taji_chart_objects::{
    Annotation, AnnotationScope, AnnotationStyle, ChartCommand, ChartCommandError,
    ChartObjectSource, ChartObjectState, DeskId, LineStyle, ObjectId, ObjectOwner,
    record_and_apply,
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

fn mk_annotation(price: f64) -> Annotation {
    Annotation::horizontal(
        price,
        AnnotationStyle {
            color: 0xFF_FF_FF_FF,
            width: 2.0,
            line_style: LineStyle::Solid,
            opacity: 1.0,
            text: None,
        },
        AnnotationScope::Desk,
        mk_source(),
    )
}

#[test]
fn record_and_apply_applies_then_records_on_ok() {
    let mut state = ChartObjectState::new();
    let ann = mk_annotation(150.0);
    let id = ann.id;
    let cmd = ChartCommand::AddAnnotation { annotation: ann };

    record_and_apply(&mut state, &cmd, mk_source(), None).expect("add applies");

    assert!(state.objects.contains_key(&id), "apply happened");
    assert_eq!(state.undo_stack.len(), 1, "exactly one entry recorded");
    let entry = state.undo_stack.entries().next().expect("entry");
    assert!(entry.seq.0 > 0, "entry minted an EditSeq");
}

#[test]
fn record_and_apply_failure_records_nothing() {
    // THE dud-entry elimination: a failed apply must leave the
    // undo log untouched — the user's next Cmd+Z is never a no-op dud.
    let mut state = ChartObjectState::new();
    let ghost = ObjectId::new();

    let result = record_and_apply(
        &mut state,
        &ChartCommand::Delete { id: ghost },
        mk_source(),
        None,
    );

    assert!(matches!(
        result,
        Err(ChartCommandError::UnknownObject { .. })
    ));
    assert_eq!(
        state.undo_stack.len(),
        0,
        "a failed apply records NOTHING (record-on-Ok)"
    );
}

#[test]
fn record_and_apply_captures_snapshot_before_apply_so_undo_revives() {
    // Delete is snapshot-requiring: the pre-state must be captured BEFORE the
    // apply removes the object, or undo could never revive it.
    let mut state = ChartObjectState::new();
    let ann = mk_annotation(150.0);
    let id = ann.id;
    record_and_apply(
        &mut state,
        &ChartCommand::AddAnnotation { annotation: ann },
        mk_source(),
        None,
    )
    .expect("add");

    record_and_apply(&mut state, &ChartCommand::Delete { id }, mk_source(), None)
        .expect("delete applies");
    assert!(!state.objects.contains_key(&id), "deleted");

    let delete_entry = state.undo_stack.entries().last().expect("delete entry");
    assert!(
        delete_entry.pre_state.is_some(),
        "snapshot captured before apply"
    );

    // Undo the delete — the snapshot revives the annotation.
    state.undo(None).expect("undo revives");
    assert!(state.objects.contains_key(&id), "annotation revived");
}

#[test]
fn record_and_apply_indicator_command_without_registry_records_nothing() {
    // The annotation seam passes `registry: None`; an indicator-shaped
    // command through it must surface RegistryRequired AND record nothing —
    // record-on-Ok holds for this failure class too.
    let mut state = ChartObjectState::new();
    let id = ObjectId::new();
    let result = record_and_apply(
        &mut state,
        &ChartCommand::UpdateIndicator {
            id,
            new_params: Some(serde_json::json!({})),
        },
        mk_source(),
        None,
    );
    assert!(matches!(result, Err(ChartCommandError::RegistryRequired)));
    assert_eq!(
        state.undo_stack.len(),
        0,
        "failed indicator apply records NOTHING"
    );
}

#[test]
fn needs_snapshot_truth_table_covers_indicator_variants() {
    // The canonical needs_snapshot moved into taji-chart-objects and now
    // includes the indicator variants (UpdateIndicator / RemoveIndicator per
    // the undo.rs truth table) — the indicator-undo unification depends
    // on this.
    use taji_chart_objects::needs_snapshot;
    let id = ObjectId::new();
    assert_eq!(needs_snapshot(&ChartCommand::Delete { id }), Some(id));
    assert_eq!(
        needs_snapshot(&ChartCommand::UpdateIndicator {
            id,
            new_params: Some(serde_json::json!({})),
        }),
        Some(id)
    );
    assert_eq!(
        needs_snapshot(&ChartCommand::RemoveIndicator { id }),
        Some(id)
    );
    assert_eq!(
        needs_snapshot(&ChartCommand::SetVisible { id, visible: true }),
        None
    );
}
