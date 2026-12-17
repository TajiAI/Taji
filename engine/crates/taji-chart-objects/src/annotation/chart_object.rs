//! The [`ChartObject`] impl for [`Annotation`] — aabb / translate /
//! snapshot / content-hash.
//!
//! This is the geometric behavior. The data lives in
//! [`primitive`](super::primitive); the pure math it leans on lives in
//! [`math`](super::math); the anchor accessors in
//! [`value_types`](super::value_types).

use super::math::shift_anchor;
use super::primitive::{Annotation, AnnotationPrimitive};
use super::value_types::{hash_anchor, price_of, time_price};
use crate::geometry::{AnchorDelta, ChartAabb};
use crate::id::ObjectId;
use crate::object::ChartObject;
use crate::snapshot::{AnnotationSnapshot, ChartObjectSnapshot, ChartObjectSnapshotPayload};

impl ChartObject for Annotation {
    fn id(&self) -> ObjectId {
        self.id
    }

    fn source(&self) -> &crate::source::ChartObjectSource {
        &self.source
    }

    fn aabb(&self) -> ChartAabb {
        match &self.primitive {
            // Full-width horizontal line: infinite in time, a point in price.
            AnnotationPrimitive::Horizontal(h) => {
                let p = price_of(&h.anchor);
                ChartAabb {
                    time_min: f64::NEG_INFINITY,
                    time_max: f64::INFINITY,
                    price_min: p,
                    price_max: p,
                }
            }
            AnnotationPrimitive::Trendline(t) => {
                let (ta, pa) = time_price(&t.a);
                let (tb, pb) = time_price(&t.b);
                // Extended trendlines span the full time axis; a bare segment
                // is bounded by its endpoints. Price bounds are always the
                // endpoint min/max (extension is along the line, not vertical).
                let (time_min, time_max) = if t.extend_left || t.extend_right {
                    (f64::NEG_INFINITY, f64::INFINITY)
                } else {
                    (ta.min(tb), ta.max(tb))
                };
                ChartAabb {
                    time_min,
                    time_max,
                    price_min: pa.min(pb),
                    price_max: pa.max(pb),
                }
            }
            AnnotationPrimitive::Rectangle(r) => {
                let (ta, pa) = time_price(&r.a);
                let (tb, pb) = time_price(&r.b);
                ChartAabb {
                    time_min: ta.min(tb),
                    time_max: ta.max(tb),
                    price_min: pa.min(pb),
                    price_max: pa.max(pb),
                }
            }
            // Full-height vertical line: a point in time, infinite in price.
            AnnotationPrimitive::Vertical(v) => {
                let (t, _) = time_price(&v.anchor);
                ChartAabb {
                    time_min: t,
                    time_max: t,
                    price_min: f64::NEG_INFINITY,
                    price_max: f64::INFINITY,
                }
            }
            AnnotationPrimitive::FibRetracement(f) => {
                let (ta, pa) = time_price(&f.a);
                let (tb, pb) = time_price(&f.b);
                let price_at = |r: f64| pa + r * (pb - pa);
                let (price_min, price_max) = f
                    .levels
                    .iter()
                    .map(|&r| price_at(r))
                    .fold((pa.min(pb), pa.max(pb)), |(lo, hi), p| {
                        (lo.min(p), hi.max(p))
                    });
                ChartAabb {
                    time_min: ta.min(tb),
                    time_max: if f.extend_right {
                        f64::INFINITY
                    } else {
                        ta.max(tb)
                    },
                    price_min,
                    price_max,
                }
            }
            AnnotationPrimitive::Text(t) => {
                let (time, price) = time_price(&t.anchor);
                ChartAabb {
                    time_min: time,
                    time_max: time,
                    price_min: price,
                    price_max: price,
                }
            }
            AnnotationPrimitive::Position(p) => {
                let (start, _) = time_price(&p.entry);
                let (end, _) = time_price(&p.end);
                ChartAabb {
                    time_min: start.min(end),
                    time_max: start.max(end),
                    price_min: p.stop.min(p.target),
                    price_max: p.stop.max(p.target),
                }
            }
            // The points' box; what a tool draws past them is the renderer's.
            AnnotationPrimitive::Drawing(d) => d.points.iter().map(time_price).fold(
                ChartAabb {
                    time_min: f64::INFINITY,
                    time_max: f64::NEG_INFINITY,
                    price_min: f64::INFINITY,
                    price_max: f64::NEG_INFINITY,
                },
                |b, (t, p)| ChartAabb {
                    time_min: b.time_min.min(t),
                    time_max: b.time_max.max(t),
                    price_min: b.price_min.min(p),
                    price_max: b.price_max.max(p),
                },
            ),
        }
    }

