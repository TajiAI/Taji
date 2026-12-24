//! R-tree spatial index invariants + chart-space correctness.
//!
//! Includes the pre-epoch negative-time correctness check that validates the
//! chart-space-not-pixel-space design's f64 keying.
//!
//! [`SpatialIndex::update`] is the atomic remove+reinsert of a geometry edit.

use taji_chart_objects::{ChartAabb, ObjectId, SpatialEntry, SpatialIndex, SpatialIndexError};

fn mk_aabb(t_min: f64, t_max: f64, p_min: f64, p_max: f64) -> ChartAabb {
    ChartAabb {
        time_min: t_min,
        time_max: t_max,
        price_min: p_min,
        price_max: p_max,
    }
}

fn mk_entry(t_min: f64, t_max: f64, p_min: f64, p_max: f64) -> SpatialEntry {
    SpatialEntry {
        id: ObjectId::new(),
        aabb: mk_aabb(t_min, t_max, p_min, p_max),
    }
}

/// A full-width horizontal line, its time unbounded both ways (see
/// `Annotation::aabb`).
fn mk_line(price: f64) -> SpatialEntry {
    mk_entry(f64::NEG_INFINITY, f64::INFINITY, price, price)
}

/// Eight lines overflow an R-tree node, whose reinsertion takes each envelope's
/// center: NaN for an infinite extent, and a panic in rstar 0.13. The clamp in
/// spatial.rs keeps it finite.
fn mk_overflowing_lines() -> Vec<SpatialEntry> {
    [28.55, 27.75, 30.60, 32.50, 24.10, 26.80, 29.95, 31.20]
        .map(mk_line)
        .to_vec()
}

/// Year 1900 UTC (≈ -2_208_988_800 sec) and 2023: chart space is f64 seconds, so
/// a time before 1970 is negative.
fn mk_ancient_and_modern() -> Vec<SpatialEntry> {
    vec![
        mk_entry(-2_208_988_800.0, -2_208_988_700.0, 0.0, 1.0),
        mk_entry(1_700_000_000.0, 1_700_000_100.0, 0.0, 1.0),
    ]
}

fn index_of(entries: &[SpatialEntry]) -> SpatialIndex {
    let mut idx = SpatialIndex::new();
    for entry in entries {
        idx.insert(entry.clone());
    }
    assert_eq!(idx.len(), entries.len());
    idx
}

#[test]
fn an_entry_is_counted_and_found_only_while_it_is_in_the_index() {
    let mut idx = SpatialIndex::new();
    assert_eq!(idx.len(), 0);
    assert!(idx.is_empty());
    assert!(idx.objects_near([0.0, 0.0], 100.0).is_empty());

    let entry = mk_entry(0.0, 1.0, 0.0, 1.0);
    let entry_id = entry.id;
    idx.insert(entry.clone());
    assert_eq!(idx.len(), 1);

    idx.remove(entry_id);
    assert_eq!(idx.len(), 0);
    assert!(idx.objects_near([0.5, 0.5], 1.0).is_empty());

    idx.insert(entry);
    assert_eq!(idx.len(), 1, "a removed entry goes back in");
    assert_eq!(idx.objects_near([0.5, 0.5], 1.0), [entry_id]);
}

#[test]
fn objects_near_returns_the_entry_within_the_radius_and_no_other() {
    // Each row's first entry is the one in reach.
    for (case, entries, point, radius) in [
        (
            "one by the origin, one far off",
            vec![
                mk_entry(0.0, 1.0, 0.0, 1.0),
                mk_entry(1000.0, 1001.0, 1000.0, 1001.0),
            ],
            [0.5, 0.5],
            1.0,
        ),
        (
            "one before 1970, one after",
            mk_ancient_and_modern(),
            [-2_208_988_750.0, 0.5],
            100.0,
        ),
        (
            "full-width lines, which price alone tells apart",
            mk_overflowing_lines(),
            [1_700_000_000.0, 28.55],
            0.01,
        ),
    ] {
        let found = index_of(&entries).objects_near(point, radius);
        assert_eq!(found, [entries[0].id], "{case}");
    }
}

