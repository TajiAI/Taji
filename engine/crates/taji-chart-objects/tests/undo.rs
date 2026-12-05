//! UndoStack record / undo / redo + bounded ring + HLC.
//! `record_with_snapshot` + SetZOrder/Delete snapshot paths.

use taji_chart_objects::{
    Anchor, Annotation, AnnotationAnchors, AnnotationPatch, AnnotationPrimitive, AnnotationScope,
    AnnotationStyle, ChartAabb, ChartCommand, ChartObjectSnapshot, ChartObjectSnapshotPayload,
    ChartObjectSource, ChartObjectState, ClearableLabel, DeskId, FibRetracementV1,
    IndicatorBindingSnapshot, LineStyle, ObjectId, ObjectOwner, PositionSide, PositionV1, TextV1,
    UndoAct, UndoStack, VerticalV1,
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
fn undo_stack_empty_initial_state() {
    let stack = UndoStack::new();
    assert_eq!(stack.len(), 0);
    assert!(stack.is_empty());
    assert_eq!(stack.cursor(), 0);
}

#[test]
fn undo_record_advances_cursor() {
    let mut stack = UndoStack::new();
    let cmd = ChartCommand::SetVisible {
        id: ObjectId::new(),
        visible: true,
    };
    stack.record(cmd, mk_source());
    assert_eq!(stack.len(), 1);
    assert_eq!(stack.cursor(), 1);
}

#[test]
fn undo_record_then_undo_decrements_cursor() {
    let mut stack = UndoStack::new();
    let mut state = ChartObjectState::new();
    let cmd = ChartCommand::SetLocked {
        id: ObjectId::new(),
        locked: true,
    };
    stack.record(cmd, mk_source());
    assert_eq!(stack.cursor(), 1);
    // apply may error on missing id — the stub branch returns UnknownObject;
    // the cursor must still decrement to keep redo accounting consistent.
    let _ = stack.undo(&mut state, None);
    assert_eq!(stack.cursor(), 0);
    assert_eq!(stack.len(), 1, "undo decrements cursor but does NOT pop");
}

#[test]
fn undo_then_redo_returns_cursor_to_post_state() {
    let mut stack = UndoStack::new();
    let mut state = ChartObjectState::new();
    let cmd = ChartCommand::SetVisible {
        id: ObjectId::new(),
        visible: false,
    };
    stack.record(cmd, mk_source());
    let _ = stack.undo(&mut state, None);
    assert_eq!(stack.cursor(), 0);
    let _ = stack.redo(&mut state, None);
    assert_eq!(stack.cursor(), 1);
}

#[test]
fn undo_bounded_at_capacity() {
    let mut stack = UndoStack::new();
    for i in 0..(taji_chart_objects::UNDO_STACK_CAPACITY + 50) {
        let cmd = ChartCommand::SetVisible {
            id: ObjectId::new(),
            visible: i % 2 == 0,
        };
        stack.record(cmd, mk_source());
    }
    assert_eq!(
        stack.len(),
        taji_chart_objects::UNDO_STACK_CAPACITY,
        "ring should evict oldest past capacity"
    );
}

#[test]
fn undo_hlc_strictly_increases() {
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
}

#[test]
fn edit_seq_strictly_increases_within_a_stack() {
    // Every recorded entry carries a process-global
    // EditSeq; within one stack the stamps are strictly increasing in record
    // order (values need not be contiguous: other stacks/tests share the
    // global counter).
    let mut stack = UndoStack::new();
    for _ in 0..10 {
        let cmd = ChartCommand::SetVisible {
            id: ObjectId::new(),
            visible: true,
        };
        stack.record(cmd, mk_source());
    }
    let seqs: Vec<_> = stack.entries().map(|e| e.seq).collect();
    assert_eq!(seqs.len(), 10);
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
fn undo_set_zorder_with_snapshot_carries_pre_state() {
    // `record_with_snapshot` stores the snapshot on the
    // entry so the future undo() can synthesize SetZOrder{ id, z_index: pre.z_index }.
    let mut stack = UndoStack::new();
    let mut state = ChartObjectState::new();
    let id = ObjectId::new();
    let snapshot = mk_snapshot(id, 2); // pre-state z_index = 2
    let _hlc = stack.record_with_snapshot(
        ChartCommand::SetZOrder { id, z_index: 5 },
        mk_source(),
        Some(snapshot.clone()),
    );
    assert_eq!(stack.cursor(), 1);
    // Snapshot survives on the entry intact (asserted directly rather than
    // assuming the implementation preserves it).
    let stored = stack
        .entries()
        .next()
        .and_then(|e| e.pre_state.as_ref())
        .expect("recorded entry must carry pre_state");
    assert_eq!(stored.id, snapshot.id);
    assert_eq!(stored.z_index, 2);
    // undo() on SetZOrder synthesizes SetZOrder{ id, z_index: 2 } and applies
    // it. The apply path errors with UnknownObject (since `id` is not in
    // state.objects).
    let result = stack.undo(&mut state, None);
    assert!(result.is_err(), "apply against empty state must error");
    assert_eq!(
        stack.cursor(),
        0,
        "undo decrements cursor even when apply errors on missing object"
    );
}

#[test]
fn undo_delete_with_indicator_snapshot_requires_registry() {
    // Delete on an indicator-payload snapshot synthesizes
    // `AddIndicator { ... }` (per the truth table in undo.rs's module doc).
    // The inverse's apply() needs an `IndicatorRegistry` — when undo() is
    // called with `None`, the apply path short-circuits to
    // `RegistryRequired`. Cursor still decrements.
    let mut stack = UndoStack::new();
    let mut state = ChartObjectState::new();
    let id = ObjectId::new();
    let snapshot = mk_snapshot(id, 0);
    stack.record_with_snapshot(ChartCommand::Delete { id }, mk_source(), Some(snapshot));
    assert_eq!(stack.cursor(), 1);
    let result = stack.undo(&mut state, None);
    assert!(
        matches!(
            result,
            Err(taji_chart_objects::ChartCommandError::RegistryRequired)
        ),
        "indicator-payload Delete undo without a registry must surface RegistryRequired"
    );
    assert_eq!(
        stack.cursor(),
        0,
        "cursor decrements even when apply errors"
    );
}

#[test]
fn undo_set_zorder_without_snapshot_is_graceful_noop() {
    // Backward-compat shim: record() (no snapshot) on SetZOrder must NOT
    // panic at undo time — the inverse synthesizes to None and the cursor
    // still decrements.
    let mut stack = UndoStack::new();
    let mut state = ChartObjectState::new();
    let id = ObjectId::new();
    stack.record(ChartCommand::SetZOrder { id, z_index: 9 }, mk_source());
    assert_eq!(stack.cursor(), 1);
    let result = stack.undo(&mut state, None);
    assert!(result.is_ok());
    assert_eq!(stack.cursor(), 0);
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
fn undo_add_annotation_synthesizes_delete() {
    // AddAnnotation undo → Delete{id}; no snapshot required. Apply AddAnnotation
    // then undo: the object is removed from state.
    let mut stack = UndoStack::new();
    let mut state = ChartObjectState::new();
    let ann = mk_annotation(50.0);
    let id = ann.id;
    ChartCommand::AddAnnotation {
        annotation: ann.clone(),
    }
    .apply(&mut state, None)
    .expect("add applied");
    stack.record(ChartCommand::AddAnnotation { annotation: ann }, mk_source());
    assert!(state.objects.contains_key(&id), "present after add");

    stack.undo(&mut state, None).expect("undo add → delete");
    assert!(
        !state.objects.contains_key(&id),
        "AddAnnotation undo removes the object"
    );
    assert_eq!(stack.cursor(), 0);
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
fn undo_add_position_removes_it_and_redo_restores_it_byte_identically() {
    let mut stack = UndoStack::new();
    let mut state = ChartObjectState::new();
    let ann = mk_position();
    let id = ann.id;
    ChartCommand::AddAnnotation {
        annotation: ann.clone(),
    }
    .apply(&mut state, None)
    .expect("add position");
    stack.record(
        ChartCommand::AddAnnotation {
            annotation: ann.clone(),
        },
        mk_source(),
    );
    let added = obj_json(&state, id);
    assert_eq!(added, serde_json::to_value(&ann).unwrap());

    stack.undo(&mut state, None).expect("undo add position");
    assert!(
        !state.objects.contains_key(&id),
        "undo removes the position"
    );
    stack.redo(&mut state, None).expect("redo add position");
    assert_eq!(
        obj_json(&state, id),
        added,
        "redo restores it byte-identically"
    );
}

#[test]
fn undo_add_fib_removes_it_and_redo_restores_it_byte_identically() {
    let mut stack = UndoStack::new();
    let mut state = ChartObjectState::new();
    let ann = mk_fib();
    let id = ann.id;
    ChartCommand::AddAnnotation {
        annotation: ann.clone(),
    }
    .apply(&mut state, None)
    .expect("add fib");
    stack.record(
        ChartCommand::AddAnnotation {
            annotation: ann.clone(),
        },
        mk_source(),
    );
    let added = obj_json(&state, id);
    assert_eq!(added, serde_json::to_value(&ann).unwrap());

    stack.undo(&mut state, None).expect("undo add fib");
    assert!(!state.objects.contains_key(&id), "undo removes the fib");
    stack.redo(&mut state, None).expect("redo add fib");
    assert_eq!(
        obj_json(&state, id),
        added,
        "redo restores it byte-identically"
    );
}

#[test]
fn undo_delete_annotation_revives_full_annotation() {
    // Delete on an annotation-payload snapshot synthesizes AddAnnotation
    // reconstructing the FULL prior annotation (no registry needed — contrast
    // with the indicator-payload Delete, which needs a registry).
    let mut stack = UndoStack::new();
    let mut state = ChartObjectState::new();
    let mut ann = mk_annotation(50.0);
    ann.label = Some("revive-me".to_string());
    ann.z_index = 6;
    let id = ann.id;
    state.add(Box::new(ann.clone())).expect("seed");

    // Capture snapshot BEFORE delete (the caller contract), apply, record.
    let snapshot = state.objects[&id].snapshot();
    ChartCommand::Delete { id }
        .apply(&mut state, None)
        .expect("delete applied");
    stack.record_with_snapshot(ChartCommand::Delete { id }, mk_source(), Some(snapshot));
    assert!(!state.objects.contains_key(&id), "deleted");

    // Undo (no registry) revives the annotation byte-for-byte.
    stack
        .undo(&mut state, None)
        .expect("annotation Delete undo needs no registry");
    assert!(state.objects.contains_key(&id), "revived");
    assert_eq!(
        obj_json(&state, id),
        serde_json::to_value(&ann).unwrap(),
        "revived annotation is byte-identical to the original"
    );
}

#[test]
fn undo_redo_update_annotation_is_byte_identical() {
    // Record an UpdateAnnotation with a snapshot, apply it, undo (restores
    // prior), redo (re-applies). Assert byte-identical state before/after via
    // serde_json::to_value.
    let mut stack = UndoStack::new();
    let mut state = ChartObjectState::new();
    let mut ann = mk_annotation(50.0);
    ann.label = Some("before".to_string());
    ann.z_index = 1;
    let id = ann.id;
    state.add(Box::new(ann.clone())).expect("seed");

    let before = obj_json(&state, id);

    let patch = AnnotationPatch {
        label: Some(ClearableLabel::Set("after".to_string())),
        z_index: Some(99),
        visible: Some(false),
        ..Default::default()
    };
    // Snapshot BEFORE apply (caller contract).
    let snapshot = state.objects[&id].snapshot();
    ChartCommand::UpdateAnnotation {
        id,
        patch: patch.clone(),
    }
    .apply(&mut state, None)
    .expect("update applied");
    stack.record_with_snapshot(
        ChartCommand::UpdateAnnotation { id, patch },
        mk_source(),
        Some(snapshot),
    );
    let after_update = obj_json(&state, id);
    assert_ne!(before, after_update, "update changed the state");

    // Undo restores the prior state byte-for-byte.
    stack.undo(&mut state, None).expect("undo update");
    assert_eq!(
        obj_json(&state, id),
        before,
        "UpdateAnnotation undo restores the prior state byte-identically"
    );

    // Redo re-applies the forward patch byte-for-byte.
    stack.redo(&mut state, None).expect("redo update");
    assert_eq!(
        obj_json(&state, id),
        after_update,
        "UpdateAnnotation redo re-applies byte-identically"
    );
}

// ── SetAnchors snapshot-based undo ───────────────────────────────────────

/// Seed `ann`, apply `SetAnchors(new_anchors)` with a pre-state snapshot, then
/// assert undo restores the prior geometry byte-identically and redo re-applies
/// the new geometry byte-identically.
fn assert_set_anchors_round_trips(ann: Annotation, new_anchors: AnnotationAnchors) {
    let mut stack = UndoStack::new();
    let mut state = ChartObjectState::new();
    let id = ann.id;
    state.add(Box::new(ann)).expect("seed");
    let before = obj_json(&state, id);

    // Snapshot BEFORE apply (caller contract — needs_snapshot is true).
    let snapshot = state.objects[&id].snapshot();
    ChartCommand::SetAnchors {
        id,
        anchors: new_anchors.clone(),
    }
    .apply(&mut state, None)
    .expect("set_anchors applied");
    stack.record_with_snapshot(
        ChartCommand::SetAnchors {
            id,
            anchors: new_anchors,
        },
        mk_source(),
        Some(snapshot),
    );
    let after = obj_json(&state, id);
    assert_ne!(before, after, "SetAnchors changed the geometry");

    stack.undo(&mut state, None).expect("undo set_anchors");
    assert_eq!(
        obj_json(&state, id),
        before,
        "SetAnchors undo restores the prior anchors byte-identically"
    );

    stack.redo(&mut state, None).expect("redo set_anchors");
    assert_eq!(
        obj_json(&state, id),
        after,
        "SetAnchors redo re-applies byte-identically"
    );
}

#[test]
fn undo_redo_set_anchors_is_byte_identical_all_primitives() {
    assert_set_anchors_round_trips(
        mk_annotation(50.0),
        AnnotationAnchors::Horizontal {
            anchor: Anchor::PriceOnly { price: 123.0 },
        },
    );
    assert_set_anchors_round_trips(
        mk_trendline(),
        AnnotationAnchors::Trendline {
            a: tp(5.0, 50.0),
            b: tp(99.0, 88.0),
        },
    );
    assert_set_anchors_round_trips(
        mk_rectangle(),
        AnnotationAnchors::Rectangle {
            a: tp(1.0, 2.0),
            b: tp(3.0, 4.0),
        },
    );
    assert_set_anchors_round_trips(
        Annotation::from_primitive(
            AnnotationPrimitive::Vertical(VerticalV1 {
                anchor: Anchor::TimeOnly { time: 60.0 },
            }),
            None,
            mk_style(),
            AnnotationScope::Desk,
            mk_source(),
        ),
        AnnotationAnchors::Vertical {
            anchor: Anchor::TimeOnly { time: 120.0 },
        },
    );
    assert_set_anchors_round_trips(
        mk_fib(),
        AnnotationAnchors::FibRetracement {
            a: tp(5.0, 50.0),
            b: tp(99.0, 88.0),
        },
    );
    assert_set_anchors_round_trips(
        Annotation::from_primitive(
            AnnotationPrimitive::Text(TextV1 {
                anchor: tp(30.0, 15.0),
            }),
            Some("Breakout?".to_string()),
            mk_style(),
            AnnotationScope::Desk,
            mk_source(),
        ),
        AnnotationAnchors::Text {
            anchor: tp(90.0, 16.0),
        },
    );
    assert_set_anchors_round_trips(
        mk_position(),
        AnnotationAnchors::Position {
            entry: tp(30.0, 101.0),
            end: Anchor::TimeOnly { time: 120.0 },
            stop: 100.5,
            target: 104.0,
        },
    );
}

#[test]
fn undo_set_anchors_rectangle_edge_crossing_restores_exactly() {
    // The original rect has a.time < b.time AND
    // a.price < b.price. This SetAnchors flips BOTH orderings (a.time > b.time,
    // a.price > b.price) — a configuration a human Resize reaches only by
    // dragging a corner PAST the opposite edge (an "edge crossing"). A
    // negated-delta `Resize` inverse does NOT restore the original across such a
    // crossing — it moves the now-other anchor (see the EDGE-CROSSING note +
    // `rectangle_manipulate_edge_crossing_*` in annotation/chart_object.rs). The
    // snapshot-based `SetAnchors` inverse restores the EXACT prior anchors.
    let mut stack = UndoStack::new();
    let mut state = ChartObjectState::new();
    let ann = mk_rectangle(); // a = tp(0, 10), b = tp(60, 20)
    let id = ann.id;
    state.add(Box::new(ann)).expect("seed rectangle");
    let before = obj_json(&state, id);

    // Flip BOTH axes vs the original (a.time 0<60 → 100>40; a.price 10<20 → 25>5)
    // so the crossing the comment describes is actually exercised on each axis.
    let crossed = AnnotationAnchors::Rectangle {
        a: tp(100.0, 25.0),
        b: tp(40.0, 5.0),
    };
    let snapshot = state.objects[&id].snapshot();
    ChartCommand::SetAnchors {
        id,
        anchors: crossed.clone(),
    }
    .apply(&mut state, None)
    .expect("crossing set_anchors applied");
    stack.record_with_snapshot(
        ChartCommand::SetAnchors {
            id,
            anchors: crossed,
        },
        mk_source(),
        Some(snapshot),
    );
    assert_ne!(before, obj_json(&state, id), "geometry changed (crossed)");

    stack
        .undo(&mut state, None)
        .expect("undo crossed set_anchors");
    assert_eq!(
        obj_json(&state, id),
        before,
        "snapshot-based inverse restores the exact prior rectangle across an \
         edge crossing — the gap a negated-delta Resize inverse leaves open"
    );
}

#[test]
fn undo_set_anchors_without_snapshot_is_graceful_noop() {
    // The SetAnchors inverse is snapshot-based. Recorded WITHOUT one (caller bug),
    // `synthesize_inverse` returns None → undo decrements the cursor and applies
    // nothing (state unchanged, no panic). Mirrors the other snapshot arms.
    let mut stack = UndoStack::new();
    let mut state = ChartObjectState::new();
    let ann = mk_rectangle();
    let id = ann.id;
    state.add(Box::new(ann)).expect("seed");

    let new = AnnotationAnchors::Rectangle {
        a: tp(1.0, 2.0),
        b: tp(3.0, 4.0),
    };
    ChartCommand::SetAnchors {
        id,
        anchors: new.clone(),
    }
    .apply(&mut state, None)
    .expect("apply");
    let after = obj_json(&state, id);
    stack.record_with_snapshot(
        ChartCommand::SetAnchors { id, anchors: new },
        mk_source(),
        None, // missing snapshot
    );

    stack
        .undo(&mut state, None)
        .expect("undo without snapshot is a graceful no-op");
    assert_eq!(
        obj_json(&state, id),
        after,
        "no synthesizable inverse → state unchanged"
    );
    assert_eq!(stack.cursor(), 0, "cursor still decremented");
}

#[test]
fn undo_redo_delete_annotation_revive_then_re_delete() {
    // Delete → undo (revives) → redo (re-deletes), all byte-identical at each
    // step.
    let mut stack = UndoStack::new();
    let mut state = ChartObjectState::new();
    let mut ann = mk_annotation(50.0);
    ann.label = Some("roundtrip".to_string());
    let id = ann.id;
    state.add(Box::new(ann.clone())).expect("seed");
    let before = obj_json(&state, id);

    let snapshot = state.objects[&id].snapshot();
    ChartCommand::Delete { id }
        .apply(&mut state, None)
        .expect("delete");
    stack.record_with_snapshot(ChartCommand::Delete { id }, mk_source(), Some(snapshot));
    assert!(!state.objects.contains_key(&id));

    // Undo revives byte-identically.
    stack.undo(&mut state, None).expect("undo delete revives");
    assert_eq!(obj_json(&state, id), before, "revive is byte-identical");

    // Redo re-deletes.
    stack.redo(&mut state, None).expect("redo re-deletes");
    assert!(
        !state.objects.contains_key(&id),
        "redo Delete removes again"
    );
}

#[test]
fn undo_update_annotation_payload_mismatch_against_indicator_snapshot_is_noop() {
    // UpdateAnnotation recorded against an INDICATOR snapshot (caller bug) →
    // synthesize_inverse returns None → undo is a graceful cursor-only no-op
    // (state untouched, no panic, no error).
    let mut stack = UndoStack::new();
    let mut state = ChartObjectState::new();
    let id = ObjectId::new();
    // Indicator-payload snapshot deliberately paired with an annotation command.
    let indicator_snapshot = mk_snapshot(id, 0);
    stack.record_with_snapshot(
        ChartCommand::UpdateAnnotation {
            id,
            patch: AnnotationPatch {
                visible: Some(false),
                ..Default::default()
            },
        },
        mk_source(),
        Some(indicator_snapshot),
    );
    let result = stack.undo(&mut state, None);
    assert!(result.is_ok(), "payload-mismatch undo is a graceful no-op");
    assert_eq!(stack.cursor(), 0, "cursor still decrements");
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