    fn translate(&mut self, delta: AnchorDelta) {
        match &mut self.primitive {
            AnnotationPrimitive::Horizontal(h) => shift_anchor(&mut h.anchor, delta),
            AnnotationPrimitive::Vertical(v) => shift_anchor(&mut v.anchor, delta),
            AnnotationPrimitive::Trendline(t) => {
                shift_anchor(&mut t.a, delta);
                shift_anchor(&mut t.b, delta);
            }
            AnnotationPrimitive::Rectangle(r) => {
                shift_anchor(&mut r.a, delta);
                shift_anchor(&mut r.b, delta);
            }
            AnnotationPrimitive::FibRetracement(f) => {
                shift_anchor(&mut f.a, delta);
                shift_anchor(&mut f.b, delta);
            }
            AnnotationPrimitive::Text(t) => shift_anchor(&mut t.anchor, delta),
            AnnotationPrimitive::Position(p) => {
                shift_anchor(&mut p.entry, delta);
                shift_anchor(&mut p.end, delta);
                p.stop += delta.d_price;
                p.target += delta.d_price;
            }
            AnnotationPrimitive::Drawing(d) => {
                for point in &mut d.points {
                    shift_anchor(point, delta);
                }
            }
        }
    }

    fn visible(&self) -> bool {
        self.visible
    }

    fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    fn locked(&self) -> bool {
        self.locked
    }

    fn set_locked(&mut self, locked: bool) {
        self.locked = locked;
    }

    fn z_index(&self) -> i16 {
        self.z_index
    }

    fn set_z_index(&mut self, z_index: i16) {
        self.z_index = z_index;
    }

    fn clone_with(&self, new_id: ObjectId) -> Box<dyn ChartObject> {
        // Exhaustive-by-struct-update: a new field added to `Annotation` is
        // auto-carried by `..self.clone()`, so clone semantics never silently
        // drop a field. Only the identity is replaced.
        Box::new(Annotation {
            id: new_id,
            ..self.clone()
        })
    }

    fn as_any_mut(&mut self) -> &mut dyn core::any::Any {
        self
    }

    fn as_any(&self) -> &dyn core::any::Any {
        self
    }

