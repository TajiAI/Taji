//! `record_and_apply`: snapshot-capture → apply →
//! record only on Ok (the dud-entry class is eliminated substrate-wide).

use taji_chart_objects::{
    Annotation, AnnotationScope, AnnotationStyle, ChartCommand, ChartCommandError,
    ChartObjectSource, ChartObjectState, DeskId, LineStyle, ObjectId, ObjectOwner,
    record_and_apply,
};

fn mk_source() -> ChartObjectSource {
    ChartObjectSource {
        owner: ObjectOwner::User,
        desk_id: DeskId(taji_types::ids::mint("desk")),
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
fn a_command_that_fails_to_apply_records_nothing() {
    // Recording one would strand a dud entry: the user's next Cmd+Z a no-op.
    let ghost = ObjectId::new();
    for (case, cmd, refusal) in [
        (
            "a delete of an unknown object",
            ChartCommand::Delete { id: ghost },
            ChartCommandError::UnknownObject { id: ghost },
        ),
        (
            "an indicator edit without a registry",
            ChartCommand::UpdateIndicator {
                id: ObjectId::new(),
                new_params: Some(serde_json::json!({})),
            },
            ChartCommandError::RegistryRequired,
        ),
    ] {
        let mut state = ChartObjectState::new();
        let error = record_and_apply(&mut state, &cmd, mk_source(), None).expect_err(case);
        assert_eq!(format!("{error:?}"), format!("{refusal:?}"), "{case}");
        assert_eq!(state.undo_stack.len(), 0, "{case}: records NOTHING");

        let add = ChartCommand::AddAnnotation {
            annotation: mk_annotation(150.0),
        };
        record_and_apply(&mut state, &add, mk_source(), None).expect("add applies");
        assert_eq!(state.undo_stack.len(), 1, "{case}: one that applies does");
    }
}

#[test]
fn an_applied_command_is_recorded_with_the_snapshot_from_before_it_so_undo_revives() {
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
    .expect("add applies");
    assert!(state.objects.contains_key(&id), "apply happened");
    assert_eq!(state.undo_stack.len(), 1, "exactly one entry recorded");
    let entry = state.undo_stack.entries().next().expect("entry");
    assert!(entry.seq.0 > 0, "entry minted an EditSeq");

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
