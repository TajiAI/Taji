//! UndoStack record / undo / redo + bounded ring + HLC.
//! `record_with_snapshot` + SetZOrder/Delete snapshot paths.

use taji_chart_objects::{
    Anchor, Annotation, AnnotationAnchors, AnnotationPatch, AnnotationPrimitive, AnnotationScope,
    AnnotationStyle, ChartAabb, ChartCommand, ChartCommandError, ChartObjectSnapshot,
    ChartObjectSnapshotPayload, ChartObjectSource, ChartObjectState, ClearableLabel, DeskId,
    FibRetracementV1, IndicatorBindingSnapshot, LineStyle, ObjectId, ObjectOwner, PositionSide,
    PositionV1, TextV1, UndoAct, UndoStack, VerticalV1,
};

fn mk_source() -> ChartObjectSource {
    ChartObjectSource {
        owner: ObjectOwner::User,
        desk_id: DeskId(taji_types::ids::mint("desk")),
        model: None,
        turn_id: None,
    }
}

fn mk_snapshot(id: ObjectId, z_index: i16) -> ChartObjectSnapshot {
    ChartObjectSnapshot {
        id,
        source: mk_source(),
        z_index,
        visible: true,
        locked: false,
        aabb: ChartAabb {
            time_min: 0.0,
            time_max: 100.0,
            price_min: 10.0,
            price_max: 20.0,
        },
        kind_payload: ChartObjectSnapshotPayload::Indicator(IndicatorBindingSnapshot {
            definition: "macd@1".to_string(),
            params: serde_json::json!({}),
        }),
    }
}

#[test]
fn record_undo_and_redo_move_the_cursor_and_keep_the_entry() {
    for (case, cmd) in [
        (
            "show",
            ChartCommand::SetVisible {
                id: ObjectId::new(),
                visible: true,
            },
        ),
        (
            "lock",
            ChartCommand::SetLocked {
                id: ObjectId::new(),
                locked: true,
            },
        ),
        (
            "hide",
            ChartCommand::SetVisible {
                id: ObjectId::new(),
                visible: false,
            },
        ),
    ] {
        let mut stack = UndoStack::new();
        let mut state = ChartObjectState::new();
        assert_eq!(stack.len(), 0, "{case}");
        assert!(stack.is_empty(), "{case}");
        assert_eq!(stack.cursor(), 0, "{case}");

        stack.record(cmd, mk_source());
        assert_eq!(stack.len(), 1, "{case}");
        assert_eq!(stack.cursor(), 1, "{case}");

        // The object is not in `state`, so the apply errors; the cursor must
        // still move to keep redo accounting consistent.
        let _ = stack.undo(&mut state, None);
        assert_eq!(stack.cursor(), 0, "{case}");
        assert_eq!(
            stack.len(),
            1,
            "{case}: undo decrements cursor but does NOT pop"
        );
        let _ = stack.redo(&mut state, None);
        assert_eq!(stack.cursor(), 1, "{case}");
    }
}

#[test]
fn undo_bounded_at_capacity() {
    let mut stack = UndoStack::new();
    let mut recorded = Vec::new();
    for i in 0..(taji_chart_objects::UNDO_STACK_CAPACITY + 50) {
        let cmd = ChartCommand::SetVisible {
            id: ObjectId::new(),
            visible: i % 2 == 0,
        };
        recorded.push(stack.record(cmd, mk_source()));
    }
    let kept: Vec<_> = stack.entries().map(|e| e.hlc).collect();
    assert_eq!(
        kept.len(),
        taji_chart_objects::UNDO_STACK_CAPACITY,
        "ring should evict oldest past capacity"
    );
    assert_eq!(kept, recorded[50..], "the oldest 50 went");
}

