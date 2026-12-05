//! ChartCommand apply path + serde wire shape.
//! Indicator-shape variants + RegistryRequired short-circuit.

use taji_chart_objects::{
    Anchor, AnchorDelta, Annotation, AnnotationAnchors, AnnotationPatch, AnnotationPrimitive,
    AnnotationScope, AnnotationStyle, ChartAabb, ChartCommand, ChartCommandError, ChartObject,
    ChartObjectSource, ChartObjectState, ChartPoint, ClearableLabel, DeskId, FibRetracementV1,
    LineStyle, ObjectId, ObjectOwner, PositionSide, PositionV1,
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
fn apply_set_locked_flips_lock_flag() {
    let (mut state, id) = state_with_anchor(100.0, 50.0);
    assert!(!state.objects[&id].locked(), "starts unlocked");
    ChartCommand::SetLocked { id, locked: true }
        .apply(&mut state, None)
        .expect("set_locked apply");
    assert!(state.objects[&id].locked(), "SetLocked flips locked()");
}

#[test]
fn apply_set_z_order_sets_z_index() {
    let (mut state, id) = state_with_anchor(100.0, 50.0);
    assert_eq!(state.objects[&id].z_index(), 0, "starts at z=0");
    ChartCommand::SetZOrder { id, z_index: 7 }
        .apply(&mut state, None)
        .expect("set_z_order apply");
    assert_eq!(state.objects[&id].z_index(), 7, "SetZOrder sets z_index()");
}

#[test]
fn apply_delete_removes_from_objects_and_spatial_index() {
    let (mut state, id) = state_with_anchor(100.0, 50.0);
    assert!(state.objects.contains_key(&id));
    assert_eq!(
        state.spatial_index.objects_near([100.0, 50.0], 0.1),
        vec![id]
    );

    ChartCommand::Delete { id }
        .apply(&mut state, None)
        .expect("delete apply");

    assert!(!state.objects.contains_key(&id), "removed from objects");
    assert!(
        state
            .spatial_index
            .objects_near([100.0, 50.0], 0.1)
            .is_empty(),
        "removed from spatial index"
    );
}

#[test]
fn apply_delete_unknown_id_errors() {
    let mut state = ChartObjectState::new();
    let phantom = ObjectId::new();
    assert!(matches!(
        ChartCommand::Delete { id: phantom }.apply(&mut state, None),
        Err(ChartCommandError::UnknownObject { id }) if id == phantom
    ));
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
fn apply_clone_unknown_source_id_errors() {
    let mut state = ChartObjectState::new();
    let phantom = ObjectId::new();
    assert!(matches!(
        ChartCommand::Clone {
            id: phantom,
            offset: AnchorDelta {
                d_time_secs: 0.0,
                d_price: 0.0,
            },
            new_id: ObjectId::new(),
        }
        .apply(&mut state, None),
        Err(ChartCommandError::UnknownObject { id }) if id == phantom
    ));
}

#[test]
fn apply_delete_on_locked_object_succeeds() {
    // Delete is NOT lock-gated — lock guards accidental drag/reshape, not
    // explicit destructive intent.
    let (mut state, id) = state_with_anchor(100.0, 50.0);
    state
        .mutate(id, |o| o.set_locked(true))
        .expect("lock the object");
    ChartCommand::Delete { id }
        .apply(&mut state, None)
        .expect("Delete on a locked object must succeed");
    assert!(!state.objects.contains_key(&id));
}

#[test]
fn apply_set_locked_false_on_locked_object_succeeds() {
    // SetLocked is non-geometric: you can always unlock.
    let (mut state, id) = state_with_anchor(100.0, 50.0);
    state
        .mutate(id, |o| o.set_locked(true))
        .expect("lock the object");
    ChartCommand::SetLocked { id, locked: false }
        .apply(&mut state, None)
        .expect("can always unlock");
    assert!(!state.objects[&id].locked());
}

#[test]
fn command_apply_unknown_id_errors() {
    let mut state = ChartObjectState::new();
    let id = ObjectId::new(); // not inserted into state.objects
    let cmd = ChartCommand::SetVisible { id, visible: false };
    let result = cmd.apply(&mut state, None);
    assert!(matches!(
        result,
        Err(ChartCommandError::UnknownObject { .. })
    ));
}

#[test]
fn command_apply_is_idempotent_borrow_not_consume() {
    // Borrow-not-consume — same command can be re-applied.
    let mut state = ChartObjectState::new();
    let id = ObjectId::new();
    let cmd = ChartCommand::SetVisible { id, visible: false };
    let _ = cmd.apply(&mut state, None); // first apply (errors on missing id, OK)
    let _ = cmd.apply(&mut state, None); // second apply (must NOT have consumed cmd)
    // Re-borrow cmd to prove ownership:
    let _ = cmd.apply(&mut state, None);
}

#[test]
fn command_serde_tag_kind_snake_case() {
    let id = ObjectId::new();
    let cmd = ChartCommand::SetVisible { id, visible: false };
    let json = serde_json::to_string(&cmd).expect("serialize");
    assert!(
        json.contains(r#""kind":"set_visible""#),
        "wire shape uses tag=kind + snake_case (got: {json})"
    );
    let back: ChartCommand = serde_json::from_str(&json).expect("deserialize");
    let back_json = serde_json::to_string(&back).expect("re-serialize");
    assert_eq!(json, back_json, "roundtrip stability");
}

#[test]
fn command_clone_carries_distinct_new_id() {
    // Clone variant has both source `id` and `new_id` fields — distinct semantics.
    let src_id = ObjectId::new();
    let new_id = ObjectId::new();
    assert_ne!(src_id, new_id);
    let cmd = ChartCommand::Clone {
        id: src_id,
        offset: AnchorDelta {
            d_time_secs: 60.0,
            d_price: 1.5,
        },
        new_id,
    };
    let json = serde_json::to_string(&cmd).expect("serialize");
    assert!(json.contains(r#""kind":"clone""#));
}

#[test]
fn command_add_indicator_requires_registry() {
    // Apply(AddIndicator) without a registry short-circuits to RegistryRequired
    let mut state = ChartObjectState::new();
    let cmd = ChartCommand::AddIndicator {
        id: ObjectId::new(),
        definition: "macd@1".to_string(),
        params: serde_json::json!({ "period": 14 }),
        source: mk_source(),
    };
    assert!(matches!(
        cmd.apply(&mut state, None),
        Err(ChartCommandError::RegistryRequired)
    ));
}

#[test]
fn command_update_indicator_requires_registry() {
    // Apply(UpdateIndicator) without a registry short-circuits to
    // RegistryRequired — symmetric with AddIndicator.
    let mut state = ChartObjectState::new();
    let cmd = ChartCommand::UpdateIndicator {
        id: ObjectId::new(),
        new_params: Some(serde_json::json!({ "period": 21 })),
    };
    assert!(matches!(
        cmd.apply(&mut state, None),
        Err(ChartCommandError::RegistryRequired)
    ));
}

#[test]
fn command_remove_indicator_unknown_id_errors() {
    // RemoveIndicator is the only indicator variant that doesn't touch the
    // registry on its forward path (the host is consulted only via the
    // inverse-synthesis Add* rehydration); unknown-id surfaces UnknownObject.
    let mut state = ChartObjectState::new();
    let cmd = ChartCommand::RemoveIndicator {
        id: ObjectId::new(),
    };
    assert!(matches!(
        cmd.apply(&mut state, None),
        Err(ChartCommandError::UnknownObject { .. })
    ));
}

#[test]
fn command_indicator_variants_serde_wire_shape() {
    // The wire shape uses snake_case kind tags. These
    // names appear in dump replay payloads so they're
    // contract-locked here.
    let add = ChartCommand::AddIndicator {
        id: ObjectId::new(),
        definition: "macd@1".to_string(),
        params: serde_json::json!({}),
        source: mk_source(),
    };
    let s = serde_json::to_string(&add).expect("serialize");
    assert!(s.contains(r#""kind":"add_indicator""#));

    let update = ChartCommand::UpdateIndicator {
        id: ObjectId::new(),
        new_params: Some(serde_json::json!({})),
    };
    let s = serde_json::to_string(&update).expect("serialize");
    assert!(s.contains(r#""kind":"update_indicator""#));

    let remove = ChartCommand::RemoveIndicator {
        id: ObjectId::new(),
    };
    let s = serde_json::to_string(&remove).expect("serialize");
    assert!(s.contains(r#""kind":"remove_indicator""#));
}

// ====================== annotation command apply =====================

#[test]
fn apply_add_annotation_inserts_into_state_and_spatial_index() {
    let mut state = ChartObjectState::new();
    let ann = mk_annotation(50.0);
    let id = ann.id;
    ChartCommand::AddAnnotation { annotation: ann }
        .apply(&mut state, None)
        .expect("add_annotation apply");
    assert!(state.objects.contains_key(&id), "annotation in objects map");
    // Horizontal annotation aabb is infinite-time at price 50 → query at the
    // price band finds it.
    assert_eq!(
        state.spatial_index.objects_near([0.0, 50.0], 0.1),
        vec![id],
        "annotation in spatial index"
    );
}

#[test]
fn apply_add_annotation_duplicate_id_errors() {
    // Blind double-apply of the SAME AddAnnotation (no intervening Delete) trips
    // the uniqueness guard → DuplicateObject.
    let mut state = ChartObjectState::new();
    let ann = mk_annotation(50.0);
    let id = ann.id;
    let cmd = ChartCommand::AddAnnotation { annotation: ann };
    cmd.apply(&mut state, None).expect("first add succeeds");
    let result = cmd.apply(&mut state, None);
    assert!(
        matches!(result, Err(ChartCommandError::DuplicateObject { id: e }) if e == id),
        "second blind apply must error DuplicateObject, got {result:?}"
    );
}

#[test]
fn apply_add_annotation_is_re_appliable_after_delete() {
    // Borrow-not-consume idempotency: re-applying the SAME command
    // value after a Delete frees the id and succeeds (the redo-after-undo path).
    let mut state = ChartObjectState::new();
    let ann = mk_annotation(50.0);
    let id = ann.id;
    let cmd = ChartCommand::AddAnnotation { annotation: ann };
    cmd.apply(&mut state, None).expect("first add");
    ChartCommand::Delete { id }
        .apply(&mut state, None)
        .expect("delete frees the id");
    cmd.apply(&mut state, None)
        .expect("re-apply after delete succeeds (redo path)");
    assert!(state.objects.contains_key(&id));
}

#[test]
fn apply_update_annotation_patches_all_fields() {
    let mut state = ChartObjectState::new();
    let ann = mk_annotation(50.0);
    let id = ann.id;
    state.add(Box::new(ann)).expect("seed annotation");

    let new_style = AnnotationStyle {
        color: 0xFF_00_FF_00,
        width: 7.0,
        line_style: LineStyle::Dashed,
        opacity: 0.4,
        text: None,
    };
    ChartCommand::UpdateAnnotation {
        id,
        patch: AnnotationPatch {
            style: Some(new_style.clone()),
            label: Some(ClearableLabel::Set("level".to_string())),
            visible: Some(false),
            locked: Some(true),
            z_index: Some(9),
            group: None,
        },
    }
    .apply(&mut state, None)
    .expect("update apply");

    let obj = state.objects.get_mut(&id).expect("present");
    let a = obj
        .as_any_mut()
        .downcast_mut::<Annotation>()
        .expect("is annotation");
    assert_eq!(a.style, new_style);
    assert_eq!(a.label, Some("level".to_string()));
    assert!(!a.visible);
    assert!(a.locked);
    assert_eq!(a.z_index, 9);
}

#[test]
fn apply_update_annotation_succeeds_on_locked_annotation() {
    // UpdateAnnotation is intentionally NOT lock-gated (unlike SetAnchors): a
    // locked annotation's non-geometric properties stay patchable, and a patch
    // carrying `locked: Some(false)` is the canonical unlock path. This pins the
    // contract (mirrors SetLocked/SetZOrder/SetVisible being un-gated). Lock only
    // guards geometry (SetAnchors), never property edits or deletion.
    let mut state = ChartObjectState::new();
    let mut ann = mk_annotation(50.0);
    ann.locked = true;
    let id = ann.id;
    state.add(Box::new(ann)).expect("seed locked annotation");

    // Patch a non-geometric field on a LOCKED annotation → succeeds (no Locked error).
    ChartCommand::UpdateAnnotation {
        id,
        patch: AnnotationPatch {
            visible: Some(false),
            ..Default::default()
        },
    }
    .apply(&mut state, None)
    .expect("UpdateAnnotation succeeds on a locked annotation (not lock-gated)");
    {
        let obj = state.objects.get_mut(&id).expect("present");
        let a = obj.as_any_mut().downcast_mut::<Annotation>().unwrap();
        assert!(!a.visible, "visibility patched despite lock");
        assert!(a.locked, "still locked");
    }

    // A patch carrying `locked: Some(false)` is the canonical unlock path.
    ChartCommand::UpdateAnnotation {
        id,
        patch: AnnotationPatch {
            locked: Some(false),
            ..Default::default()
        },
    }
    .apply(&mut state, None)
    .expect("unlock via patch");
    let obj = state.objects.get_mut(&id).expect("present");
    let a = obj.as_any_mut().downcast_mut::<Annotation>().unwrap();
    assert!(!a.locked, "unlocked via patch");
}

#[test]
fn apply_update_annotation_label_clear_and_none_semantics() {
    let mut state = ChartObjectState::new();
    let mut ann = mk_annotation(50.0);
    ann.label = Some("start".to_string());
    let id = ann.id;
    state.add(Box::new(ann)).expect("seed annotation");

    // patch label None → label untouched (stays "start"); only visible changes.
    ChartCommand::UpdateAnnotation {
        id,
        patch: AnnotationPatch {
            visible: Some(false),
            ..Default::default()
        },
    }
    .apply(&mut state, None)
    .expect("update apply");
    {
        let obj = state.objects.get_mut(&id).expect("present");
        let a = obj.as_any_mut().downcast_mut::<Annotation>().unwrap();
        assert_eq!(a.label, Some("start".to_string()), "None leaves label");
        assert!(!a.visible);
    }

    // patch label Clear → label becomes None.
    ChartCommand::UpdateAnnotation {
        id,
        patch: AnnotationPatch {
            label: Some(ClearableLabel::Clear),
            ..Default::default()
        },
    }
    .apply(&mut state, None)
    .expect("update apply");
    {
        let obj = state.objects.get_mut(&id).expect("present");
        let a = obj.as_any_mut().downcast_mut::<Annotation>().unwrap();
        assert_eq!(a.label, None, "Clear removes label");
    }
}

#[test]
fn apply_update_annotation_unknown_id_errors() {
    let mut state = ChartObjectState::new();
    let phantom = ObjectId::new();
    let result = ChartCommand::UpdateAnnotation {
        id: phantom,
        patch: AnnotationPatch {
            visible: Some(false),
            ..Default::default()
        },
    }
    .apply(&mut state, None);
    assert!(
        matches!(result, Err(ChartCommandError::UnknownObject { id }) if id == phantom),
        "UpdateAnnotation on a missing id surfaces UnknownObject, got {result:?}"
    );
}

// ── SetAnchors (absolute agent geometry) ─────────────────────────────────

#[test]
fn apply_set_anchors_replaces_trendline_endpoints_keeping_extend_flags() {
    let mut state = ChartObjectState::new();
    let ann = mk_trendline();
    let id = ann.id;
    state.add(Box::new(ann)).expect("seed trendline");

    ChartCommand::SetAnchors {
        id,
        anchors: AnnotationAnchors::Trendline {
            a: tp(5.0, 50.0),
            b: tp(99.0, 88.0),
        },
    }
    .apply(&mut state, None)
    .expect("set_anchors apply");

    let obj = state.objects.get_mut(&id).expect("present");
    let a = obj
        .as_any_mut()
        .downcast_mut::<Annotation>()
        .expect("is annotation");
    match &a.primitive {
        AnnotationPrimitive::Trendline(t) => {
            assert_eq!(t.a, tp(5.0, 50.0), "endpoint a replaced");
            assert_eq!(t.b, tp(99.0, 88.0), "endpoint b replaced");
            assert!(t.extend_left, "extend_left untouched by SetAnchors");
            assert!(!t.extend_right, "extend_right untouched by SetAnchors");
        }
        other => panic!("expected trendline, got {other:?}"),
    }
}

#[test]
fn apply_set_anchors_moves_a_fib_keeping_its_levels_and_extend() {
    let mut state = ChartObjectState::new();
    let ann = Annotation::from_primitive(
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
    );
    let id = ann.id;
    state.add(Box::new(ann)).expect("seed fib");
    ChartCommand::SetAnchors {
        id,
        anchors: AnnotationAnchors::FibRetracement {
            a: tp(5.0, 50.0),
            b: tp(99.0, 88.0),
        },
    }
    .apply(&mut state, None)
    .expect("set fib anchors");
    let obj = state.objects.get_mut(&id).unwrap();
    let a = obj.as_any_mut().downcast_mut::<Annotation>().unwrap();
    assert_eq!(
        a.primitive,
        AnnotationPrimitive::FibRetracement(FibRetracementV1 {
            a: tp(5.0, 50.0),
            b: tp(99.0, 88.0),
            levels: vec![0.0, 0.618, 1.0],
            extend_right: true,
        })
    );
}

/// A seeded long: stop 99 < entry 100 < target 102, from t=0 to t=60.
fn seed_long(state: &mut ChartObjectState) -> ObjectId {
    let ann = Annotation::from_primitive(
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
    );
    let id = ann.id;
    state.add(Box::new(ann)).expect("seed position");
    id
}

#[test]
fn apply_set_anchors_moves_all_four_of_a_position_keeping_its_side() {
    let mut state = ChartObjectState::new();
    let id = seed_long(&mut state);
    ChartCommand::SetAnchors {
        id,
        anchors: AnnotationAnchors::Position {
            entry: tp(30.0, 101.0),
            end: Anchor::TimeOnly { time: 120.0 },
            stop: 100.5,
            target: 104.0,
        },
    }
    .apply(&mut state, None)
    .expect("set position anchors");
    let obj = state.objects.get_mut(&id).unwrap();
    let a = obj.as_any_mut().downcast_mut::<Annotation>().unwrap();
    assert_eq!(
        a.primitive,
        AnnotationPrimitive::Position(PositionV1 {
            side: PositionSide::Long,
            entry: tp(30.0, 101.0),
            end: Anchor::TimeOnly { time: 120.0 },
            stop: 100.5,
            target: 104.0,
        })
    );
}

#[test]
fn apply_set_anchors_refuses_a_long_with_its_stop_above_the_entry() {
    let mut state = ChartObjectState::new();
    let id = seed_long(&mut state);
    let before = serde_json::to_value(
        state.objects[&id]
            .as_any()
            .downcast_ref::<Annotation>()
            .unwrap(),
    )
    .unwrap();
    let result = ChartCommand::SetAnchors {
        id,
        anchors: AnnotationAnchors::Position {
            entry: tp(0.0, 100.0),
            end: Anchor::TimeOnly { time: 60.0 },
            stop: 101.0,
            target: 102.0,
        },
    }
    .apply(&mut state, None);
    assert!(
        matches!(result, Err(ChartCommandError::PositionSideOrder { id: e }) if e == id),
        "{result:?}"
    );
    let after = serde_json::to_value(
        state.objects[&id]
            .as_any()
            .downcast_ref::<Annotation>()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(after, before, "refused before any mutation");
}

#[test]
fn apply_set_anchors_replaces_horizontal_and_rectangle() {
    let mut state = ChartObjectState::new();

    let horiz = mk_annotation(50.0);
    let h_id = horiz.id;
    state.add(Box::new(horiz)).expect("seed horizontal");
    ChartCommand::SetAnchors {
        id: h_id,
        anchors: AnnotationAnchors::Horizontal {
            anchor: Anchor::PriceOnly { price: 123.0 },
        },
    }
    .apply(&mut state, None)
    .expect("set horizontal anchor");
    {
        let obj = state.objects.get_mut(&h_id).unwrap();
        let a = obj.as_any_mut().downcast_mut::<Annotation>().unwrap();
        match &a.primitive {
            AnnotationPrimitive::Horizontal(h) => {
                assert_eq!(h.anchor, Anchor::PriceOnly { price: 123.0 });
            }
            other => panic!("expected horizontal, got {other:?}"),
        }
    }

    let rect = mk_rectangle();
    let r_id = rect.id;
    state.add(Box::new(rect)).expect("seed rectangle");
    ChartCommand::SetAnchors {
        id: r_id,
        anchors: AnnotationAnchors::Rectangle {
            a: tp(1.0, 2.0),
            b: tp(3.0, 4.0),
        },
    }
    .apply(&mut state, None)
    .expect("set rectangle corners");
    let obj = state.objects.get_mut(&r_id).unwrap();
    let a = obj.as_any_mut().downcast_mut::<Annotation>().unwrap();
    match &a.primitive {
        AnnotationPrimitive::Rectangle(r) => {
            assert_eq!(r.a, tp(1.0, 2.0));
            assert_eq!(r.b, tp(3.0, 4.0));
        }
        other => panic!("expected rectangle, got {other:?}"),
    }
}

#[test]
fn apply_set_anchors_shape_mismatch_errors_and_leaves_object_unchanged() {
    // A Trendline-shaped payload against a Horizontal annotation is a runtime
    // shape mismatch (the agent resolves the id at runtime) → structured error,
    // object untouched.
    let mut state = ChartObjectState::new();
    let ann = mk_annotation(50.0);
    let id = ann.id;
    state.add(Box::new(ann)).expect("seed horizontal");

    let result = ChartCommand::SetAnchors {
        id,
        anchors: AnnotationAnchors::Trendline {
            a: tp(0.0, 0.0),
            b: tp(1.0, 1.0),
        },
    }
    .apply(&mut state, None);
    assert!(
        matches!(result, Err(ChartCommandError::AnchorShapeMismatch { id: e }) if e == id),
        "shape mismatch must error AnchorShapeMismatch, got {result:?}"
    );

    // The horizontal's price is unchanged — the guard fired before mutate.
    let obj = state.objects.get_mut(&id).unwrap();
    let a = obj.as_any_mut().downcast_mut::<Annotation>().unwrap();
    match &a.primitive {
        AnnotationPrimitive::Horizontal(h) => {
            assert_eq!(h.anchor, Anchor::PriceOnly { price: 50.0 }, "unchanged");
        }
        other => panic!("expected horizontal, got {other:?}"),
    }
}

#[test]
fn apply_set_anchors_is_lock_gated() {
    // SetAnchors is geometry mutation → lock-gated.
    let mut state = ChartObjectState::new();
    let mut ann = mk_trendline();
    ann.locked = true;
    let id = ann.id;
    state.add(Box::new(ann)).expect("seed locked trendline");

    let result = ChartCommand::SetAnchors {
        id,
        anchors: AnnotationAnchors::Trendline {
            a: tp(5.0, 50.0),
            b: tp(99.0, 88.0),
        },
    }
    .apply(&mut state, None);
    assert!(
        matches!(result, Err(ChartCommandError::Locked { id: e }) if e == id),
        "SetAnchors on a locked annotation surfaces Locked, got {result:?}"
    );
}

#[test]
fn apply_set_anchors_unknown_id_errors() {
    let mut state = ChartObjectState::new();
    let phantom = ObjectId::new();
    let result = ChartCommand::SetAnchors {
        id: phantom,
        anchors: AnnotationAnchors::Horizontal {
            anchor: Anchor::PriceOnly { price: 1.0 },
        },
    }
    .apply(&mut state, None);
    assert!(
        matches!(result, Err(ChartCommandError::UnknownObject { id }) if id == phantom),
        "SetAnchors on a missing id surfaces UnknownObject, got {result:?}"
    );
}

#[test]
fn set_anchors_serde_wire_shape() {
    let cmd = ChartCommand::SetAnchors {
        id: ObjectId::new(),
        anchors: AnnotationAnchors::Rectangle {
            a: tp(0.0, 10.0),
            b: tp(60.0, 20.0),
        },
    };
    let j = serde_json::to_string(&cmd).unwrap();
    assert!(j.contains("\"kind\":\"set_anchors\""), "json: {j}");
    // Round-trips through the #[serde(tag=\"kind\")] ChartCommand envelope.
    let back: ChartCommand = serde_json::from_str(&j).unwrap();
    assert!(matches!(back, ChartCommand::SetAnchors { .. }));
}

#[test]
fn annotation_commands_serde_wire_shape() {
    let add = ChartCommand::AddAnnotation {
        annotation: mk_annotation(50.0),
    };
    let s = serde_json::to_string(&add).expect("serialize");
    assert!(s.contains(r#""kind":"add_annotation""#), "json: {s}");

    let update = ChartCommand::UpdateAnnotation {
        id: ObjectId::new(),
        patch: AnnotationPatch {
            visible: Some(true),
            ..Default::default()
        },
    };
    let s = serde_json::to_string(&update).expect("serialize");
    assert!(s.contains(r#""kind":"update_annotation""#), "json: {s}");
}
