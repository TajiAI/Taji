//! R-tree spatial index for ChartObjects — keyed in CHART SPACE (time-seconds × price),
//! not pixel space.
//!
//! Chart-space keying means inserts only happen on object mutation, not on pan/zoom —
//! the viewport transform happens at query time. Pixel-space keying would force
//! a full index rebuild on every wheel tick, defeating the index's purpose.
//!
//! Single-threaded `&mut self` access (no `parking_lot`/`RwLock`, no
//! `Arc<Mutex<T>>`: this crate's Send-not-Sync trait discipline).
//! `rstar::RTree` is `Send` but not `Sync`; the index lives behind `&mut`
//! on [`ChartObjectState`] (see `geometry.rs`), mutated only from the main thread per
//! the engine's existing main-thread invariant (mirrors the `Pane` trait
//! discipline in `taji-chart::pane`).
//!
//! [`ChartObjectState`]: crate::ChartObjectState

use rstar::{AABB, PointDistance, RTree, RTreeObject};
use thiserror::Error;

use crate::geometry::ChartAabb;
use crate::id::ObjectId;

/// Errors returnable by [`SpatialIndex::update`]. `#[non_exhaustive]` per
/// engine-wide convention for cross-boundary error enums.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum SpatialIndexError {
    /// The `id` passed to [`SpatialIndex::update`] is not present in the
    /// index. Indicates the caller already removed the entry out-of-band, or
    /// never inserted it. Caller bug — propagate to surface, do not swallow.
    #[error("spatial index has no entry for object id {id:?}")]
    NotFound { id: ObjectId },
}

/// One indexed object: the [`ObjectId`] + its cheap [`ChartAabb`]. The full
/// `ChartObject` stays in `ChartObjectState.objects` — this index only narrows
/// the candidate set.
#[derive(Clone, Debug, PartialEq)]
pub struct SpatialEntry {
    pub id: ObjectId,
    pub aabb: ChartAabb,
}

/// Finite clamp applied to every coordinate that enters an `rstar` envelope.
///
/// `ChartAabb` legitimately carries `±f64::INFINITY` for unbounded extents
/// (full-width horizontal lines, extended trendlines — see
/// `Annotation::aabb()`), which makes `Envelope::center()` compute
/// `(-∞ + ∞) / 2 = NaN` and `perimeter_value()` evaluate to `∞`. In
/// rstar 0.13 that panicked on `partial_cmp(NaN).unwrap()` inside
/// `get_nodes_for_reinsertion` (`algorithm/rstar.rs:340`); rstar 0.14 uses
/// total order (`.ord()`) so it no longer panics, and the clamp stays so
/// split/reinsertion heuristics stay finite along the price axis rather than
/// degenerating on `NaN`/`∞`.
///
/// Clamping at this adapter seam — rather than changing `ChartAabb` — keeps
/// the unbounded semantics intact for precise hit-tests while guaranteeing
/// rstar only ever sees finite math. Index correctness is unaffected: every
/// reachable chart coordinate (unix seconds ≈ 1.7e9, prices) sits far inside
/// the sentinel, so a clamped envelope still covers every real query, and
/// products of clamped extents (≤ (2e15)² = 4e30) stay finite in f64.
const ENVELOPE_CLAMP: f64 = 1e15;

/// Map one `ChartAabb` coordinate into rstar-safe space. NaN is always a
/// caller bug — no geometry path produces it, and `agent_ingest` validates
/// `is_finite()` on every anchor field before deserialization — so: panic in
/// debug builds, degrade to `0.0` in release rather than poisoning the tree.
/// Unlike the canonical-bar release-snap (which logs), the snap here is
/// silent: the path is unreachable in production, not a degradation worth a
/// `log` dependency.
fn rstar_safe(coord: f64) -> f64 {
    if coord.is_nan() {
        debug_assert!(false, "ChartAabb coordinate is NaN");
        return 0.0;
    }
    coord.clamp(-ENVELOPE_CLAMP, ENVELOPE_CLAMP)
}

impl RTreeObject for SpatialEntry {
    type Envelope = AABB<[f64; 2]>;

    fn envelope(&self) -> Self::Envelope {
        AABB::from_corners(
            [
                rstar_safe(self.aabb.time_min),
                rstar_safe(self.aabb.price_min),
            ],
            [
                rstar_safe(self.aabb.time_max),
                rstar_safe(self.aabb.price_max),
            ],
        )
    }
}

impl PointDistance for SpatialEntry {
    fn distance_2(&self, point: &[f64; 2]) -> f64 {
        // Distance squared from `point` to the nearest edge of `self.aabb`.
        // R-tree uses this for nearest-neighbor / radius queries; only
        // meaningful for hit-tests that ask "closest object to cursor."
        //
        // For each axis: clamp `point` to the [min, max] interval and take the
        // signed overshoot. Inside the box → 0 on that axis; outside → positive
        // distance to the nearer edge. Both overshoots can't be positive
        // simultaneously, so the `.max(0.0)` chain collapses to whichever side
        // the point sits on.
        let env = self.envelope();
        let dx = (env.lower()[0] - point[0])
            .max(0.0)
            .max(point[0] - env.upper()[0]);
        let dy = (env.lower()[1] - point[1])
            .max(0.0)
            .max(point[1] - env.upper()[1]);
        dx * dx + dy * dy
    }
}