#[test]
fn each_record_is_stamped_with_a_later_hlc_and_edit_seq_than_the_one_before() {
    let mut stack = UndoStack::new();
    let mut prev_hlc = None;
    for _ in 0..50 {
        let cmd = ChartCommand::SetVisible {
            id: ObjectId::new(),
            visible: true,
        };
        let hlc = stack.record(cmd, mk_source());
        if let Some(prev) = prev_hlc {
            assert!(hlc > prev, "HLC must be strictly monotonic across record()");
        }
        prev_hlc = Some(hlc);
    }
    // Increasing, not contiguous: every stack in the process mints from one
    // counter.
    let seqs: Vec<_> = stack.entries().map(|e| e.seq).collect();
    assert_eq!(seqs.len(), 50);
    for w in seqs.windows(2) {
        assert!(
            w[0] < w[1],
            "EditSeq must strictly increase in record order"
        );
    }
}

#[test]
fn edit_seq_total_order_across_stacks() {
    // Per-stack HLC clocks are uncoordinated, so the
    // EditSeq is THE cross-stack total order: interleaved records on two
    // independent stacks observe globally increasing stamps in record order.
    let mut a = UndoStack::new();
    let mut b = UndoStack::new();
    let cmd = || ChartCommand::SetVisible {
        id: ObjectId::new(),
        visible: true,
    };
    a.record(cmd(), mk_source());
    b.record(cmd(), mk_source());
    a.record(cmd(), mk_source());
    b.record(cmd(), mk_source());

    let a_seqs: Vec<_> = a.entries().map(|e| e.seq).collect();
    let b_seqs: Vec<_> = b.entries().map(|e| e.seq).collect();
    assert!(a_seqs[0] < b_seqs[0], "cross-stack order: a0 < b0");
    assert!(b_seqs[0] < a_seqs[1], "cross-stack order: b0 < a1");
    assert!(a_seqs[1] < b_seqs[1], "cross-stack order: a1 < b1");
}

#[test]
fn undo_reads_the_recorded_snapshot_and_steps_back_even_when_its_inverse_fails() {
    let id = ObjectId::new();
    for (case, op, z_index, refusal) in [
        (
            // Synthesizes SetZOrder{ id, z_index: 2 }; `id` is not in state.objects.
            "a reorder of an object that is gone",
            ChartCommand::SetZOrder { id, z_index: 5 },
            2,
            ChartCommandError::UnknownObject { id },
        ),
        (
            // Synthesizes AddIndicator, whose apply needs an `IndicatorRegistry`.
            "an indicator's delete, undone without a registry",
            ChartCommand::Delete { id },
            0,
            ChartCommandError::RegistryRequired,
        ),
    ] {
        let mut stack = UndoStack::new();
        let mut state = ChartObjectState::new();
        stack.record_with_snapshot(op, mk_source(), Some(mk_snapshot(id, z_index)));
        assert_eq!(stack.cursor(), 1, "{case}");
        let stored = stack
            .entries()
            .next()
            .and_then(|e| e.pre_state.as_ref())
            .expect("recorded entry must carry pre_state");
        assert_eq!(stored.id, id, "{case}");
        assert_eq!(stored.z_index, z_index, "{case}");

        let error = stack.undo(&mut state, None).expect_err(case);
        assert_eq!(format!("{error:?}"), format!("{refusal:?}"), "{case}");
        assert_eq!(
            stack.cursor(),
            0,
            "{case}: undo decrements cursor even when apply errors"
        );
    }
}

#[test]
fn undo_record_truncates_pending_redo() {
    // After undo(), recording a new op should truncate the redo tail.
    let mut stack = UndoStack::new();
    let mut state = ChartObjectState::new();
    let id_a = ObjectId::new();
    let id_b = ObjectId::new();

    stack.record(
        ChartCommand::SetVisible {
            id: id_a,
            visible: false,
        },
        mk_source(),
    );
    stack.record(
        ChartCommand::SetVisible {
            id: id_b,
            visible: false,
        },
        mk_source(),
    );
    let _ = stack.undo(&mut state, None); // cursor: 2 → 1; one redo pending
    stack.record(
        ChartCommand::SetVisible {
            id: ObjectId::new(),
            visible: false,
        },
        mk_source(),
    );
    assert_eq!(
        stack.len(),
        2,
        "new record after undo should truncate the redo tail"
    );
    assert_eq!(stack.cursor(), 2);
}

// ====================== annotation undo / redo ========================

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

fn mk_style() -> AnnotationStyle {
    AnnotationStyle {
        color: 0xFF_FF_FF_FF,
        width: 2.0,
        line_style: LineStyle::Solid,
        opacity: 1.0,
        text: None,
    }
}

