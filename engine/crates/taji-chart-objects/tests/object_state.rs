//! `ChartObjectState` helpers (`new` / `add` / `remove` / `mutate`).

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
fn add_and_remove_count_the_objects_and_a_duplicate_add_is_refused() {
    for (case, added, removed) in [
        ("one object, removed", 1, 1),
        ("100 objects, half of them removed", 100, 50),
    ] {
        let mut state = ChartObjectState::new();
        assert!(state.objects.is_empty(), "objects starts empty");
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
            assert!(state.objects.contains_key(&id), "{case}: add {i}");
        }

        for (i, id) in ids.iter().take(removed).enumerate() {
            let gone = state.remove(*id);
            assert!(gone.is_some(), "{case}: remove {i} returns the object");
            assert_eq!(state.objects.len(), added - i - 1, "{case}: remove {i}");
        }

        let again = state.remove(ids[0]);
        assert!(again.is_none(), "{case}: remove of missing id returns None");
        for id in ids.iter().skip(removed) {
            assert!(state.objects.contains_key(id), "{case}: the rest stay");
        }
    }

    let mut state = ChartObjectState::new();
    let original = aabb_at(0.0, 1.0, 0.0, 1.0);
    let first = Box::new(MutObj::new(original));
    let id = first.id();
    state.add(first).expect("first add succeeds");
    assert_eq!(state.objects.len(), 1);

    let dup = Box::new(MutObj::with_id(id, aabb_at(100.0, 101.0, 100.0, 101.0)));
    match state.add(dup) {
        Err(ChartCommandError::DuplicateObject { id: err_id }) => {
            assert_eq!(err_id, id, "error carries the colliding id");
        }
        other => panic!("expected DuplicateObject, got {other:?}"),
    }
    assert_eq!(state.objects.len(), 1);
    assert_eq!(
        state.objects[&id].aabb(),
        original,
        "no overwrite — original survives"
    );
}

#[test]
fn mutate_writes_the_object_and_refuses_an_unknown_id() {
    let mut state = ChartObjectState::new();
    let obj = Box::new(MutObj::new(aabb_at(0.0, 1.0, 0.0, 1.0)));
    let id = state.add(obj).expect("add succeeds");

    let moved = aabb_at(10.0, 11.0, 10.0, 11.0);
    state
        .mutate(id, |obj| {
            obj.as_any_mut()
                .downcast_mut::<MutObj>()
                .expect("is MutObj")
                .aabb = moved;
        })
        .expect("mutate succeeds");
    assert_eq!(state.objects[&id].aabb(), moved);

    let phantom = ObjectId::new(); // never inserted
    match state.mutate(phantom, |_obj| panic!("no object to mutate")) {
        Err(ChartCommandError::UnknownObject { id: err_id }) => assert_eq!(err_id, phantom),
        other => panic!("expected UnknownObject, got {other:?}"),
    }
}