/// Chart-space spatial index over [`SpatialEntry`]s.
///
/// Insert on object mutation. Query on hit-test / region-query. Remove on object
/// delete. The index does NOT own the `ChartObject`s themselves — those live in
/// `ChartObjectState.objects` —
/// this is purely a spatial accelerator.
#[derive(Debug)]
pub struct SpatialIndex {
    tree: RTree<SpatialEntry>,
}

// SpatialIndex follows the same engine-only-minter discipline as ObjectId
// — Default is deliberately not derived. The engine owns the
// sole instantiation point (`ChartObjectState`, with the spatial-index field); ad-hoc `Default::default()` calls would mask a structural bug
// (an orphan index disconnected from `ChartObjectState.objects`). See
// `id.rs` for the full rationale.
#[allow(clippy::new_without_default)]
impl SpatialIndex {
    /// Construct an empty index.
    #[must_use]
    pub fn new() -> Self {
        Self { tree: RTree::new() }
    }

    /// Insert one entry. O(log N).
    pub fn insert(&mut self, entry: SpatialEntry) {
        self.tree.insert(entry);
    }

    /// Remove by [`ObjectId`]. For the engine's unique-id invariant this is
    /// effectively O(log N) — the iter-filter scan only matches one entry.
    ///
    /// `rstar::RTree::remove(&T)` keys on full `PartialEq` equality, so we
    /// can't construct a removal probe from `id` alone (the `ChartAabb` is
    /// not known at delete time). Collect-then-remove preserves correctness
    /// without forcing callers to keep the original `SpatialEntry`.
    pub fn remove(&mut self, id: ObjectId) {
        let to_remove: Vec<SpatialEntry> =
            self.tree.iter().filter(|e| e.id == id).cloned().collect();
        for entry in &to_remove {
            self.tree.remove(entry);
        }
    }

    /// Atomically replace the `aabb` for an existing [`ObjectId`] — remove the
    /// old entry, insert a new one with `new_aabb`. **This is the preferred
    /// path for in-place geometry mutations** since a caller-driven `remove(id)` followed by
    /// `insert(SpatialEntry { id, new_aabb })` is the SAME instruction sequence,
    /// but exposing them as separate methods invites a ghost-object hit-test
    /// race between the two calls (no concurrent hit-test in single-threaded
    /// v1, but the single-method contract enforces correctness at the API
    /// boundary).
    ///
    /// Returns `Ok(())` on success (entry found + replaced), `Err(NotFound)`
    /// when `id` has no entry. Errors are reportable up the apply path —
    /// callers should propagate to surface the bug rather than swallow.
    ///
    /// O(log N) — single remove + single insert.
    ///
    /// # Errors
    /// [`SpatialIndexError::NotFound`] when `id` is not present in the index.
    /// Indicates a caller bug (the object was deleted out-of-band, or never
    /// inserted) — should propagate to the caller's error surface.
    pub fn update(&mut self, id: ObjectId, new_aabb: ChartAabb) -> Result<(), SpatialIndexError> {
        let existing: Vec<SpatialEntry> =
            self.tree.iter().filter(|e| e.id == id).cloned().collect();
        if existing.is_empty() {
            return Err(SpatialIndexError::NotFound { id });
        }
        for entry in &existing {
            self.tree.remove(entry);
        }
        self.tree.insert(SpatialEntry { id, aabb: new_aabb });
        Ok(())
    }

    /// Return all [`ObjectId`]s whose AABB envelope lies within `radius` (in
    /// chart-space units) of `point`.
    ///
    /// `rstar` takes squared radius internally; this API takes the linear
    /// radius for caller ergonomics and squares it here.
    #[must_use]
    pub fn objects_near(&self, point: [f64; 2], radius: f64) -> Vec<ObjectId> {
        let radius_sq = radius * radius;
        self.tree
            .locate_within_distance(point, radius_sq)
            .map(|e| e.id)
            .collect()
    }

    /// Return all [`ObjectId`]s whose AABB envelope intersects `region`. Used
    /// for marquee-select / lasso queries.
    #[must_use]
    pub fn objects_in_region(&self, region: ChartAabb) -> Vec<ObjectId> {
        let envelope = AABB::from_corners(
            [rstar_safe(region.time_min), rstar_safe(region.price_min)],
            [rstar_safe(region.time_max), rstar_safe(region.price_max)],
        );
        self.tree
            .locate_in_envelope_intersecting(envelope)
            .map(|e| e.id)
            .collect()
    }

    /// Number of indexed entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.tree.size()
    }

    /// True if the index has no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tree.size() == 0
    }
}