/// A time/price anchor (UtcSeconds is an `f64` alias).
fn tp(time: f64, price: f64) -> Anchor {
    Anchor::TimePrice { time, price }
}

/// Trendline with distinct extend flags so a SetAnchors round-trip proves they
/// survive an anchor edit.
fn mk_trendline() -> Annotation {
    Annotation::trendline(
        tp(0.0, 10.0),
        tp(60.0, 20.0),
        true,
        false,
        mk_style(),
        AnnotationScope::Desk,
        mk_source(),
    )
}

fn mk_rectangle() -> Annotation {
    Annotation::rectangle(
        tp(0.0, 10.0),
        tp(60.0, 20.0),
        mk_style(),
        AnnotationScope::Desk,
        mk_source(),
    )
}

/// serde_json of the annotation at `id` in `state` — used for byte-identical
/// undo→redo comparisons. The trait object isn't `Serialize`, so we recover the
/// concrete `Annotation` from its snapshot payload (which carries the full
/// annotation verbatim).
fn obj_json(state: &ChartObjectState, id: ObjectId) -> serde_json::Value {
    let obj = state.objects.get(&id).expect("object present");
    match obj.snapshot().kind_payload {
        ChartObjectSnapshotPayload::Annotation(ann) => {
            serde_json::to_value(&ann.annotation).expect("serialize annotation")
        }
        // `ChartObjectSnapshotPayload` is `#[non_exhaustive]` from outside the
        // defining crate, so the match needs a wildcard. The object under test
        // is always an annotation; any other payload is a test-construction bug.
        other => panic!("expected annotation payload, got {other:?}"),
    }
}

#[test]
fn undo_of_an_added_drawing_removes_it_and_redo_restores_it_byte_identically() {
    for (case, ann) in [
        ("a price line", mk_annotation(50.0)),
        ("a position", mk_position()),
        ("a fib", mk_fib()),
    ] {
        let mut stack = UndoStack::new();
        let mut state = ChartObjectState::new();
        let id = ann.id;
        let add = ChartCommand::AddAnnotation {
            annotation: ann.clone(),
        };
        add.apply(&mut state, None).expect(case);
        stack.record(add, mk_source());
        assert!(state.objects.contains_key(&id), "{case}: present after add");
        let added = obj_json(&state, id);
        assert_eq!(added, serde_json::to_value(&ann).unwrap(), "{case}");

        stack.undo(&mut state, None).expect(case);
        assert!(
            !state.objects.contains_key(&id),
            "{case}: undo removes the drawing"
        );
        assert_eq!(stack.cursor(), 0, "{case}");

        stack.redo(&mut state, None).expect(case);
        assert_eq!(
            obj_json(&state, id),
            added,
            "{case}: redo restores it byte-identically"
        );
    }
}

fn mk_fib() -> Annotation {
    Annotation::from_primitive(
        AnnotationPrimitive::FibRetracement(FibRetracementV1 {
            a: tp(0.0, 10.0),
            b: tp(60.0, 20.0),
            levels: vec![0.0, 0.236, 0.382, 0.5, 0.618, 0.786, 1.0],
            extend_right: true,
        }),
        None,
        mk_style(),
        AnnotationScope::Desk,
        mk_source(),
    )
}

fn mk_position() -> Annotation {
    Annotation::from_primitive(
        AnnotationPrimitive::Position(PositionV1 {
            side: PositionSide::Long,
            entry: tp(0.0, 100.0),
            end: Anchor::TimeOnly { time: 60.0 },
            stop: 99.0,
            target: 102.0,
        }),
        None,
        mk_style(),
        AnnotationScope::Desk,
        mk_source(),
    )
}

