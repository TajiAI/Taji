//! R-tree spatial index invariants + chart-space correctness.
//!
//! Includes the pre-epoch negative-time correctness check that validates the
//! chart-space-not-pixel-space design's f64 keying.
//!
//! [`SpatialIndex::update`] is for atomic remove+reinsert
//! during `ChartObject::manipulate()` (Move/Resize) — see the 3 `spatial_update_*`
//! tests at the bottom.

use taji_chart_objects::{ChartAabb, ObjectId, SpatialEntry, SpatialIndex, SpatialIndexError};

fn mk_entry(t_min: f64, t_max: f64, p_min: f64, p_max: f64) -> SpatialEntry {
    SpatialEntry {
        id: ObjectId::new(),
        aabb: ChartAabb {
            time_min: t_min,
            time_max: t_max,
            price_min: p_min,
            price_max: p_max,
        },
    }
}

#[test]
fn spatial_empty_index_returns_no_candidates() {
    let idx = SpatialIndex::new();
    assert_eq!(idx.len(), 0);
    assert!(idx.is_empty());
    assert!(idx.objects_near([0.0, 0.0], 100.0).is_empty());
}

#[test]
fn spatial_insert_then_objects_near() {
    let mut idx = SpatialIndex::new();
    let near = mk_entry(0.0, 1.0, 0.0, 1.0); // AABB centered near origin
    let far = mk_entry(1000.0, 1001.0, 1000.0, 1001.0); // AABB far from origin
    let near_id = near.id;
    idx.insert(near);
    idx.insert(far);
    let found = idx.objects_near([0.5, 0.5], 1.0);
    assert_eq!(found.len(), 1, "only the near entry should match radius 1");
    assert_eq!(found[0], near_id);
}

#[test]
fn spatial_objects_in_region() {
    let mut idx = SpatialIndex::new();
    let mut ids = Vec::new();
    for i in 0..10 {
        let t = f64::from(i) * 10.0;
        let entry = mk_entry(t, t + 1.0, 0.0, 1.0);
        ids.push(entry.id);
        idx.insert(entry);
    }
    let region = ChartAabb {
        time_min: 25.0,
        time_max: 55.0,
        price_min: 0.0,
        price_max: 2.0,
    };
    let found = idx.objects_in_region(region);
    // Entries 3, 4, 5 have time_min ∈ {30, 40, 50} all within [25, 55].
    assert_eq!(found.len(), 3, "exactly 3 entries should intersect region");
}

#[test]
fn spatial_remove_drops_entry() {
    let mut idx = SpatialIndex::new();
    let entry = mk_entry(0.0, 1.0, 0.0, 1.0);
    let entry_id = entry.id;
    idx.insert(entry);
    assert_eq!(idx.len(), 1);
    idx.remove(entry_id);
    assert_eq!(idx.len(), 0);
    assert!(idx.objects_near([0.5, 0.5], 1.0).is_empty());
}

#[test]
fn spatial_pre_epoch_negative_time_works() {
    // The R-tree is keyed in chart-space using f64 — supports negative time
    // (e.g., annotations on a pre-1970 historical chart). Verify that
    // `time_secs` < 0 works in both insert and query.
    let mut idx = SpatialIndex::new();
    // Year 1900 UTC ≈ -2_208_988_800 sec; well-defined as f64.
    let ancient = mk_entry(-2_208_988_800.0, -2_208_988_700.0, 0.0, 1.0);
    let modern = mk_entry(1_700_000_000.0, 1_700_000_100.0, 0.0, 1.0);
    let ancient_id = ancient.id;
    idx.insert(ancient);
    idx.insert(modern);
    let near_ancient = idx.objects_near([-2_208_988_750.0, 0.5], 100.0);
    assert_eq!(near_ancient.len(), 1);
    assert_eq!(near_ancient[0], ancient_id);

    let region = ChartAabb {
        time_min: -2_208_988_900.0,
        time_max: 0.0,
        price_min: 0.0,
        price_max: 2.0,
    };
    let found = idx.objects_in_region(region);
    assert_eq!(
        found.len(),
        1,
        "only ancient entry should intersect pre-epoch region"
    );
    assert_eq!(found[0], ancient_id);
}