#[test]
fn objects_in_region_returns_every_entry_the_region_meets_and_no_other() {
    for (case, entries, region, met) in [
        (
            "ten along the time axis",
            (0..10)
                .map(|i| {
                    let t = f64::from(i) * 10.0;
                    mk_entry(t, t + 1.0, 0.0, 1.0)
                })
                .collect::<Vec<_>>(),
            mk_aabb(25.0, 55.0, 0.0, 2.0),
            vec![3_usize, 4, 5],
        ),
        (
            "a region before 1970",
            mk_ancient_and_modern(),
            mk_aabb(-2_208_988_900.0, 0.0, 0.0, 2.0),
            vec![0],
        ),
        (
            "full-width lines, which price alone tells apart",
            mk_overflowing_lines(),
            mk_aabb(1_600_000_000.0, 1_700_000_000.0, 28.0, 31.0),
            vec![0, 2, 6],
        ),
        (
            "a price band over all time",
            vec![
                mk_entry(0.0, 100.0, 50.0, 51.0),
                mk_entry(1_700_000_000.0, 1_700_000_100.0, 50.0, 51.0),
                mk_entry(1_700_000_000.0, 1_700_000_100.0, 90.0, 91.0),
            ],
            mk_aabb(f64::NEG_INFINITY, f64::INFINITY, 49.0, 52.0),
            vec![0, 1],
        ),
    ] {
        let mut found = index_of(&entries).objects_in_region(region);
        found.sort();
        let mut expected: Vec<ObjectId> = met.iter().map(|&i| entries[i].id).collect();
        expected.sort();
        assert_eq!(found, expected, "{case}");
    }
}

#[test]
fn update_moves_its_entry_and_leaves_the_others_where_they_were() {
    // Each of `others` comes with a point it is found at.
    for (case, target, others, new_aabb, old_point, new_point, radius) in [
        (
            "an entry alone",
            mk_entry(0.0, 1.0, 0.0, 1.0),
            vec![],
            mk_aabb(10.0, 11.0, 10.0, 11.0),
            [0.5, 0.5],
            [10.5, 10.5],
            0.1,
        ),
        (
            "an entry beside another",
            mk_entry(0.0, 1.0, 0.0, 1.0),
            vec![(mk_entry(100.0, 101.0, 100.0, 101.0), [100.5, 100.5])],
            mk_aabb(50.0, 51.0, 50.0, 51.0),
            [0.5, 0.5],
            [50.5, 50.5],
            0.1,
        ),
        (
            "a full-width line among enough to overflow a node",
            mk_line(28.55),
            [27.75, 30.60, 32.50, 24.10, 26.80, 29.95, 31.20]
                .map(|price| (mk_line(price), [0.0, price]))
                .to_vec(),
            mk_aabb(f64::NEG_INFINITY, f64::INFINITY, 40.00, 40.00),
            [0.0, 28.55],
            [0.0, 40.00],
            0.01,
        ),
    ] {
        let target_id = target.id;
        let mut idx = SpatialIndex::new();
        idx.insert(target);
        for (other, _) in &others {
            idx.insert(other.clone());
        }
        assert_eq!(idx.len(), 1 + others.len(), "{case}");
        assert_eq!(idx.objects_near(old_point, radius), [target_id], "{case}");
        assert!(idx.objects_near(new_point, radius).is_empty(), "{case}");

        idx.update(target_id, new_aabb).expect("entry exists");

        assert_eq!(idx.len(), 1 + others.len(), "{case}: count unchanged");
        assert!(
            idx.objects_near(old_point, radius).is_empty(),
            "{case}: gone from the old location"
        );
        assert_eq!(
            idx.objects_near(new_point, radius),
            [target_id],
            "{case}: found at the new location"
        );
        for (other, point) in &others {
            assert_eq!(
                idx.objects_near(*point, radius),
                [other.id],
                "{case}: the entry at {point:?} stays"
            );
        }
    }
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