#[test]
fn undo_of_a_deleted_drawing_revives_all_of_it_and_redo_deletes_it_again() {
    let mut stack = UndoStack::new();
    let mut state = ChartObjectState::new();
    let mut ann = mk_annotation(50.0);
    ann.label = Some("revive-me".to_string());
    ann.z_index = 6;
    let id = ann.id;
    state.add(Box::new(ann.clone())).expect("seed");
    let before = obj_json(&state, id);

    // Capture snapshot BEFORE delete (the caller contract), apply, record.
    let snapshot = state.objects[&id].snapshot();
    ChartCommand::Delete { id }
        .apply(&mut state, None)
        .expect("delete applied");
    stack.record_with_snapshot(ChartCommand::Delete { id }, mk_source(), Some(snapshot));
    assert!(!state.objects.contains_key(&id), "deleted");

    // No registry: contrast the indicator-payload Delete, which needs one.
    stack
        .undo(&mut state, None)
        .expect("annotation Delete undo needs no registry");
    assert!(state.objects.contains_key(&id), "revived");
    let revived = obj_json(&state, id);
    assert_eq!(
        revived,
        serde_json::to_value(&ann).unwrap(),
        "revived annotation is byte-identical to the original"
    );
    assert_eq!(revived, before, "revive is byte-identical");

    stack.redo(&mut state, None).expect("redo re-deletes");
    assert!(
        !state.objects.contains_key(&id),
        "redo Delete removes again"
    );
}

#[test]
fn undo_of_an_edited_drawing_restores_it_and_redo_reapplies_the_edit_byte_identically() {
    let mut labelled = mk_annotation(50.0);
    labelled.label = Some("before".to_string());
    labelled.z_index = 1;
    let update = ChartCommand::UpdateAnnotation {
        id: labelled.id,
        patch: AnnotationPatch {
            label: Some(ClearableLabel::Set("after".to_string())),
            z_index: Some(99),
            visible: Some(false),
            ..Default::default()
        },
    };
    let vertical = Annotation::from_primitive(
        AnnotationPrimitive::Vertical(VerticalV1 {
            anchor: Anchor::TimeOnly { time: 60.0 },
        }),
        None,
        mk_style(),
        AnnotationScope::Desk,
        mk_source(),
    );
    let text = Annotation::from_primitive(
        AnnotationPrimitive::Text(TextV1 {
            anchor: tp(30.0, 15.0),
        }),
        Some("Breakout?".to_string()),
        mk_style(),
        AnnotationScope::Desk,
        mk_source(),
    );
    let move_to = |ann: Annotation, anchors: AnnotationAnchors| {
        let op = ChartCommand::SetAnchors {
            id: ann.id,
            anchors,
        };
        (ann, op)
    };
    for (case, (ann, op)) in [
        ("an update", (labelled, update)),
        (
            "a price line moved",
            move_to(
                mk_annotation(50.0),
                AnnotationAnchors::Horizontal {
                    anchor: Anchor::PriceOnly { price: 123.0 },
                },
            ),
        ),
        (
            "a trendline moved",
            move_to(
                mk_trendline(),
                AnnotationAnchors::Trendline {
                    a: tp(5.0, 50.0),
                    b: tp(99.0, 88.0),
                },
            ),
        ),
        (
            "a rectangle moved",
            move_to(
                mk_rectangle(),
                AnnotationAnchors::Rectangle {
                    a: tp(1.0, 2.0),
                    b: tp(3.0, 4.0),
                },
            ),
        ),
        (
            // Both axes flip against the original (time 0 < 60 to 100 > 40, price
            // 10 < 20 to 25 > 5), which a negated-delta inverse would not restore.
            "a rectangle moved past its opposite edges",
            move_to(
                mk_rectangle(),
                AnnotationAnchors::Rectangle {
                    a: tp(100.0, 25.0),
                    b: tp(40.0, 5.0),
                },
            ),
        ),
        (
            "a vertical moved",
            move_to(
                vertical,
                AnnotationAnchors::Vertical {
                    anchor: Anchor::TimeOnly { time: 120.0 },
                },
            ),
        ),
        (
            "a fib moved",
            move_to(
                mk_fib(),
                AnnotationAnchors::FibRetracement {
                    a: tp(5.0, 50.0),
                    b: tp(99.0, 88.0),
                },
            ),
        ),
        (
            "a text moved",
            move_to(
                text,
                AnnotationAnchors::Text {
                    anchor: tp(90.0, 16.0),
                },
            ),
        ),
        {
            let ann = mk_rectangle();
            let op = ChartCommand::SetZOrder {
                id: ann.id,
                z_index: 7,
            };
            ("a rectangle reordered", (ann, op))
        },
        (
            "a position moved",
            move_to(
                mk_position(),
                AnnotationAnchors::Position {
                    entry: tp(30.0, 101.0),
                    end: Anchor::TimeOnly { time: 120.0 },
                    stop: 100.5,
                    target: 104.0,
                },
            ),
        ),
    ] {
        let mut stack = UndoStack::new();
        let mut state = ChartObjectState::new();
        let id = ann.id;
        state.add(Box::new(ann)).expect("seed");
        let before = obj_json(&state, id);

        // Snapshot BEFORE apply (caller contract).
        let snapshot = state.objects[&id].snapshot();
        op.apply(&mut state, None).expect(case);
        stack.record_with_snapshot(op, mk_source(), Some(snapshot));
        let after = obj_json(&state, id);
        assert_ne!(before, after, "{case}: the edit changed the drawing");

        stack.undo(&mut state, None).expect(case);
        assert_eq!(
            obj_json(&state, id),
            before,
            "{case}: undo restores the prior state byte-identically"
        );

        stack.redo(&mut state, None).expect(case);
        assert_eq!(
            obj_json(&state, id),
            after,
            "{case}: redo re-applies byte-identically"
        );
    }
}