#[test]
fn spatial_insert_then_remove_then_reinsert() {
    // Regression: ensure the index correctly handles churn
    // (insert / remove / re-insert).
    let mut idx = SpatialIndex::new();
    let entry = mk_entry(0.0, 1.0, 0.0, 1.0);
    let entry_id = entry.id;
    idx.insert(entry.clone());
    assert_eq!(idx.len(), 1);
    idx.remove(entry_id);
    assert_eq!(idx.len(), 0);
    idx.insert(entry);
    assert_eq!(idx.len(), 1);
}

#[test]
fn spatial_update_replaces_aabb_for_existing_id() {
    // atomic remove+reinsert preserves identity, shifts envelope.
    let mut idx = SpatialIndex::new();
    let entry = mk_entry(0.0, 1.0, 0.0, 1.0);
    let entry_id = entry.id;
    idx.insert(entry);
    // Old query hits the original location, misses the new one.
    assert_eq!(idx.objects_near([0.5, 0.5], 0.1).len(), 1);
    assert_eq!(idx.objects_near([10.5, 10.5], 0.1).len(), 0);

    let new_aabb = ChartAabb {
        time_min: 10.0,
        time_max: 11.0,
        price_min: 10.0,
        price_max: 11.0,
    };
    idx.update(entry_id, new_aabb).expect("entry exists");

    // After update: old location misses, new location hits, count unchanged.
    assert_eq!(idx.len(), 1);
    assert_eq!(idx.objects_near([0.5, 0.5], 0.1).len(), 0);
    assert_eq!(idx.objects_near([10.5, 10.5], 0.1).len(), 1);
}

#[test]
fn spatial_update_missing_id_returns_not_found() {
    // caller bug surfaces via NotFound rather than silent insert.
    let mut idx = SpatialIndex::new();
    let phantom_id = ObjectId::new();
    let new_aabb = ChartAabb {
        time_min: 0.0,
        time_max: 1.0,
        price_min: 0.0,
        price_max: 1.0,
    };
    let result = idx.update(phantom_id, new_aabb);
    match result {
        Err(SpatialIndexError::NotFound { id }) => assert_eq!(id, phantom_id),
        other => panic!("expected NotFound, got {other:?}"),
    }
    // No silent insert: index still empty.
    assert_eq!(idx.len(), 0);
}

#[test]
fn spatial_unbounded_horizontals_survive_node_overflow() {
    // Regression: full-width horizontal
    // lines carry time_min/max = ±∞ in their ChartAabb (see Annotation::aabb).
    // An infinite extent makes Envelope::center() compute (-∞ + ∞)/2 = NaN,
    // which in rstar 0.13 panicked on partial_cmp(NaN).unwrap() inside
    // get_nodes_for_reinsertion (rstar 0.14 uses total order, and the clamp
    // keeps split/reinsertion heuristics finite).
    // The envelope clamp in spatial.rs keeps this
    // sequence well-behaved; 8 inserts here guarantees the overflow path runs.
    let mut idx = SpatialIndex::new();
    let mut ids = Vec::new();
    // First four prices reproduce the panic (28.55 / 27.75 / 30.60 / 32.50).
    for price in [28.55, 27.75, 30.60, 32.50, 24.10, 26.80, 29.95, 31.20] {
        let entry = mk_entry(f64::NEG_INFINITY, f64::INFINITY, price, price);
        ids.push(entry.id);
        idx.insert(entry); // must not panic at any insert
    }
    assert_eq!(idx.len(), 8);

    // The index still narrows correctly: a cursor at any time coordinate
    // sits inside the (clamped) all-time envelope, so only price decides.
    let hits = idx.objects_near([1_700_000_000.0, 28.55], 0.01);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0], ids[0]);

    // Region query: prices 28.55, 29.95, 30.60 lie within [28, 31].
    let region = ChartAabb {
        time_min: 1_600_000_000.0,
        time_max: 1_700_000_000.0,
        price_min: 28.0,
        price_max: 31.0,
    };
    let found = idx.objects_in_region(region);
    assert_eq!(
        found.len(),
        3,
        "exactly the 3 in-range horizontals intersect"
    );
}