    /// Stable hash of ALL render-affecting state, for the static-scene cache
    /// Annotations are App-side state borrowed into
    /// `ChartEngine::build` per frame with no mutation hook, so the cache MUST
    /// detect a style/label edit that leaves the AABB untouched — that's why
    /// this hashes the full field set, not just geometry. `Annotation` can't
    /// derive `Hash` (`f64` fields), so floats are hand-fed via `to_bits()`.
    ///
    /// Coverage (every field that affects rendered pixels): `id` (so two
    /// distinct annotations never collide in the engine's XOR-fold); the
    /// `primitive` (variant discriminant, each anchor's `f64` time/price bits
    /// via `to_bits()`, and the discrete `extend_left`/`extend_right` flags);
    /// the full `style` (`color`, `width`, `line_style`, `opacity`, `text`); `label`;
    /// `visible`; `z_index`. `source` and `locked` are intentionally excluded —
    /// neither affects the rendered geometry.
    fn content_hash(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();

        self.id.hash(&mut h);

        // Primitive: discriminant + every f64 anchor field (via to_bits) +
        // discrete flags. `hash_anchor` feeds a variant tag + the float bits.
        match &self.primitive {
            AnnotationPrimitive::Horizontal(v) => {
                0u8.hash(&mut h);
                hash_anchor(&v.anchor, &mut h);
            }
            AnnotationPrimitive::Trendline(v) => {
                1u8.hash(&mut h);
                hash_anchor(&v.a, &mut h);
                hash_anchor(&v.b, &mut h);
                v.extend_left.hash(&mut h);
                v.extend_right.hash(&mut h);
            }
            AnnotationPrimitive::Rectangle(v) => {
                2u8.hash(&mut h);
                hash_anchor(&v.a, &mut h);
                hash_anchor(&v.b, &mut h);
            }
            AnnotationPrimitive::Vertical(v) => {
                3u8.hash(&mut h);
                hash_anchor(&v.anchor, &mut h);
            }
            AnnotationPrimitive::FibRetracement(v) => {
                4u8.hash(&mut h);
                hash_anchor(&v.a, &mut h);
                hash_anchor(&v.b, &mut h);
                for r in &v.levels {
                    r.to_bits().hash(&mut h);
                }
                v.extend_right.hash(&mut h);
            }
            AnnotationPrimitive::Text(v) => {
                5u8.hash(&mut h);
                hash_anchor(&v.anchor, &mut h);
            }
            AnnotationPrimitive::Position(v) => {
                6u8.hash(&mut h);
                v.side.hash(&mut h);
                hash_anchor(&v.entry, &mut h);
                hash_anchor(&v.end, &mut h);
                v.stop.to_bits().hash(&mut h);
                v.target.to_bits().hash(&mut h);
            }
            AnnotationPrimitive::Drawing(v) => {
                7u8.hash(&mut h);
                v.tool.hash(&mut h);
                for point in &v.points {
                    hash_anchor(point, &mut h);
                }
                for r in &v.levels {
                    r.to_bits().hash(&mut h);
                }
            }
        }

        // Style — every field affects pixels. f32 via to_bits.
        self.style.color.hash(&mut h);
        self.style.width.to_bits().hash(&mut h);
        self.style.line_style.hash(&mut h);
        self.style.opacity.to_bits().hash(&mut h);
        self.style.text.hash(&mut h);

        self.label.hash(&mut h);
        self.visible.hash(&mut h);
        self.z_index.hash(&mut h);

        h.finish()
    }

