//! Per-pane annotation scope-filter coverage.
//!
//! Unit-tests the pure `filter_annotations_for_pane` free fn directly: the
//! scope + visibility predicate for one chart pane.
//!
//! Fixture: ONE `AnnotationSet` (one symbol, shared by two same-symbol panes
//! P1 + P2) holding four annotations —
//!   - one `Desk`-scoped (shared across every pane in the desk),
//!   - one `Pane{P1}` (private to pane 1),
//!   - one `Pane{P2}` (private to pane 2),
//!   - one `visible = false` (`Desk`-scoped but eye-toggled off).
//!
//! Assertions:
//!   (b) P1's filtered set == {Desk, Pane{P1}};  P2's == {Desk, Pane{P2}}.
//!       Both panes include the Desk-scoped line (multi-pane sharing). The
//!       invisible one is in NEITHER.
//!   (c) scope-EXCLUSION: the `Pane{P2}` annotation never appears in P1's list
//!       (and vice-versa) — the negative guard.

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

/// IDs present in `filter_annotations_for_pane(Some(&set), pane)` — downcast
/// back to `Annotation` to read identity.
fn filtered_ids(set: &AnnotationSet, pane: u32) -> HashSet<ObjectId> {
    filter_annotations_for_pane(Some(set), pane)
        .into_iter()
        .filter_map(|o| o.as_any().downcast_ref::<Annotation>().map(|a| a.id))
        .collect()
}

/// Build the four-annotation fixture set, returning the set plus the IDs of the
/// Desk / Pane{P1} / Pane{P2} / invisible annotations.
fn fixture() -> (AnnotationSet, ObjectId, ObjectId, ObjectId, ObjectId) {
    let mut set = AnnotationSet::new("equity:AAPL".parse().unwrap());

    let desk_ann = ann(100.0, AnnotationScope::Desk, true);
    let p1_ann = ann(101.0, AnnotationScope::Pane { pane_id: P1 }, true);
    let p2_ann = ann(102.0, AnnotationScope::Pane { pane_id: P2 }, true);
    let hidden_ann = ann(103.0, AnnotationScope::Desk, false);

    let desk_id = desk_ann.id;
    let p1_id = p1_ann.id;
    let p2_id = p2_ann.id;
    let hidden_id = hidden_ann.id;

    set.state.add(Box::new(desk_ann)).unwrap();
    set.state.add(Box::new(p1_ann)).unwrap();
    set.state.add(Box::new(p2_ann)).unwrap();
    set.state.add(Box::new(hidden_ann)).unwrap();

    (set, desk_id, p1_id, p2_id, hidden_id)
}

#[test]
fn pane1_sees_desk_and_its_own_pane_scope() {
    let (set, desk_id, p1_id, p2_id, hidden_id) = fixture();
    let got = filtered_ids(&set, P1);

    assert_eq!(
        got,
        HashSet::from([desk_id, p1_id]),
        "P1 must see exactly the Desk-scoped + Pane{{P1}} annotations"
    );
    assert!(
        !got.contains(&p2_id),
        "P1 must NOT see the Pane{{P2}} annotation"
    );
    assert!(
        !got.contains(&hidden_id),
        "P1 must NOT see the invisible annotation"
    );
}

#[test]
fn pane2_sees_desk_and_its_own_pane_scope() {
    let (set, desk_id, p1_id, p2_id, hidden_id) = fixture();
    let got = filtered_ids(&set, P2);

    assert_eq!(
        got,
        HashSet::from([desk_id, p2_id]),
        "P2 must see exactly the Desk-scoped + Pane{{P2}} annotations"
    );
    assert!(
        !got.contains(&p1_id),
        "P2 must NOT see the Pane{{P1}} annotation"
    );
    assert!(
        !got.contains(&hidden_id),
        "P2 must NOT see the invisible annotation"
    );
}

#[test]
fn desk_scoped_annotation_renders_on_both_panes() {
    // Multi-pane sharing: the SAME Desk-scoped annotation is present in both
    // P1's and P2's filtered lists (this is what makes a desk-level line show
    // on every same-symbol pane).
    let (set, desk_id, ..) = fixture();
    assert!(filtered_ids(&set, P1).contains(&desk_id));
    assert!(filtered_ids(&set, P2).contains(&desk_id));
}

#[test]
fn pane_scoped_exclusion_is_symmetric() {
    // The negative guard, stated directly: a Pane{P2} annotation never leaks to
    // P1, and a Pane{P1} annotation never leaks to P2.
    let (set, _desk_id, p1_id, p2_id, _hidden) = fixture();
    assert!(
        !filtered_ids(&set, P1).contains(&p2_id),
        "Pane{{P2}} excluded from P1"
    );
    assert!(
        !filtered_ids(&set, P2).contains(&p1_id),
        "Pane{{P1}} excluded from P2"
    );
}

#[test]
fn global_scope_shows_on_every_pane() {
    // `Global` shares the same "show regardless of pane_id" branch as `Desk`.
    let mut set = AnnotationSet::new("equity:AAPL".parse().unwrap());
    let g = ann(99.0, AnnotationScope::Global, true);
    let gid = g.id;
    set.state.add(Box::new(g)).unwrap();

    assert!(filtered_ids(&set, P1).contains(&gid));
    assert!(filtered_ids(&set, P2).contains(&gid));
    // Even a pane id the fixture never named.
    assert!(filtered_ids(&set, 999).contains(&gid));
}

#[test]
fn none_set_yields_empty() {
    // Non-chart pane, or a symbol with no annotations yet → empty slice.
    assert!(filter_annotations_for_pane(None, P1).is_empty());
}