#[test]
fn spatial_unbounded_region_query_clamps_safely() {
    // Inverse of the overflow test: the UNBOUNDED side is the query region
    // ("everything at this price band, any time"). The clamp must apply to
    // the region envelope too — no panic, and the band still selects by
    // price alone across arbitrarily distant times.
    let mut idx = SpatialIndex::new();
    let near_epoch = mk_entry(0.0, 100.0, 50.0, 51.0);
    let modern = mk_entry(1_700_000_000.0, 1_700_000_100.0, 50.0, 51.0);
    let out_of_band = mk_entry(1_700_000_000.0, 1_700_000_100.0, 90.0, 91.0);
    let near_epoch_id = near_epoch.id;
    let modern_id = modern.id;
    idx.insert(near_epoch);
    idx.insert(modern);
    idx.insert(out_of_band);

    let region = ChartAabb {
        time_min: f64::NEG_INFINITY,
        time_max: f64::INFINITY,
        price_min: 49.0,
        price_max: 52.0,
    };
    let mut found = idx.objects_in_region(region);
    found.sort();
    let mut expected = vec![near_epoch_id, modern_id];
    expected.sort();
    assert_eq!(
        found, expected,
        "all-time band selects both in-band entries"
    );
}

#[test]
fn spatial_update_on_unbounded_entry_moves_price_level() {
    // The SetPrice manipulate path on a horizontal: update() replaces one
    // unbounded AABB with another. Must survive churn past node capacity.
    let mut idx = SpatialIndex::new();
    let target = mk_entry(f64::NEG_INFINITY, f64::INFINITY, 28.55, 28.55);
    let target_id = target.id;
    idx.insert(target);
    for price in [27.75, 30.60, 32.50, 24.10, 26.80, 29.95, 31.20] {
        idx.insert(mk_entry(f64::NEG_INFINITY, f64::INFINITY, price, price));
    }

    let new_aabb = ChartAabb {
        time_min: f64::NEG_INFINITY,
        time_max: f64::INFINITY,
        price_min: 40.00,
        price_max: 40.00,
    };
    idx.update(target_id, new_aabb).expect("entry exists");

    assert_eq!(idx.len(), 8);
    assert!(idx.objects_near([0.0, 28.55], 0.01).is_empty());
    let hits = idx.objects_near([0.0, 40.00], 0.01);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0], target_id);
}

#[test]
fn spatial_update_preserves_other_entries() {
    // updating one entry doesn't disturb adjacent entries.
    let mut idx = SpatialIndex::new();
    let target = mk_entry(0.0, 1.0, 0.0, 1.0);
    let target_id = target.id;
    let bystander = mk_entry(100.0, 101.0, 100.0, 101.0);
    let bystander_id = bystander.id;
    idx.insert(target);
    idx.insert(bystander);
    assert_eq!(idx.len(), 2);

    let new_aabb = ChartAabb {
        time_min: 50.0,
        time_max: 51.0,
        price_min: 50.0,
        price_max: 51.0,
    };
    idx.update(target_id, new_aabb).expect("entry exists");

    assert_eq!(idx.len(), 2);
    // Bystander still at original location.
    let bystander_hits = idx.objects_near([100.5, 100.5], 0.1);
    assert_eq!(bystander_hits.len(), 1);
    assert_eq!(bystander_hits[0], bystander_id);
    // Target at new location.
    let target_hits = idx.objects_near([50.5, 50.5], 0.1);
    assert_eq!(target_hits.len(), 1);
    assert_eq!(target_hits[0], target_id);
}
