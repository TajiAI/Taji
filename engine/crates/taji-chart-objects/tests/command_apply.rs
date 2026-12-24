//! ChartCommand apply path + serde wire shape.
//! Indicator-shape variants + RegistryRequired short-circuit.

use taji_chart_objects::{
    Anchor, AnchorDelta, Annotation, AnnotationAnchors, AnnotationPatch, AnnotationPrimitive,
    AnnotationScope, AnnotationStyle, ChartAabb, ChartCommand, ChartCommandError, ChartObject,
    ChartObjectSource, ChartObjectState, ChartPoint, ClearableLabel, DeskId, FibRetracementV1,
    HorizontalV1, LineStyle, ObjectId, ObjectOwner, PositionSide, PositionV1, RectangleV1,
    TrendlineV1,
};

fn mk_source() -> ChartObjectSource {
    ChartObjectSource {
        owner: ObjectOwner::User,
        desk_id: DeskId(taji_types::ids::mint("desk")),
        model: None,
        turn_id: None,
    }
}

/// A test horizontal annotation at `price`, opaque-white solid 2px.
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

/// A time/price anchor (UtcSeconds is an `f64` alias).
fn tp(time: f64, price: f64) -> Anchor {
    Anchor::TimePrice { time, price }
}

/// A test trendline annotation with `extend_left = true`, `extend_right = false`
/// so a `SetAnchors` test can prove the extend flags survive an anchor edit.
fn mk_trendline() -> Annotation {
    Annotation::trendline(
        tp(0.0, 10.0),
        tp(60.0, 20.0),
        true,
        false,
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

/// A test rectangle annotation spanning two opposite corners.
fn mk_rectangle() -> Annotation {
    Annotation::rectangle(
        tp(0.0, 10.0),
        tp(60.0, 20.0),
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

/// Minimal `ChartObject` whose AABB is ANCHOR-DERIVED so a `translate`
/// provably shifts the spatial-index footprint. The existing
/// `MutObj` / `MockObject` doubles carry a fixed AABB unrelated to any anchor,
/// so they can't prove "Clone's offset shifts the box" — this double exists for
/// the apply tests (point AABB = the single anchor).
#[derive(Debug)]
struct AnchorObj {
    id: ObjectId,
    anchor: ChartPoint,
    locked: bool,
    z_index: i16,
    visible: bool,
    source: ChartObjectSource,
}

impl AnchorObj {
    fn new(anchor: ChartPoint) -> Self {
        Self {
            id: ObjectId::new(),
            anchor,
            locked: false,
            z_index: 0,
            visible: true,
            source: mk_source(),
        }
    }
}

impl ChartObject for AnchorObj {
    fn id(&self) -> ObjectId {
        self.id
    }
    fn source(&self) -> &ChartObjectSource {
        &self.source
    }
    fn aabb(&self) -> ChartAabb {
        ChartAabb {
            time_min: self.anchor.time_secs,
            time_max: self.anchor.time_secs,
            price_min: self.anchor.price,
            price_max: self.anchor.price,
        }
    }
    fn locked(&self) -> bool {
        self.locked
    }
    fn set_locked(&mut self, l: bool) {
        self.locked = l;
    }
    fn z_index(&self) -> i16 {
        self.z_index
    }
    fn set_z_index(&mut self, z: i16) {
        self.z_index = z;
    }
    fn visible(&self) -> bool {
        self.visible
    }
    fn set_visible(&mut self, v: bool) {
        self.visible = v;
    }
    fn translate(&mut self, d: AnchorDelta) {
        self.anchor.time_secs += d.d_time_secs;
        self.anchor.price += d.d_price;
    }
    fn clone_with(&self, new_id: ObjectId) -> Box<dyn ChartObject> {
        // Exhaustive by hand — adding a field to AnchorObj requires adding it
        // here too (no compiler error otherwise).
        Box::new(AnchorObj {
            id: new_id,
            anchor: self.anchor,
            locked: self.locked,
            z_index: self.z_index,
            visible: self.visible,
            source: self.source.clone(),
        })
    }
    fn as_any_mut(&mut self) -> &mut dyn core::any::Any {
        self
    }
    fn as_any(&self) -> &dyn core::any::Any {
        self
    }
}

/// Helper: build a state with a single `AnchorObj` at `(t, p)`, returning the
/// state + its id.
fn state_with_anchor(t: f64, p: f64) -> (ChartObjectState, ObjectId) {
    let mut state = ChartObjectState::new();
    let id = state
        .add(Box::new(AnchorObj::new(ChartPoint {
            time_secs: t,
            price: p,
        })))
        .expect("add succeeds");
    (state, id)
}

#[test]
fn set_locked_and_set_z_order_write_their_field_and_a_locked_object_unlocks() {
    let (mut state, id) = state_with_anchor(100.0, 50.0);
    assert!(!state.objects[&id].locked(), "starts unlocked");
    ChartCommand::SetLocked { id, locked: true }
        .apply(&mut state, None)
        .expect("set_locked apply");
    assert!(state.objects[&id].locked(), "SetLocked flips locked()");
    ChartCommand::SetLocked { id, locked: false }
        .apply(&mut state, None)
        .expect("can always unlock");
    assert!(!state.objects[&id].locked(), "unlocked");

    assert_eq!(state.objects[&id].z_index(), 0, "starts at z=0");
    ChartCommand::SetZOrder { id, z_index: 7 }
        .apply(&mut state, None)
        .expect("set_z_order apply");
    assert_eq!(state.objects[&id].z_index(), 7, "SetZOrder sets z_index()");
}

/// The lock guards a drag or a reshape, never a delete.
#[test]
fn a_delete_empties_both_maps_locked_or_not() {
    for locked in [false, true] {
        let (mut state, id) = state_with_anchor(100.0, 50.0);
        state
            .mutate(id, |o| o.set_locked(locked))
            .expect("lock the object");
        assert!(state.objects.contains_key(&id));
        assert_eq!(
            state.spatial_index.objects_near([100.0, 50.0], 0.1),
            vec![id]
        );

        ChartCommand::Delete { id }
            .apply(&mut state, None)
            .expect("delete apply");

        assert!(
            !state.objects.contains_key(&id),
            "locked {locked}: removed from objects"
        );
        assert!(
            state
                .spatial_index
                .objects_near([100.0, 50.0], 0.1)
                .is_empty(),
            "locked {locked}: removed from spatial index"
        );
    }
}

#[test]
fn a_command_on_an_unknown_id_is_refused() {
    let phantom = ObjectId::new();
    for (case, cmd) in [
        (
            "set_visible",
            ChartCommand::SetVisible {
                id: phantom,
                visible: false,
            },
        ),
        ("delete", ChartCommand::Delete { id: phantom }),
        (
            "clone",
            ChartCommand::Clone {
                id: phantom,
                offset: AnchorDelta {
                    d_time_secs: 0.0,
                    d_price: 0.0,
                },
                new_id: ObjectId::new(),
            },
        ),
        (
            // The one indicator command that needs no registry.
            "remove_indicator",
            ChartCommand::RemoveIndicator { id: phantom },
        ),
        (
            "update_annotation",
            ChartCommand::UpdateAnnotation {
                id: phantom,
                patch: AnnotationPatch {
                    visible: Some(false),
                    ..Default::default()
                },
            },
        ),
        (
            "set_anchors",
            ChartCommand::SetAnchors {
                id: phantom,
                anchors: AnnotationAnchors::Horizontal {
                    anchor: Anchor::PriceOnly { price: 1.0 },
                },
            },
        ),
    ] {
        let result = cmd.apply(&mut ChartObjectState::new(), None);
        assert!(
            matches!(result, Err(ChartCommandError::UnknownObject { id }) if id == phantom),
            "{case}: {result:?}"
        );
    }
}

#[test]
fn apply_clone_inserts_second_object_at_anchor_plus_offset() {
    // Single-shot clone: a second apply with the same new_id is refused (DuplicateObject).
    let (mut state, id) = state_with_anchor(100.0, 50.0);
    let new_id = ObjectId::new();
    assert_ne!(id, new_id);

    ChartCommand::Clone {
        id,
        offset: AnchorDelta {
            d_time_secs: 30.0,
            d_price: -1.0,
        },
        new_id,
    }
    .apply(&mut state, None)
    .expect("clone apply");

    assert_eq!(state.objects.len(), 2, "clone added a second object");
    // Original unchanged.
    let orig = state.objects[&id].aabb();
    assert!((orig.time_min - 100.0).abs() < f64::EPSILON);
    assert!((orig.price_min - 50.0).abs() < f64::EPSILON);
    // Clone sits at anchor + offset, under new_id.
    let clone = state.objects[&new_id].aabb();
    assert!(
        (clone.time_min - 130.0).abs() < f64::EPSILON,
        "clone time = 100+30"
    );
    assert!(
        (clone.price_min - 49.0).abs() < f64::EPSILON,
        "clone price = 50-1"
    );
    assert_eq!(
        state.spatial_index.objects_near([130.0, 49.0], 0.1),
        vec![new_id]
    );
}

#[test]
fn a_command_that_builds_an_indicator_requires_the_registry() {
    for (case, cmd) in [
        (
            "add_indicator",
            ChartCommand::AddIndicator {
                id: ObjectId::new(),
                definition: "macd@1".to_string(),
                params: serde_json::json!({ "period": 14 }),
                source: mk_source(),
            },
        ),
        (
            "update_indicator",
            ChartCommand::UpdateIndicator {
                id: ObjectId::new(),
                new_params: Some(serde_json::json!({ "period": 21 })),
            },
        ),
    ] {
        let result = cmd.apply(&mut ChartObjectState::new(), None);
        assert!(
            matches!(result, Err(ChartCommandError::RegistryRequired)),
            "{case}: {result:?}"
        );
    }
}

/// The names appear in dump replay payloads.
#[test]
fn a_command_round_trips_under_its_snake_case_kind() {
    for (kind, cmd) in [
        (
            "set_visible",
            ChartCommand::SetVisible {
                id: ObjectId::new(),
                visible: false,
            },
        ),
        (
            "clone",
            ChartCommand::Clone {
                id: ObjectId::new(),
                offset: AnchorDelta {
                    d_time_secs: 60.0,
                    d_price: 1.5,
                },
                new_id: ObjectId::new(),
            },
        ),
        (
            "add_indicator",
            ChartCommand::AddIndicator {
                id: ObjectId::new(),
                definition: "macd@1".to_string(),
                params: serde_json::json!({}),
                source: mk_source(),
            },
        ),
        (
            "update_indicator",
            ChartCommand::UpdateIndicator {
                id: ObjectId::new(),
                new_params: Some(serde_json::json!({})),
            },
        ),
        (
            "remove_indicator",
            ChartCommand::RemoveIndicator {
                id: ObjectId::new(),
            },
        ),
        (
            "add_annotation",
            ChartCommand::AddAnnotation {
                annotation: mk_annotation(50.0),
            },
        ),
        (
            "update_annotation",
            ChartCommand::UpdateAnnotation {
                id: ObjectId::new(),
                patch: AnnotationPatch {
                    visible: Some(true),
                    ..Default::default()
                },
            },
        ),
        (
            "set_anchors",
            ChartCommand::SetAnchors {
                id: ObjectId::new(),
                anchors: AnnotationAnchors::Rectangle {
                    a: tp(0.0, 10.0),
                    b: tp(60.0, 20.0),
                },
            },
        ),
    ] {
        let json = serde_json::to_string(&cmd).expect("serialize");
        assert!(
            json.contains(&format!(r#""kind":"{kind}""#)),
            "{kind}: {json}"
        );
        let back: ChartCommand = serde_json::from_str(&json).expect(kind);
        let back_json = serde_json::to_string(&back).expect("re-serialize");
        assert_eq!(json, back_json, "{kind}: roundtrip stability");
    }
}

// ====================== annotation command apply =====================

/// The same command value throughout: a redo after an undo applies it again.
#[test]
fn an_annotation_is_added_once_and_again_after_its_delete() {
    let mut state = ChartObjectState::new();
    let ann = mk_annotation(50.0);
    let id = ann.id;
    let cmd = ChartCommand::AddAnnotation { annotation: ann };
    cmd.apply(&mut state, None).expect("first add succeeds");
    assert!(state.objects.contains_key(&id), "annotation in objects map");
    // A horizontal's aabb is infinite in time at price 50.
    assert_eq!(
        state.spatial_index.objects_near([0.0, 50.0], 0.1),
        vec![id],
        "annotation in spatial index"
    );

    let result = cmd.apply(&mut state, None);
    assert!(
        matches!(result, Err(ChartCommandError::DuplicateObject { id: e }) if e == id),
        "second blind apply must error DuplicateObject, got {result:?}"
    );

    ChartCommand::Delete { id }
        .apply(&mut state, None)
        .expect("delete frees the id");
    cmd.apply(&mut state, None)
        .expect("re-apply after delete succeeds (redo path)");
    assert!(state.objects.contains_key(&id), "added again");
}

fn annotation(state: &ChartObjectState, id: ObjectId) -> &Annotation {
    state.objects[&id]
        .as_any()
        .downcast_ref::<Annotation>()
        .expect("is annotation")
}

/// Never lock-gated: `locked: Some(false)` is how a locked one is unlocked.
#[test]
fn update_annotation_writes_what_its_patch_sets_and_nothing_else_locked_or_not() {
    type Edit = fn(&mut Annotation);
    fn new_style() -> AnnotationStyle {
        AnnotationStyle {
            color: 0xFF_00_FF_00,
            width: 7.0,
            line_style: LineStyle::Dashed,
            opacity: 0.4,
            text: None,
        }
    }
    let rows: [(&str, Edit, AnnotationPatch, Edit); 5] = [
        (
            "every field but the group",
            |_| {},
            AnnotationPatch {
                style: Some(new_style()),
                label: Some(ClearableLabel::Set("level".to_string())),
                visible: Some(false),
                locked: Some(true),
                z_index: Some(9),
                group: None,
            },
            |a| {
                a.style = new_style();
                a.label = Some("level".to_string());
                a.visible = false;
                a.locked = true;
                a.z_index = 9;
            },
        ),
        (
            "no label leaves the label",
            |a| a.label = Some("start".to_string()),
            AnnotationPatch {
                visible: Some(false),
                ..Default::default()
            },
            |a| a.visible = false,
        ),
        (
            "a cleared label",
            |a| a.label = Some("start".to_string()),
            AnnotationPatch {
                label: Some(ClearableLabel::Clear),
                ..Default::default()
            },
            |a| a.label = None,
        ),
        (
            "a locked one hidden",
            |a| a.locked = true,
            AnnotationPatch {
                visible: Some(false),
                ..Default::default()
            },
            |a| a.visible = false,
        ),
        (
            "a locked one unlocked",
            |a| a.locked = true,
            AnnotationPatch {
                locked: Some(false),
                ..Default::default()
            },
            |a| a.locked = false,
        ),
    ];
    for (case, before, patch, after) in rows {
        let mut state = ChartObjectState::new();
        let mut want = mk_annotation(50.0);
        before(&mut want);
        let id = want.id;
        state
            .add(Box::new(want.clone()))
            .expect("seed the annotation");
        after(&mut want);
        ChartCommand::UpdateAnnotation { id, patch }
            .apply(&mut state, None)
            .expect(case);
        assert_eq!(annotation(&state, id), &want, "{case}");
    }
}

// ── SetAnchors (absolute agent geometry) ─────────────────────────────────

fn mk_fib() -> Annotation {
    Annotation::from_primitive(
        AnnotationPrimitive::FibRetracement(FibRetracementV1 {
            a: tp(0.0, 10.0),
            b: tp(60.0, 20.0),
            levels: vec![0.0, 0.618, 1.0],
            extend_right: true,
        }),
        None,
        mk_trendline().style,
        AnnotationScope::Desk,
        mk_source(),
    )
}

/// A long: stop 99 < entry 100 < target 102, from t=0 to t=60.
fn mk_long() -> Annotation {
    Annotation::from_primitive(
        AnnotationPrimitive::Position(PositionV1 {
            side: PositionSide::Long,
            entry: tp(0.0, 100.0),
            end: Anchor::TimeOnly { time: 60.0 },
            stop: 99.0,
            target: 102.0,
        }),
        None,
        mk_trendline().style,
        AnnotationScope::Desk,
        mk_source(),
    )
}

#[test]
fn set_anchors_moves_each_shape_and_keeps_what_is_no_anchor() {
    for (ann, anchors, moved) in [
        (
            mk_annotation(50.0),
            AnnotationAnchors::Horizontal {
                anchor: Anchor::PriceOnly { price: 123.0 },
            },
            AnnotationPrimitive::Horizontal(HorizontalV1 {
                anchor: Anchor::PriceOnly { price: 123.0 },
            }),
        ),
        (
            mk_trendline(),
            AnnotationAnchors::Trendline {
                a: tp(5.0, 50.0),
                b: tp(99.0, 88.0),
            },
            AnnotationPrimitive::Trendline(TrendlineV1 {
                a: tp(5.0, 50.0),
                b: tp(99.0, 88.0),
                extend_left: true,
                extend_right: false,
            }),
        ),
        (
            mk_rectangle(),
            AnnotationAnchors::Rectangle {
                a: tp(1.0, 2.0),
                b: tp(3.0, 4.0),
            },
            AnnotationPrimitive::Rectangle(RectangleV1 {
                a: tp(1.0, 2.0),
                b: tp(3.0, 4.0),
            }),
        ),
        (
            mk_fib(),
            AnnotationAnchors::FibRetracement {
                a: tp(5.0, 50.0),
                b: tp(99.0, 88.0),
            },
            AnnotationPrimitive::FibRetracement(FibRetracementV1 {
                a: tp(5.0, 50.0),
                b: tp(99.0, 88.0),
                levels: vec![0.0, 0.618, 1.0],
                extend_right: true,
            }),
        ),
        (
            mk_long(),
            AnnotationAnchors::Position {
                entry: tp(30.0, 101.0),
                end: Anchor::TimeOnly { time: 120.0 },
                stop: 100.5,
                target: 104.0,
            },
            AnnotationPrimitive::Position(PositionV1 {
                side: PositionSide::Long,
                entry: tp(30.0, 101.0),
                end: Anchor::TimeOnly { time: 120.0 },
                stop: 100.5,
                target: 104.0,
            }),
        ),
    ] {
        let (case, id) = (ann.kind(), ann.id);
        let mut state = ChartObjectState::new();
        state.add(Box::new(ann)).expect("seed the annotation");
        ChartCommand::SetAnchors { id, anchors }
            .apply(&mut state, None)
            .expect(case);
        assert_eq!(annotation(&state, id).primitive, moved, "{case}");
    }
}

#[test]
fn set_anchors_refuses_a_lock_a_wrong_shape_and_a_stop_past_the_entry_and_moves_nothing() {
    type Refused = fn(&ChartCommandError, ObjectId) -> bool;
    let mut locked = mk_trendline();
    locked.locked = true;
    let rows: [(&str, Annotation, AnnotationAnchors, Refused); 3] = [
        (
            "a locked trendline",
            locked,
            AnnotationAnchors::Trendline {
                a: tp(5.0, 50.0),
                b: tp(99.0, 88.0),
            },
            |e, ann| matches!(e, ChartCommandError::Locked { id } if *id == ann),
        ),
        (
            "a horizontal given a trendline's anchors",
            mk_annotation(50.0),
            AnnotationAnchors::Trendline {
                a: tp(0.0, 0.0),
                b: tp(1.0, 1.0),
            },
            |e, ann| matches!(e, ChartCommandError::AnchorShapeMismatch { id } if *id == ann),
        ),
        (
            "a long given a stop above its entry",
            mk_long(),
            AnnotationAnchors::Position {
                entry: tp(0.0, 100.0),
                end: Anchor::TimeOnly { time: 60.0 },
                stop: 101.0,
                target: 102.0,
            },
            |e, ann| matches!(e, ChartCommandError::PositionSideOrder { id } if *id == ann),
        ),
    ];
    for (case, ann, anchors, refused) in rows {
        let id = ann.id;
        let mut state = ChartObjectState::new();
        state
            .add(Box::new(ann.clone()))
            .expect("seed the annotation");
        let err = ChartCommand::SetAnchors { id, anchors }
            .apply(&mut state, None)
            .expect_err(case);
        assert!(refused(&err, id), "{case}: {err:?}");
        assert_eq!(annotation(&state, id), &ann, "{case}: nothing moved");
    }
}