#[test]
fn undo_without_a_fitting_snapshot_applies_nothing_and_still_steps_back() {
    let absent = ObjectId::new();
    let mut reorder = UndoStack::new();
    reorder.record(
        ChartCommand::SetZOrder {
            id: absent,
            z_index: 9,
        },
        mk_source(),
    );

    let mut update = UndoStack::new();
    update.record_with_snapshot(
        ChartCommand::UpdateAnnotation {
            id: absent,
            patch: AnnotationPatch {
                visible: Some(false),
                ..Default::default()
            },
        },
        mk_source(),
        Some(mk_snapshot(absent, 0)),
    );

    let mut moved = ChartObjectState::new();
    let ann = mk_rectangle();
    let held = ann.id;
    moved.add(Box::new(ann)).expect("seed");
    let new_anchors = ChartCommand::SetAnchors {
        id: held,
        anchors: AnnotationAnchors::Rectangle {
            a: tp(1.0, 2.0),
            b: tp(3.0, 4.0),
        },
    };
    new_anchors.apply(&mut moved, None).expect("apply");
    let mut anchors = UndoStack::new();
    anchors.record_with_snapshot(new_anchors, mk_source(), None);

    let drawings = |state: &ChartObjectState| -> Vec<serde_json::Value> {
        state
            .objects
            .keys()
            .map(|id| obj_json(state, *id))
            .collect()
    };
    for (case, id, mut state, mut stack) in [
        (
            "a reorder without one",
            absent,
            ChartObjectState::new(),
            reorder,
        ),
        (
            "a drawing's update with an indicator's",
            absent,
            ChartObjectState::new(),
            update,
        ),
        ("new anchors without one", held, moved, anchors),
    ] {
        let before = drawings(&state);
        assert_eq!(stack.cursor(), 1, "{case}");
        // On an object the state does not hold, any inverse applied would error.
        stack.undo(&mut state, None).expect(case);
        assert_eq!(drawings(&state), before, "{case}: state unchanged");
        assert_eq!(stack.cursor(), 0, "{case}: cursor still decremented");

        stack.record(ChartCommand::SetVisible { id, visible: true }, mk_source());
        let applied = stack.undo(&mut state, None);
        assert!(
            applied.is_err() || drawings(&state) != before,
            "{case}: an inverse that is applied shows"
        );
    }
}

