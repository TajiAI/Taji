//! Selection-slice resolution coverage.
//!
//! A per-pane selection slice (len 0/1) resolves `selection: Option<ObjectId>`
//! against the pane's `AnnotationSet`, gated by the shared
//! `annotation_shows_on_pane` predicate. The predicate is the unit under test
//! here; a small slice-builder resolution (id → set lookup → downcast → predicate) covers the
//! end-to-end resolution including the `unknown id → empty` path that the
//! predicate alone can't express.
//!
//! Assertions:
//!   - a `Pane{P2}` selection resolves EMPTY for P1 (scope exclusion);
//!   - a `Desk`-scoped selection resolves to the object on any pane;
//!   - an `ObjectId` absent from the set resolves EMPTY (no panic);
//!   - an invisible annotation resolves EMPTY even when selected.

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
fn pane2_selection_excluded_from_pane1() {
    let (set, _tid, p2id, _hid) = seed();
    assert_eq!(
        resolve_len(&set, Some(p2id), P1),
        0,
        "a Pane{{P2}} selection must not draw handles on P1"
    );
    // Sanity: it DOES resolve on its own pane.
    assert_eq!(resolve_len(&set, Some(p2id), P2), 1);
}

#[test]
fn desk_scoped_selection_resolves_on_any_pane() {
    let (set, tid, _p2id, _hid) = seed();
    assert_eq!(resolve_len(&set, Some(tid), P1), 1);
    assert_eq!(resolve_len(&set, Some(tid), P2), 1);
}

#[test]
fn unknown_id_resolves_empty() {
    let (set, _tid, _p2id, _hid) = seed();
    let ghost = ObjectId::new();
    assert_eq!(
        resolve_len(&set, Some(ghost), P1),
        0,
        "a selection id absent from the set resolves to an empty slice (no panic)"
    );
    // And no-selection is trivially empty.
    assert_eq!(resolve_len(&set, None, P1), 0);
}

#[test]
fn invisible_selection_resolves_empty() {
    let (set, _tid, _p2id, hid) = seed();
    assert_eq!(
        resolve_len(&set, Some(hid), P1),
        0,
        "an invisible annotation must not draw handles even when selected"
    );
}
