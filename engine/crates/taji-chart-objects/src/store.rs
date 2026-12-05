//! `AnnotationSet` + `AnnotationStore` — per-symbol storage and the agent read
//! model.
//!
//! [`AnnotationSet`] pairs an item ([`Subject`]) with its [`ChartObjectState`] (the
//! objects map + spatial index + undo log) — one set per `(desk, symbol)`.
//! Mutations flow through [`ChartCommand::apply`](crate::command::ChartCommand)
//! targeting `set.state` exactly like any other `ChartObjectState`; this module
//! adds only the READ side.
//!
//! [`AnnotationStore`] is a borrow-facade over one `AnnotationSet` that projects
//! its annotations into compact, structured [`AnnotationRecord`]s. The records
//! are **prose-free**: the agent reads geometry + provenance and
//! interprets the chart itself, so there is no human-language `summary` field
//! anywhere — a summary would be a stale, redundant, lossy duplicate of the
//! structured fields. The scene-dump and the agent tools consume
//! this facade.

use taji_brokerage::Subject;

use crate::annotation::{Annotation, AnnotationScope};
use crate::geometry::ChartObjectState;
use crate::id::ObjectId;
use crate::source::ObjectOwner;

/// Per-item annotation storage: a [`Subject`] + its [`ChartObjectState`]
/// (objects + spatial index + undo log). One set per `(desk, symbol)`.
///
/// The `state` is mutated through the normal [`ChartCommand`](crate::command::ChartCommand)
/// `apply` path; this wrapper just binds it to the symbol it belongs to so the
/// owning desk can keep one set per instrument.
#[derive(Debug)]
pub struct AnnotationSet {
    /// The instrument this set's annotations are anchored to.
    pub symbol: Subject,
    /// The object map + spatial index + undo log for this symbol's annotations.
    pub state: ChartObjectState,
}

#[allow(clippy::new_without_default)]
impl AnnotationSet {
    /// Construct an empty set for `symbol` (empty object map, spatial index, and
    /// undo log). `Default` is deliberately not derived — a set is meaningless
    /// without a symbol (mirrors [`ChartObjectState`]'s no-`Default` discipline).
    #[must_use]
    pub fn new(symbol: Subject) -> Self {
        Self {
            symbol,
            state: ChartObjectState::new(),
        }
    }
}

/// Compact, structured record for the agent read model — **no prose summary**
/// (the agent reads geometry + provenance and interprets itself).
///
/// Carries only the fields an agent (or the scene dump) needs to enumerate and filter
/// annotations: identity, primitive kind, label, scope, provenance owner, and
/// the two render/manipulation gates. The full geometry lives on the
/// [`Annotation`] itself — fetch it via [`AnnotationStore::get`] when needed.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AnnotationRecord {
    /// The annotation's globally-unique identity.
    pub id: ObjectId,
    /// Primitive kind string (`"horizontal"` / `"trendline"` / `"rectangle"`),
    /// from [`Annotation::kind`].
    pub kind: &'static str,
    /// Optional caption.
    pub label: Option<String>,
    /// Visibility / sharing scope.
    pub scope: AnnotationScope,
    /// Provenance owner (`User` / `Agent` / `Builtin`) — the `owner` field of
    /// the annotation's [`ChartObjectSource`](crate::source::ChartObjectSource).
    pub source: ObjectOwner,
    /// Legend eye-toggle / render gate.
    pub visible: bool,
    /// Manipulation guard.
    pub locked: bool,
}

/// Read-only query filter for [`AnnotationStore::list`]. A `None` field is **no
/// constraint** on that axis; a `Some(_)` field requires an exact match.
/// `Default` (all `None`) lists every annotation.
#[derive(Clone, Debug, Default)]
pub struct AnnotationFilter {
    /// Constrain to a single [`AnnotationScope`], or `None` for any scope.
    pub scope: Option<AnnotationScope>,
    /// Constrain to a single provenance owner, or `None` for any owner.
    pub source: Option<ObjectOwner>,
}

/// Borrow-facade for reading annotations out of one [`AnnotationSet`] as
/// structured [`AnnotationRecord`]s — the agent read model entry point (the scene
/// dump and the agent tools consume it).
///
/// Holds a shared borrow of the set, so it never mutates: queries are
/// side-effect-free and the set can be queried freely while immutably borrowed.
pub struct AnnotationStore<'a> {
    set: &'a AnnotationSet,
}

impl<'a> AnnotationStore<'a> {
    /// Wrap a shared borrow of `set` for querying.
    #[must_use]
    pub fn new(set: &'a AnnotationSet) -> Self {
        Self { set }
    }

