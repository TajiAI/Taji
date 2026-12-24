//! `ChartObjectState` helpers (`new` / `add` / `remove` /
//! `mutate`) that keep `objects` + `spatial_index` in sync.

use taji_chart_objects::{
    ChartAabb, ChartCommandError, ChartObject, ChartObjectSource, ChartObjectState, DeskId,
    ObjectId, ObjectOwner,
};

/// Minimal `ChartObject` stub at a chosen AABB.
#[derive(Debug)]
struct MutObj {
    id: ObjectId,
    source: ChartObjectSource,
    aabb: ChartAabb,
}

impl MutObj {
    fn new(aabb: ChartAabb) -> Self {
        Self::with_id(ObjectId::new(), aabb)
    }

    fn with_id(id: ObjectId, aabb: ChartAabb) -> Self {
        Self {
            id,
            source: ChartObjectSource {
                owner: ObjectOwner::User,
                desk_id: DeskId(taji_types::ids::mint("desk")),
                model: None,
                turn_id: None,
            },
            aabb,
        }
    }
}

impl ChartObject for MutObj {
    fn id(&self) -> ObjectId {
        self.id
    }
    fn source(&self) -> &ChartObjectSource {
        &self.source
    }
    fn aabb(&self) -> ChartAabb {
        self.aabb
    }
    fn as_any_mut(&mut self) -> &mut dyn core::any::Any {
        self
    }
    fn as_any(&self) -> &dyn core::any::Any {
        self
    }
}

fn aabb_at(t_min: f64, t_max: f64, p_min: f64, p_max: f64) -> ChartAabb {
    ChartAabb {
        time_min: t_min,
        time_max: t_max,
        price_min: p_min,
        price_max: p_max,
    }
}

#[test]
fn add_and_remove_keep_objects_and_index_in_step_and_a_duplicate_add_changes_neither() {
    for (case, added, removed) in [
        ("one object, removed", 1, 1),
        ("100 objects, half of them removed", 100, 50),
    ] {
        let mut state = ChartObjectState::new();
        assert!(state.objects.is_empty(), "objects starts empty");
        assert_eq!(state.spatial_index.len(), 0, "spatial_index starts empty");
        assert!(state.spatial_index.is_empty());
        assert_eq!(state.undo_stack.len(), 0, "undo_stack starts empty");
        assert!(state.undo_stack.is_empty());
        assert_eq!(state.undo_stack.cursor(), 0);

        let mut ids = Vec::with_capacity(added);
        for i in 0..added {
            let t = i as f64 * 10.0;
            let p = i as f64 * 5.0;
            let obj = Box::new(MutObj::new(aabb_at(t, t + 1.0, p, p + 1.0)));
            let id = state.add(obj).expect("add succeeds");
            ids.push(id);
            assert_eq!(state.objects.len(), i + 1, "{case}: add {i}");
            assert_eq!(state.spatial_index.len(), i + 1, "{case}: add {i}");
            assert!(state.objects.contains_key(&id), "{case}: add {i}");
        }

        for (i, id) in ids.iter().take(removed).enumerate() {
            let gone = state.remove(*id);
            assert!(gone.is_some(), "{case}: remove {i} returns the object");
            assert_eq!(state.objects.len(), added - i - 1, "{case}: remove {i}");
            assert_eq!(
                state.spatial_index.len(),
                added - i - 1,
                "{case}: remove {i}"
            );
        }

        let again = state.remove(ids[0]);
        assert!(again.is_none(), "{case}: remove of missing id returns None");
        for id in ids.iter().skip(removed) {
            assert!(state.objects.contains_key(id), "{case}: the rest stay");
        }
    }

    let mut state = ChartObjectState::new();
    let first = Box::new(MutObj::new(aabb_at(0.0, 1.0, 0.0, 1.0)));
    let id = first.id();
    state.add(first).expect("first add succeeds");
    assert_eq!(state.objects.len(), 1);
    assert_eq!(state.spatial_index.len(), 1);

    // Far from the first, so an entry of its own in the index would show.
    let dup = Box::new(MutObj::with_id(id, aabb_at(100.0, 101.0, 100.0, 101.0)));
    match state.add(dup) {
        Err(ChartCommandError::DuplicateObject { id: err_id }) => {
            assert_eq!(err_id, id, "error carries the colliding id");
        }
        other => panic!("expected DuplicateObject, got {other:?}"),
    }
    assert_eq!(state.objects.len(), 1, "no overwrite — original survives");
    assert_eq!(
        state.spatial_index.len(),
        1,
        "no double-insert — exactly one spatial entry"
    );
    let near_original = state.spatial_index.objects_near([0.5, 0.5], 0.1);
    assert_eq!(
        near_original,
        vec![id],
        "original object still at its location"
    );
    let near_dup = state.spatial_index.objects_near([100.5, 100.5], 0.1);
    assert!(
        near_dup.is_empty(),
        "rejected duplicate left no spatial entry at its location"
    );
}

#[test]
fn mutate_moves_the_spatial_entry_with_its_object_and_refuses_an_id_either_map_lacks() {
    let mut state = ChartObjectState::new();
    let obj = Box::new(MutObj::new(aabb_at(0.0, 1.0, 0.0, 1.0)));
    let id = state.add(obj).expect("add succeeds");
    let near_original = state.spatial_index.objects_near([0.5, 0.5], 0.1);
    assert_eq!(near_original, vec![id], "found at original location");
    let near_new = state.spatial_index.objects_near([10.5, 10.5], 0.1);
    assert!(
        near_new.is_empty(),
        "not at the new location before mutation"
    );

    // The object reports a new AABB under the same id; `mutate`, its closure
    // empty, reads it and moves the entry.
    let moved = MutObj::with_id(id, aabb_at(10.0, 11.0, 10.0, 11.0));
    state.objects.insert(id, Box::new(moved));
    let result = state.mutate(id, |_obj| {});
    assert!(
        result.is_ok(),
        "mutate after AABB change succeeds: {result:?}"
    );
    let near_old = state.spatial_index.objects_near([0.5, 0.5], 0.1);
    assert!(
        near_old.is_empty(),
        "spatial_index no longer finds at old location"
    );
    let near_new = state.spatial_index.objects_near([10.5, 10.5], 0.1);
    assert_eq!(
        near_new,
        vec![id],
        "spatial_index finds at new location after mutate"
    );

    let phantom = ObjectId::new(); // never inserted

    // Dropping the spatial entry directly is the caller bug (add/mutate/remove
    // bypassed) that must surface as a typed error, not a panic.
    let mut out_of_sync = ChartObjectState::new();
    let obj = Box::new(MutObj::new(aabb_at(0.0, 1.0, 0.0, 1.0)));
    let unindexed = out_of_sync.add(obj).expect("add succeeds");
    out_of_sync.spatial_index.remove(unindexed);
    assert_eq!(out_of_sync.objects.len(), 1);
    assert_eq!(out_of_sync.spatial_index.len(), 0);

    for (case, mut state, id, refusal) in [
        (
            "an id never added",
            ChartObjectState::new(),
            phantom,
            ChartCommandError::UnknownObject { id: phantom },
        ),
        (
            "an object without its spatial entry",
            out_of_sync,
            unindexed,
            ChartCommandError::SpatialIndexInvariantViolation { id: unindexed },
        ),
    ] {
        let error = state.mutate(id, |_obj| {}).expect_err(case);
        assert_eq!(format!("{error:?}"), format!("{refusal:?}"), "{case}");
    }
}
