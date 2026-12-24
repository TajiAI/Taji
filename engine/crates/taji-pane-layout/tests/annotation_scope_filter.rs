//! `filter_annotations_for_pane`: which of a symbol's annotations one chart
//! pane shows, by scope and visibility.

use std::collections::HashSet;

use taji_chart_objects::{
    Annotation, AnnotationScope, AnnotationSet, AnnotationStyle, ChartObjectSource, DeskId,
    LineStyle, ObjectId, ObjectOwner,
};
use taji_pane_layout::filter_annotations_for_pane;

const P1: u32 = 1;
const P2: u32 = 2;

fn source() -> ChartObjectSource {
    ChartObjectSource {
        owner: ObjectOwner::User,
        desk_id: DeskId::new(),
        model: None,
        turn_id: None,
    }
}

fn style() -> AnnotationStyle {
    AnnotationStyle {
        color: 0xFF_FF_FF_FF,
        width: 1.0,
        line_style: LineStyle::Solid,
        opacity: 1.0,
        text: None,
    }
}

/// A horizontal annotation at a distinct price per scope (price is irrelevant to
/// the filter; distinct values just keep the fixtures readable), with an
/// optional visibility override.
fn ann(price: f64, scope: AnnotationScope, visible: bool) -> Annotation {
    let mut a = Annotation::horizontal(price, style(), scope, source());
    a.visible = visible;
    a
}

/// The ids `filter_annotations_for_pane(set, pane)` answers.
fn filtered_ids(set: Option<&AnnotationSet>, pane: u32) -> HashSet<ObjectId> {
    filter_annotations_for_pane(set, pane)
        .into_iter()
        .map(|o| o.as_any().downcast_ref::<Annotation>().unwrap().id)
        .collect()
}

/// One set of a Desk, a Pane{P1}, a Pane{P2} and an invisible Desk annotation;
/// the ids of the first three.
fn fixture() -> (AnnotationSet, ObjectId, ObjectId, ObjectId) {
    let mut set = AnnotationSet::new("equity:AAPL".parse().unwrap());

    let desk_ann = ann(100.0, AnnotationScope::Desk, true);
    let p1_ann = ann(101.0, AnnotationScope::Pane { pane_id: P1 }, true);
    let p2_ann = ann(102.0, AnnotationScope::Pane { pane_id: P2 }, true);
    let hidden_ann = ann(103.0, AnnotationScope::Desk, false);

    let desk_id = desk_ann.id;
    let p1_id = p1_ann.id;
    let p2_id = p2_ann.id;

    set.state.add(Box::new(desk_ann)).unwrap();
    set.state.add(Box::new(p1_ann)).unwrap();
    set.state.add(Box::new(p2_ann)).unwrap();
    set.state.add(Box::new(hidden_ann)).unwrap();

    (set, desk_id, p1_id, p2_id)
}

#[test]
fn a_pane_shows_what_is_scoped_to_it_its_desk_or_everywhere_and_nothing_hidden() {
    let (set, desk_id, p1_id, p2_id) = fixture();
    let everywhere = ann(99.0, AnnotationScope::Global, true);
    let global_id = everywhere.id;
    let mut global = AnnotationSet::new("equity:AAPL".parse().unwrap());
    global.state.add(Box::new(everywhere)).unwrap();

    for (case, set, pane, want) in [
        ("pane 1", Some(&set), P1, HashSet::from([desk_id, p1_id])),
        ("pane 2", Some(&set), P2, HashSet::from([desk_id, p2_id])),
        (
            "global, on pane 1",
            Some(&global),
            P1,
            HashSet::from([global_id]),
        ),
        (
            "global, on pane 2",
            Some(&global),
            P2,
            HashSet::from([global_id]),
        ),
        (
            "global, on a pane no annotation names",
            Some(&global),
            999,
            HashSet::from([global_id]),
        ),
        ("no set", None, P1, HashSet::new()),
    ] {
        assert_eq!(filtered_ids(set, pane), want, "{case}");
    }
}