    /// Structured records for every [`Annotation`] in the set matching `filter`.
    ///
    /// Iterates the object map, downcasts each `&dyn ChartObject` to
    /// `&Annotation` (skipping any non-annotation object — e.g. a co-resident
    /// [`IndicatorBinding`](crate::object::ChartObject) should a set ever hold
    /// one), then applies the scope + source constraints. Both
    /// [`AnnotationScope`] and [`ObjectOwner`] are `Copy` + `PartialEq`, so the
    /// `==` match is a cheap value comparison.
    ///
    /// Order is unspecified (the underlying `HashMap` iteration order); callers
    /// that need a stable order sort the result. The scene dump sorts for deterministic
    /// dumps.
    #[must_use]
    pub fn list(&self, filter: &AnnotationFilter) -> Vec<AnnotationRecord> {
        self.set
            .state
            .objects
            .values()
            .filter_map(|obj| obj.as_any().downcast_ref::<Annotation>())
            .filter(|ann| filter.scope.is_none_or(|s| s == ann.scope))
            .filter(|ann| filter.source.is_none_or(|o| o == ann.source.owner))
            .map(|ann| AnnotationRecord {
                id: ann.id,
                kind: ann.kind(),
                label: ann.label.clone(),
                scope: ann.scope,
                source: ann.source.owner,
                visible: ann.visible,
                locked: ann.locked,
            })
            .collect()
    }

    /// The full [`Annotation`] for `id`, or `None` if `id` is unknown OR resolves
    /// to a non-annotation object (the downcast fails). Returns the live
    /// `Annotation` (with full geometry), unlike [`list`](Self::list)'s record.
    #[must_use]
    pub fn get(&self, id: ObjectId) -> Option<&Annotation> {
        self.set
            .state
            .objects
            .get(&id)?
            .as_any()
            .downcast_ref::<Annotation>()
    }