    /// Capture the full prior annotation for inverse synthesis (`Delete` revives
    /// it via `AddAnnotation`; `UpdateAnnotation` restores touched fields via an
    /// inverse [`AnnotationPatch`](super::patch::AnnotationPatch)). The
    /// data-bearing [`AnnotationSnapshot`] carries the whole annotation (a leaf
    /// value type with no runtime handle), unlike the data-only
    /// indicator-binding snapshot.
    fn snapshot(&self) -> ChartObjectSnapshot {
        ChartObjectSnapshot {
            id: self.id,
            source: self.source.clone(),
            z_index: self.z_index,
            visible: self.visible,
            locked: self.locked,
            aabb: self.aabb(),
            kind_payload: ChartObjectSnapshotPayload::Annotation(Box::new(AnnotationSnapshot {
                annotation: self.clone(),
            })),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annotation::test_support::{test_scope, test_source, test_style, tp};

    // ---- aabb correctness (incl ±INF) -------------------------------------

    #[test]
    fn horizontal_aabb_is_infinite_time_point_price() {
        let ann = Annotation::horizontal(42.0, test_style(), test_scope(), test_source());
        let bb = ann.aabb();
        assert_eq!(bb.time_min, f64::NEG_INFINITY);
        assert_eq!(bb.time_max, f64::INFINITY);
        assert_eq!(bb.price_min, 42.0);
        assert_eq!(bb.price_max, 42.0);
    }

    #[test]
    fn trendline_aabb_bare_is_endpoint_bounds() {
        let ann = Annotation::trendline(
            tp(10.0, 5.0),
            tp(90.0, 25.0),
            false,
            false,
            test_style(),
            test_scope(),
            test_source(),
        );
        let bb = ann.aabb();
        assert_eq!(bb.time_min, 10.0);
        assert_eq!(bb.time_max, 90.0);
        assert_eq!(bb.price_min, 5.0);
        assert_eq!(bb.price_max, 25.0);
    }

    #[test]
    fn trendline_aabb_extended_is_infinite_time() {
        let ann = Annotation::trendline(
            tp(10.0, 5.0),
            tp(90.0, 25.0),
            false,
            true,
            test_style(),
            test_scope(),
            test_source(),
        );
        let bb = ann.aabb();
        assert_eq!(bb.time_min, f64::NEG_INFINITY);
        assert_eq!(bb.time_max, f64::INFINITY);
        // Price stays endpoint-bounded.
        assert_eq!(bb.price_min, 5.0);
        assert_eq!(bb.price_max, 25.0);
    }

    #[test]
    fn rectangle_aabb_is_corner_bounds() {
        let ann = Annotation::rectangle(
            tp(90.0, 5.0),
            tp(10.0, 25.0),
            test_style(),
            test_scope(),
            test_source(),
        );
        let bb = ann.aabb();
        assert_eq!(bb.time_min, 10.0);
        assert_eq!(bb.time_max, 90.0);
        assert_eq!(bb.price_min, 5.0);
        assert_eq!(bb.price_max, 25.0);
    }

    // ---- translate shifts ALL anchors -------------------------------------

    #[test]
    fn translate_shifts_all_anchors() {
        let d = AnchorDelta {
            d_time_secs: 100.0,
            d_price: -5.0,
        };
        let mut t = Annotation::trendline(
            tp(0.0, 10.0),
            tp(60.0, 20.0),
            false,
            false,
            test_style(),
            test_scope(),
            test_source(),
        );
        t.translate(d);
        if let AnnotationPrimitive::Trendline(tv) = &t.primitive {
            assert_eq!(time_price(&tv.a), (100.0, 5.0));
            assert_eq!(time_price(&tv.b), (160.0, 15.0));
        } else {
            panic!("not trendline");
        }

        // Horizontal: price-only anchor shifts price only (time ignored).
        let mut h = Annotation::horizontal(30.0, test_style(), test_scope(), test_source());
        h.translate(d);
        if let AnnotationPrimitive::Horizontal(hv) = &h.primitive {
            assert_eq!(price_of(&hv.anchor), 25.0);
        } else {
            panic!("not horizontal");
        }
    }

    // ---- clone_with mints a new id, copies everything else ----------------

    #[test]
    fn clone_with_replaces_id_only() {
        let h = Annotation::horizontal(100.0, test_style(), test_scope(), test_source());
        let new_id = ObjectId::new();
        let cloned = h.clone_with(new_id);
        assert_eq!(cloned.id(), new_id);
        assert_ne!(cloned.id(), h.id());
        // Downcast to confirm the primitive copied.
        let mut boxed = cloned;
        let any = boxed.as_any_mut();
        let ann = any.downcast_mut::<Annotation>().expect("is Annotation");
        assert_eq!(ann.primitive, h.primitive);
        assert_eq!(ann.style, h.style);
    }

    // ---- snapshot carries full prior state --------------------------------

    #[test]
    fn annotation_snapshot_carries_full_prior_state() {
        let mut h = Annotation::horizontal(100.0, test_style(), test_scope(), test_source());
        h.label = Some("support".to_string());
        h.z_index = 4;
        h.locked = true;
        let snap = h.snapshot();
        // Outer-field mirror.
        assert_eq!(snap.id, h.id);
        assert_eq!(snap.z_index, 4);
        assert!(snap.locked);
        assert!(snap.visible);
        // Payload carries the full annotation verbatim.
        match &snap.kind_payload {
            ChartObjectSnapshotPayload::Annotation(ann) => {
                assert_eq!(ann.annotation, h);
            }
            ChartObjectSnapshotPayload::Indicator(_) => {
                panic!("annotation produced an Indicator payload")
            }
        }
    }
}
