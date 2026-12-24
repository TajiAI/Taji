//! `annotation_shows_on_pane` over a pane's selection: the selected id looked
//! up in the pane's `AnnotationSet`, then held to the predicate.

use taji_chart_objects::{
    Annotation, AnnotationScope, AnnotationSet, AnnotationStyle, ChartObject, ChartObjectSource,
    DeskId, LineStyle, ObjectId, ObjectOwner,
};
use taji_pane_layout::annotation_shows_on_pane;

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

fn ann(price: f64, scope: AnnotationScope, visible: bool) -> Annotation {
    let mut a = Annotation::horizontal(price, style(), scope, source());
    a.visible = visible;
    a
}

/// Resolve a `selection` id against `set` for `pane_id`, returning the slice
/// length (0/1): id lookup → downcast → predicate.
fn resolve_len(set: &AnnotationSet, selection: Option<ObjectId>, pane_id: u32) -> usize {
    let slice: Vec<&dyn ChartObject> = selection
        .and_then(|sel_id| {
            let obj = set.state.objects.get(&sel_id)?;
            let a = obj.as_any().downcast_ref::<Annotation>()?;
            annotation_shows_on_pane(a, pane_id).then_some(obj.as_ref() as &dyn ChartObject)
        })
        .into_iter()
        .collect();
    slice.len()
}

fn seed() -> (AnnotationSet, ObjectId, ObjectId, ObjectId) {
    let mut set = AnnotationSet::new("equity:AAPL".parse().unwrap());
    let desk = ann(100.0, AnnotationScope::Desk, true);
    let pane2 = ann(101.0, AnnotationScope::Pane { pane_id: P2 }, true);
    let hidden = ann(102.0, AnnotationScope::Desk, false);
    let (tid, p2id, hid) = (desk.id, pane2.id, hidden.id);
    set.state.add(Box::new(desk)).expect("unique id");
    set.state.add(Box::new(pane2)).expect("unique id");
    set.state.add(Box::new(hidden)).expect("unique id");
    (set, tid, p2id, hid)
}

#[test]
fn a_selection_resolves_only_to_a_held_visible_annotation_its_pane_shows() {
    let (set, desk, pane2, hidden) = seed();
    for (case, selection, pane, want) in [
        ("pane 2's, on pane 1", Some(pane2), P1, 0),
        ("pane 2's, on pane 2", Some(pane2), P2, 1),
        ("the desk's, on pane 1", Some(desk), P1, 1),
        ("the desk's, on pane 2", Some(desk), P2, 1),
        ("an id the set does not hold", Some(ObjectId::new()), P1, 0),
        ("none selected", None, P1, 0),
        ("a hidden one", Some(hidden), P1, 0),
    ] {
        assert_eq!(resolve_len(&set, selection, pane), want, "{case}");
    }
}