#[test]
fn peek_seqs_track_cursor_through_undo_redo() {
    // The Cmd+Z arbitration inputs: peek_undo_seq = entry at
    // cursor−1, peek_redo_seq = entry at cursor.
    let mut stack = UndoStack::new();
    let mut state = ChartObjectState::new();
    assert_eq!(stack.peek_undo_seq(), None);
    assert_eq!(stack.peek_redo_seq(), None);

    let cmd = || ChartCommand::SetVisible {
        id: ObjectId::new(),
        visible: true,
    };
    stack.record(cmd(), mk_source());
    stack.record(cmd(), mk_source());
    let seqs: Vec<_> = stack.entries().map(|e| e.seq).collect();

    assert_eq!(stack.peek_undo_seq(), Some(seqs[1]));
    assert_eq!(stack.peek_redo_seq(), None);

    let _ = stack.undo(&mut state, None);
    assert_eq!(stack.peek_undo_seq(), Some(seqs[0]));
    assert_eq!(stack.peek_redo_seq(), Some(seqs[1]));

    let _ = stack.undo(&mut state, None);
    assert_eq!(stack.peek_undo_seq(), None);
    assert_eq!(stack.peek_redo_seq(), Some(seqs[0]));
}

/// Each entry kind names its change in the words the undo note shows, and
/// `peek` reads the entry undo (or redo) acts on next.
#[test]
fn each_entry_names_its_act() {
    let id = ObjectId::new();
    let ann = mk_annotation(100.0);
    let mut state = ChartObjectState::new();
    ChartCommand::AddAnnotation {
        annotation: ann.clone(),
    }
    .apply(&mut state, None)
    .expect("the drawing");
    let drawing = state.objects[&ann.id].snapshot();
    let anchors = AnnotationAnchors::of(&ann.primitive);
    let cases: Vec<(ChartCommand, Option<ChartObjectSnapshot>, UndoAct)> = vec![
        (
            ChartCommand::SetVisible { id, visible: true },
            None,
            UndoAct::Show,
        ),
        (
            ChartCommand::SetVisible { id, visible: false },
            None,
            UndoAct::Hide,
        ),
        (
            ChartCommand::SetLocked { id, locked: true },
            None,
            UndoAct::Lock,
        ),
        (
            ChartCommand::SetLocked { id, locked: false },
            None,
            UndoAct::Unlock,
        ),
        (
            ChartCommand::SetZOrder { id, z_index: 1 },
            None,
            UndoAct::Reorder,
        ),
        (
            ChartCommand::Delete { id: ann.id },
            Some(drawing.clone()),
            UndoAct::DeleteDrawing,
        ),
        (
            ChartCommand::Delete { id },
            Some(mk_snapshot(id, 0)),
            UndoAct::RemoveIndicator,
        ),
        (
            ChartCommand::Clone {
                id,
                offset: taji_chart_objects::AnchorDelta {
                    d_time_secs: 0.0,
                    d_price: 1.0,
                },
                new_id: ObjectId::new(),
            },
            None,
            UndoAct::CopyDrawing,
        ),
        (
            ChartCommand::AddIndicator {
                id,
                definition: "macd@1".to_string(),
                params: serde_json::json!({}),
                source: mk_source(),
            },
            None,
            UndoAct::AddIndicator,
        ),
        (
            ChartCommand::UpdateIndicator {
                id,
                new_params: None,
            },
            Some(mk_snapshot(id, 0)),
            UndoAct::EditIndicator,
        ),
        (
            ChartCommand::RemoveIndicator { id },
            Some(mk_snapshot(id, 0)),
            UndoAct::RemoveIndicator,
        ),
        (
            ChartCommand::AddAnnotation {
                annotation: ann.clone(),
            },
            None,
            UndoAct::AddDrawing,
        ),
        (
            ChartCommand::UpdateAnnotation {
                id: ann.id,
                patch: AnnotationPatch::default(),
            },
            Some(drawing.clone()),
            UndoAct::RestyleDrawing,
        ),
        (
            ChartCommand::SetAnchors {
                id: ann.id,
                anchors,
            },
            Some(drawing),
            UndoAct::MoveDrawing,
        ),
    ];
    for (op, pre, act) in cases {
        let mut stack = UndoStack::new();
        stack.record_with_snapshot(op.clone(), mk_source(), pre);
        assert_eq!(stack.peek(false).map(|e| e.act()), Some(act), "{op:?}");
        assert_eq!(stack.peek(true).map(|e| e.act()), None);
        let _ = stack.undo(&mut ChartObjectState::new(), None);
        assert_eq!(stack.peek(true).map(|e| e.act()), Some(act), "{op:?}");
    }
}
