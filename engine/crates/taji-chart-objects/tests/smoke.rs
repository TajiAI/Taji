//! Crate smoke test.
//!
//! Verifies the crate compiles + `ObjectId::new()` mints distinct values.

use taji_chart_objects::id::ObjectId;

#[test]
fn object_id_new_mints_distinct_values() {
    let a = ObjectId::new();
    let b = ObjectId::new();
    assert_ne!(a, b, "two ObjectId::new() calls must mint distinct UUIDs");
}