    /// Every full [`Annotation`] in the set — the borrow-iteration sibling of
    /// [`get`](Self::get) (which needs an id) and [`list`](Self::list) (which
    /// projects to the lossy [`AnnotationRecord`] facade, not the full geometry).
    ///
    /// Added additively for the persistence capture path
    /// (`taji_pane_layout::persist::capture`): a desk snapshot
    /// must serialize the FULL `Annotation` per symbol (the `Annotation` derives
    /// serde and is the persisted leaf),
    /// and neither `list` (records only) nor `get` (one id) iterates full
    /// annotations. Iterates the object map, downcasting each `&dyn ChartObject`
    /// to `&Annotation` and skipping any non-annotation object (an indicator
    /// binding, should a set ever co-reside one) — the same downcast `list`
    /// performs.
    ///
    /// Order is unspecified (the underlying `HashMap` iteration order); callers
    /// that need a stable order sort the result by [`Annotation::id`] (the
    /// persistence capture path sorts for deterministic golden fixtures).
    #[must_use]
    pub fn annotations(&self) -> Vec<&Annotation> {
        self.set
            .state
            .objects
            .values()
            .filter_map(|obj| obj.as_any().downcast_ref::<Annotation>())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annotation::LineStyle;
    use crate::annotation::{Anchor, AnnotationPrimitive, AnnotationStyle};
    use crate::command::ChartCommand;
    use crate::source::{ChartObjectSource, DeskId};
    use uuid::Uuid;

    fn mk_source(owner: ObjectOwner) -> ChartObjectSource {
        ChartObjectSource {
            owner,
            desk_id: DeskId(Uuid::now_v7()),
            model: None,
            turn_id: None,
        }
    }

    fn mk_style() -> AnnotationStyle {
        AnnotationStyle {
            color: 0xFF_FF_FF_FF,
            width: 2.0,
            line_style: LineStyle::Solid,
            opacity: 1.0,
            text: None,
        }
    }

    /// Seed `annotation` into `set` through the real command apply path (the
    /// same route production mutations take), asserting the apply succeeds.
    fn seed(set: &mut AnnotationSet, annotation: Annotation) -> ObjectId {
        let id = annotation.id;
        ChartCommand::AddAnnotation { annotation }
            .apply(&mut set.state, None)
            .expect("AddAnnotation apply succeeds on a fresh id");
        id
    }

    #[test]
    fn new_holds_its_item_and_starts_empty() {
        let set = AnnotationSet::new("equity:aapl".parse().unwrap());
        assert_eq!(set.symbol.to_string(), "equity:AAPL");
        assert!(set.state.objects.is_empty());
        assert!(
            AnnotationStore::new(&set)
                .list(&AnnotationFilter::default())
                .is_empty()
        );
    }

    #[test]
    fn empty_set_lists_empty() {
        let set = AnnotationSet::new("equity:msft".parse().unwrap());
        let store = AnnotationStore::new(&set);
        assert!(store.list(&AnnotationFilter::default()).is_empty());
    }

    #[test]
    fn list_returns_record_with_all_fields() {
        let mut set = AnnotationSet::new("equity:aapl".parse().unwrap());
        let mut ann = Annotation::horizontal(
            100.0,
            mk_style(),
            AnnotationScope::Desk,
            mk_source(ObjectOwner::Agent),
        );
        ann.label = Some("support".to_string());
        let id = seed(&mut set, ann);

        let store = AnnotationStore::new(&set);
        let records = store.list(&AnnotationFilter::default());
        assert_eq!(records.len(), 1);
        let r = &records[0];
        assert_eq!(r.id, id);
        assert_eq!(r.kind, "horizontal");
        assert_eq!(r.label.as_deref(), Some("support"));
        assert_eq!(r.scope, AnnotationScope::Desk);
        assert_eq!(r.source, ObjectOwner::Agent);
        assert!(r.visible);
        assert!(!r.locked);
    }

    #[test]
    fn scope_filter_excludes_non_matching() {
        let mut set = AnnotationSet::new("equity:aapl".parse().unwrap());
        let desk_id = seed(
            &mut set,
            Annotation::horizontal(
                100.0,
                mk_style(),
                AnnotationScope::Desk,
                mk_source(ObjectOwner::User),
            ),
        );
        let _pane_id = seed(
            &mut set,
            Annotation::horizontal(
                200.0,
                mk_style(),
                AnnotationScope::Pane { pane_id: 7 },
                mk_source(ObjectOwner::User),
            ),
        );

        let store = AnnotationStore::new(&set);
        let filter = AnnotationFilter {
            scope: Some(AnnotationScope::Desk),
            source: None,
        };
        let records = store.list(&filter);
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].id, desk_id);
        assert_eq!(records[0].scope, AnnotationScope::Desk);
    }

    #[test]
    fn source_filter_excludes_non_matching() {
        let mut set = AnnotationSet::new("equity:aapl".parse().unwrap());
        let _user_id = seed(
            &mut set,
            Annotation::horizontal(
                100.0,
                mk_style(),
                AnnotationScope::Desk,
                mk_source(ObjectOwner::User),
            ),
        );
        let agent_id = seed(
            &mut set,
            Annotation::horizontal(
                200.0,
                mk_style(),
                AnnotationScope::Desk,
                mk_source(ObjectOwner::Agent),
            ),
        );

        let store = AnnotationStore::new(&set);
        let filter = AnnotationFilter {
            scope: None,
            source: Some(ObjectOwner::Agent),
        };
        let records = store.list(&filter);
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].id, agent_id);
        assert_eq!(records[0].source, ObjectOwner::Agent);
    }

    #[test]
    fn get_returns_full_annotation_and_none_for_unknown() {
        let mut set = AnnotationSet::new("equity:aapl".parse().unwrap());
        let mut ann = Annotation::horizontal(
            123.5,
            mk_style(),
            AnnotationScope::Desk,
            mk_source(ObjectOwner::User),
        );
        ann.label = Some("level".to_string());
        let id = seed(&mut set, ann);

        let store = AnnotationStore::new(&set);
        let got = store.get(id).expect("seeded annotation is retrievable");
        assert_eq!(got.id, id);
        assert_eq!(got.label.as_deref(), Some("level"));
        match &got.primitive {
            AnnotationPrimitive::Horizontal(h) => {
                assert_eq!(h.anchor, Anchor::PriceOnly { price: 123.5 });
            }
            other => panic!("expected horizontal primitive, got {other:?}"),
        }

        assert!(store.get(ObjectId::new()).is_none());
    }

    #[test]
    fn kind_matches_primitive() {
        let src = mk_source(ObjectOwner::User);
        let horizontal =
            Annotation::horizontal(1.0, mk_style(), AnnotationScope::Desk, src.clone());
        assert_eq!(horizontal.kind(), "horizontal");

        let trendline = Annotation::trendline(
            Anchor::TimePrice {
                time: 0.0,
                price: 1.0,
            },
            Anchor::TimePrice {
                time: 10.0,
                price: 2.0,
            },
            false,
            false,
            mk_style(),
            AnnotationScope::Desk,
            src.clone(),
        );
        assert_eq!(trendline.kind(), "trendline");

        let rectangle = Annotation::rectangle(
            Anchor::TimePrice {
                time: 0.0,
                price: 1.0,
            },
            Anchor::TimePrice {
                time: 10.0,
                price: 2.0,
            },
            mk_style(),
            AnnotationScope::Desk,
            src,
        );
        assert_eq!(rectangle.kind(), "rectangle");
    }
}
