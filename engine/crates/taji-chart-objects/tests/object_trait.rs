//! ChartObject trait dyn-compatibility + fixture roundtrip.

use static_assertions::{assert_impl_all, assert_obj_safe};
use taji_chart_objects::{
    ChartAabb, ChartObject, ChartObjectSource, DeskId, ObjectId, ObjectOwner,
};
use uuid::Uuid;

// Compile-time guarantees (already in object.rs but pinned here for the test
// crate's view too).
assert_obj_safe!(ChartObject);
assert_impl_all!(Box<dyn ChartObject>: Send);

#[derive(Debug)]
struct MockObject {
    id: ObjectId,
    source: ChartObjectSource,
}

impl MockObject {
    fn new() -> Self {
        Self {
            id: ObjectId::new(),
            source: ChartObjectSource {
                owner: ObjectOwner::User,
                desk_id: DeskId(Uuid::now_v7()),
                model: None,
                turn_id: None,
            },
        }
    }
}

impl ChartObject for MockObject {
    fn id(&self) -> ObjectId {
        self.id
    }
    fn source(&self) -> &ChartObjectSource {
        &self.source
    }
    fn aabb(&self) -> ChartAabb {
        ChartAabb {
            time_min: 0.0,
            time_max: 1.0,
            price_min: 0.0,
            price_max: 1.0,
        }
    }
    fn as_any_mut(&mut self) -> &mut dyn core::any::Any {
        self
    }
    fn as_any(&self) -> &dyn core::any::Any {
        self
    }
}

#[test]
fn box_dyn_chart_object_constructible() {
    let mock: Box<dyn ChartObject> = Box::new(MockObject::new());
    let _id = mock.id();
    let _source = mock.source();
    let _aabb = mock.aabb();
}

#[test]
fn heterogeneous_collection_of_dyn_chart_object() {
    // Smoke for the future ChartObjectState.objects HashMap usage.
    let bag: Vec<Box<dyn ChartObject>> =
        vec![Box::new(MockObject::new()), Box::new(MockObject::new())];
    assert_eq!(bag.len(), 2);
    let ids: Vec<ObjectId> = bag.iter().map(|o| o.id()).collect();
    assert_ne!(
        ids[0], ids[1],
        "two MockObjects must have distinct ObjectIds"
    );
}
