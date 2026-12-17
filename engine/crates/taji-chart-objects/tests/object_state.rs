//! `ChartObjectState` helpers (`new` / `add` / `remove` /
//! `mutate`) that keep `objects` + `spatial_index` in sync.
//!
//! The stub `MutObj` mirrors the `MockObject` pattern in `tests/object_trait.rs`
//! but adds `RefCell<ChartAabb>` interior mutability so the `mutate` closure
//! can change the AABB through the trait-object's `&mut dyn ChartObject` — the
//! trait is `Send` (not `Sync`), so `RefCell` is the right choice for
//! non-`Sync` interior mutability.

use std::cell::RefCell;

use taji_chart_objects::{
    ChartAabb, ChartCommandError, ChartObject, ChartObjectSource, ChartObjectState, DeskId,
    ObjectId, ObjectOwner,
};

/// Minimal `ChartObject` stub with a mutable AABB for exercising
/// `ChartObjectState::mutate`. Interior mutability via `RefCell` because
/// `mutate` hands the trait object out as `&mut dyn ChartObject` but `aabb()`
/// takes `&self`.
#[derive(Debug)]
struct MutObj {
    id: ObjectId,
    source: ChartObjectSource,
    aabb: RefCell<ChartAabb>,
}

impl MutObj {
    fn new(aabb: ChartAabb) -> Self {
        Self {
            id: ObjectId::new(),
            source: ChartObjectSource {
                owner: ObjectOwner::User,
                desk_id: DeskId(taji_types::ids::mint("desk")),
                model: None,
                turn_id: None,
            },
            aabb: RefCell::new(aabb),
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
        *self.aabb.borrow()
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
fn new_state_is_empty() {
    let state = ChartObjectState::new();
    assert!(state.objects.is_empty(), "objects starts empty");
    assert_eq!(state.spatial_index.len(), 0, "spatial_index starts empty");
    assert!(state.spatial_index.is_empty());
    assert_eq!(state.undo_stack.len(), 0, "undo_stack starts empty");
    assert!(state.undo_stack.is_empty());
    assert_eq!(state.undo_stack.cursor(), 0);
}

#[test]
fn add_then_remove_round_trip() {
    let mut state = ChartObjectState::new();
    let obj = Box::new(MutObj::new(aabb_at(0.0, 1.0, 0.0, 1.0)));
    let id = state.add(obj).expect("add succeeds");

    assert_eq!(state.objects.len(), 1, "add inserts into objects");
    assert_eq!(
        state.spatial_index.len(),
        1,
        "add inserts into spatial_index"
    );
    assert!(state.objects.contains_key(&id));

    let removed = state.remove(id);
    assert!(removed.is_some(), "remove returns the removed object");
    assert_eq!(state.objects.len(), 0, "remove deletes from objects");
    assert_eq!(
        state.spatial_index.len(),
        0,
        "remove deletes from spatial_index"
    );

    // Removing an unknown id is a graceful no-op.
    let again = state.remove(id);
    assert!(again.is_none(), "remove of missing id returns None");
}

#[test]
fn mutate_updates_spatial_index_when_aabb_changes() {
    let mut state = ChartObjectState::new();
    let obj = Box::new(MutObj::new(aabb_at(0.0, 1.0, 0.0, 1.0)));
    let id = state.add(obj).expect("add succeeds");

    // Sanity: the original AABB centers at (0.5, 0.5); a tiny radius around
    // that point should find the object at the original location and NOT at
    // the new location.
    let near_original = state.spatial_index.objects_near([0.5, 0.5], 0.1);
    assert_eq!(near_original, vec![id], "found at original location");
    let near_new = state.spatial_index.objects_near([10.5, 10.5], 0.1);
    assert!(
        near_new.is_empty(),
        "not at the new location before mutation"
    );

    // Drive a new AABB through the stub's interior-mutability `RefCell` from
    // INSIDE the mutate closure. The closure receives `&mut dyn ChartObject`,
    // but `set_aabb(&self, ...)` is `&self` (RefCell), so we'd normally need
    // a typed downcast. ChartObject isn't `Any`-compatible, so the test reaches
    // the inner stub via a side-channel: an `Rc<RefCell<ChartAabb>>` shared
    // between the test driver and the stub.
    //
    // Simpler: capture an alias to the boxed object before the move into
    // `state.add` via `Rc`-shared state, then mutate it from the test driver
    // before calling mutate(). Since add() consumes the Box, we instead drop
    // the original instance and rebuild it at the same id.
    let new_aabb = aabb_at(10.0, 11.0, 10.0, 11.0);
    {
        // Replace the boxed object with a fresh stub carrying the new AABB at
        // the same id. The bypass models "manipulate() changed the AABB by
        // updating an internal field"; mutate() then pushes the new aabb()
        // through SpatialIndex::update.
        let fresh = MutObj {
            id,
            source: ChartObjectSource {
                owner: ObjectOwner::User,
                desk_id: DeskId(taji_types::ids::mint("desk")),
                model: None,
                turn_id: None,
            },
            aabb: RefCell::new(new_aabb),
        };
        let boxed: Box<dyn ChartObject> = Box::new(fresh);
        state.objects.insert(id, boxed);
    }

    // Call mutate with an empty closure — the value-add is the post-mutation
    // `obj.aabb()` read + `spatial_index.update` push (the helper under test).
    let result = state.mutate(id, |_obj| {});
    assert!(
        result.is_ok(),
        "mutate after AABB change succeeds: {result:?}"
    );

    // Spatial index now finds the object at the new location, not the old.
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
}

#[test]
fn mutate_unknown_id_returns_unknown_object() {
    let mut state = ChartObjectState::new();
    let phantom = ObjectId::new(); // never inserted
    let result = state.mutate(phantom, |_obj| {});
    assert!(
        matches!(result, Err(ChartCommandError::UnknownObject { id }) if id == phantom),
        "mutate on missing id returns UnknownObject {{ id }}, got: {result:?}"
    );
}

#[test]
fn add_remove_round_trip_100_objects() {
    let mut state = ChartObjectState::new();
    let mut ids = Vec::with_capacity(100);
    for i in 0..100 {
        let t = i as f64 * 10.0;
        let p = i as f64 * 5.0;
        let obj = Box::new(MutObj::new(aabb_at(t, t + 1.0, p, p + 1.0)));
        let id = state.add(obj).expect("add succeeds");
        ids.push(id);
        assert_eq!(state.objects.len(), i + 1);
        assert_eq!(state.spatial_index.len(), i + 1);
    }
    assert_eq!(state.objects.len(), 100);
    assert_eq!(state.spatial_index.len(), 100);

    // Remove the first half; assert both maps shrink in lockstep.
    for (i, id) in ids.iter().take(50).enumerate() {
        let removed = state.remove(*id);
        assert!(removed.is_some(), "removed object {i} exists");
        assert_eq!(state.objects.len(), 100 - i - 1);
        assert_eq!(state.spatial_index.len(), 100 - i - 1);
    }
    assert_eq!(state.objects.len(), 50);
    assert_eq!(state.spatial_index.len(), 50);

    // The remaining 50 ids should all still resolve in both maps.
    for id in ids.iter().skip(50) {
        assert!(state.objects.contains_key(id));
    }
}

#[test]
fn add_rejects_duplicate_id_without_overwrite_or_double_insert() {
    // `add` rejects a second object whose `ObjectId`
    // collides with one already present, instead of silently overwriting
    // `objects` AND double-inserting into the spatial index (the pre-Task-3
    // corruption). The original object must remain intact: one entry in
    // `objects`, one entry in `spatial_index`.
    let mut state = ChartObjectState::new();
    let first = Box::new(MutObj::new(aabb_at(0.0, 1.0, 0.0, 1.0)));
    let id = first.id();
    state.add(first).expect("first add succeeds");
    assert_eq!(state.objects.len(), 1);
    assert_eq!(state.spatial_index.len(), 1);

    // Build a SECOND, distinct object that reports the SAME id (mirrors the
    // inline-construction pattern used by `mutate_updates_*` to mint a stub at
    // a chosen id). Its AABB lives far from the first so a successful
    // double-insert would be observable as a second spatial entry.
    let dup = Box::new(MutObj {
        id,
        source: ChartObjectSource {
            owner: ObjectOwner::User,
            desk_id: DeskId(taji_types::ids::mint("desk")),
            model: None,
            turn_id: None,
        },
        aabb: RefCell::new(aabb_at(100.0, 101.0, 100.0, 101.0)),
    });

    let result = state.add(dup);
    match result {
        Err(ChartCommandError::DuplicateObject { id: err_id }) => {
            assert_eq!(err_id, id, "error carries the colliding id");
        }
        other => panic!("expected DuplicateObject, got {other:?}"),
    }

    // The rejected add left NOTHING behind: original intact, no polluted
    // spatial entry (the `contains_key` guard fires BEFORE `spatial_index.insert`).
    assert_eq!(state.objects.len(), 1, "no overwrite — original survives");
    assert_eq!(
        state.spatial_index.len(),
        1,
        "no double-insert — exactly one spatial entry"
    );
    // The surviving object is the FIRST one (its AABB centers at (0.5, 0.5),
    // not the duplicate's (100.5, 100.5)).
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
fn mutate_returns_spatial_index_invariant_violation_when_index_out_of_sync() {
    // Cover the third observable outcome of mutate() — `id`
    // lives in `objects` but has no matching `spatial_index` entry. Caller
    // bug surface (someone bypassed add()/mutate()/remove()); mutate() must
    // surface a typed error instead of panicking.
    let mut state = ChartObjectState::new();
    let obj = Box::new(MutObj::new(aabb_at(0.0, 1.0, 0.0, 1.0)));
    let id = state.add(obj).expect("add succeeds");
    // Force the invariant violation: drop the spatial-index entry directly,
    // leaving the object in `objects`.
    state.spatial_index.remove(id);
    assert_eq!(state.objects.len(), 1);
    assert_eq!(state.spatial_index.len(), 0);

    let result = state.mutate(id, |_obj| {});
    match result {
        Err(ChartCommandError::SpatialIndexInvariantViolation { id: err_id }) => {
            assert_eq!(err_id, id);
        }
        other => panic!("expected SpatialIndexInvariantViolation, got {other:?}"),
    }
}
