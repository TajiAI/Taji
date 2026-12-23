//! `PaneLayout`, `Desk` and `Desks` over the split tree: placing, moving,
//! closing, the popup, focus, pixels, and which chart a pane-less verb means.

use std::sync::{Arc, Mutex};

use taji_chart::{
    ChartBinding, ChartEngine, ChartPane, DirtyReasons, Pane, PaneEvent, PaneId, Rect,
};
use taji_pane_layout::tree::{self, Dir, Node, Position, Preset, Tree, TreeError};
use taji_pane_layout::{
    Desk, DeskLayout, Desks, KindPane, PaneKindRecord, PaneLayout, PaneLayoutError,
};
use taji_types::Timeframe;

/// Records every `Resize` it is sent.
struct Stub {
    id: PaneId,
    resizes: Arc<Mutex<Vec<(PaneId, Rect)>>>,
}

impl Pane for Stub {
    fn id(&self) -> PaneId {
        self.id
    }
    fn version(&self) -> u64 {
        1
    }
    fn subscribes_to(&self, event: &PaneEvent) -> bool {
        matches!(event, PaneEvent::Resize(_))
    }
    fn handle_event(&mut self, event: &PaneEvent) -> DirtyReasons {
        if let PaneEvent::Resize(rect) = event {
            self.resizes.lock().unwrap().push((self.id, *rect));
        }
        DirtyReasons::empty()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

fn stub(id: PaneId) -> Box<dyn Pane> {
    Box::new(Stub {
        id,
        resizes: Arc::default(),
    })
}

fn kind(kind: PaneKindRecord) -> impl FnOnce(PaneId) -> Box<dyn Pane> {
    move |id| {
        Box::new(KindPane {
            id,
            kind,
            props: serde_json::Value::Null,
            unread: None,
        })
    }
}

fn item(symbol: &str) -> taji_brokerage::Subject {
    format!("equity:{symbol}").parse().unwrap()
}

fn chart(symbol: &'static str, tf: Timeframe) -> impl Fn(PaneId) -> Box<dyn Pane> {
    move |id| {
        let binding = ChartBinding::new(item(symbol), tf);
        let mut pane = ChartPane::new(id, ChartEngine::new(800.0, 600.0), binding.clone());
        pane.set_binding(binding);
        Box::new(pane)
    }
}

fn aapl(id: PaneId) -> Box<dyn Pane> {
    chart("AAPL", Timeframe::FiveMinute)(id)
}

fn counter(from: u32) -> impl FnMut() -> u32 {
    let mut next = from;
    move || {
        next += 1;
        next
    }
}

/// Panes `ids` laid out by `preset`, split ids from 100.
fn laid(preset: Preset, ids: &[PaneId], make: impl Fn(PaneId) -> Box<dyn Pane>) -> PaneLayout {
    let mut layout = PaneLayout::create();
    for &id in ids {
        layout.insert_pane_with(id, &make);
    }
    layout
        .set_workspace_layout(tree::preset(preset, ids, counter(99)))
        .unwrap();
    layout
}

fn line_rect(layout: &PaneLayout, pane: PaneId) -> tree::Rect {
    tree::rects(layout.tree().unwrap()).panes[&pane]
}

// ── Placing ─────────────────────────────────────────────────────────

#[test]
fn the_first_pane_of_an_empty_canvas_is_its_root_and_focused() {
    let mut layout = PaneLayout::create();
    assert_eq!(layout.active_pane(), None);
    layout
        .add_pane(
            1,
            &PaneKindRecord::Notes,
            None,
            Position::Right,
            counter(9),
            stub,
        )
        .unwrap();
    assert_eq!(layout.tree(), Some(&Tree::single(1)));
    assert_eq!(layout.active_pane(), Some(1));
}

#[test]
fn a_side_halves_the_anchor_and_a_tab_joins_its_stack() {
    let mut layout = laid(Preset::TwoCol, &[1, 2], stub);
    layout
        .add_pane(
            3,
            &PaneKindRecord::Notes,
            Some(1),
            Position::Below,
            counter(9),
            stub,
        )
        .unwrap();
    assert_eq!(
        line_rect(&layout, 1),
        tree::Rect {
            x: 0,
            y: 0,
            w: 12,
            h: 12
        }
    );
    assert_eq!(
        line_rect(&layout, 3),
        tree::Rect {
            x: 0,
            y: 12,
            w: 12,
            h: 12
        }
    );
    assert_eq!(layout.active_pane(), Some(3));

    layout
        .add_pane(
            4,
            &PaneKindRecord::Notes,
            Some(2),
            Position::Tab,
            counter(19),
            stub,
        )
        .unwrap();
    let tree = layout.tree().unwrap();
    assert_eq!(tree.stack(2), Some((&[2, 4][..], 4)));
    assert_eq!(layout.pane_ids(), vec![1, 3, 2, 4]);
}

#[test]
fn no_room_builds_nothing() {
    let mut layout = laid(Preset::Single, &[1], stub);
    let mut mint = counter(9);
    let mut next = 2;
    // 24 → 12 → 6 → 3 lines: the third halving leaves 3, the fourth refuses.
    for _ in 0..3 {
        layout
            .add_pane(
                next,
                &PaneKindRecord::Notes,
                Some(1),
                Position::Right,
                &mut mint,
                stub,
            )
            .unwrap();
        next += 1;
    }
    let before = layout.tree().cloned();
    let err = layout
        .add_pane(
            next,
            &PaneKindRecord::Notes,
            Some(1),
            Position::Right,
            &mut mint,
            stub,
        )
        .unwrap_err();
    assert!(matches!(err, PaneLayoutError::Tree(TreeError::NoRoom)));
    assert_eq!(layout.tree().cloned(), before);
    assert!(
        layout.pane(next).is_none(),
        "a refused pane is never inserted"
    );
}

#[test]
fn an_unknown_pane_in_a_layout_is_refused() {
    let mut layout = PaneLayout::create();
    layout.insert_pane_with(1, stub);
    let err = layout
        .set_workspace_layout(tree::preset(Preset::TwoCol, &[1, 2], counter(9)))
        .unwrap_err();
    assert!(matches!(
        err,
        PaneLayoutError::LayoutReferencesUnknownPane(2)
    ));
}

// ── set_layout ──────────────────────────────────────────────────────

#[test]
fn a_preset_keeps_the_panes_in_slot_order_and_builds_the_rest() {
    let mut layout = laid(Preset::TwoCol, &[1, 2], stub);
    layout.set_active_pane(2).unwrap();
    layout
        .set_preset(Preset::QuadGrid, counter(9), stub)
        .unwrap();
    assert_eq!(layout.pane_ids(), vec![1, 2, 10, 11]);
    assert!(layout.pane(10).is_some() && layout.pane(11).is_some());
    assert_eq!(layout.active_pane(), Some(2), "focus stays");
    assert_eq!(
        line_rect(&layout, 11),
        tree::Rect {
            x: 12,
            y: 12,
            w: 12,
            h: 12
        }
    );

    let err = layout
        .set_preset(Preset::Single, counter(19), stub)
        .unwrap_err();
    assert!(matches!(
        err,
        PaneLayoutError::Tree(TreeError::TooMany { panes: 4, slots: 1 })
    ));
}

#[test]
fn every_agent_preset_maps_to_its_tree_preset() {
    use taji_chart_objects::AgentLayoutPreset as A;
    for (agent, preset) in [
        (A::Single, Preset::Single),
        (A::TwoCol, Preset::TwoCol),
        (A::TwoRow, Preset::TwoRow),
        (A::ThreeCol, Preset::ThreeCol),
        (A::LeftMajorRightStacked, Preset::LeftMajorRightStacked),
        (A::QuadGrid, Preset::QuadGrid),
    ] {
        assert_eq!(Preset::from(agent), preset);
        assert_eq!(agent.pane_count(), preset.slots());
    }
}

// ── Moving ──────────────────────────────────────────────────────────

#[test]
fn a_move_onto_its_own_stack_or_beside_itself_alone_changes_nothing() {
    let mut layout = laid(Preset::TwoCol, &[1, 2], stub);
    let before = layout.tree().cloned();
    layout
        .move_pane(1, Some(1), Position::Tab, counter(9))
        .unwrap();
    layout
        .move_pane(1, Some(1), Position::Left, counter(9))
        .unwrap();
    assert_eq!(layout.tree().cloned(), before);
}

#[test]
fn a_tab_beside_itself_splits_out_of_its_stack() {
    let mut layout = laid(Preset::Single, &[1], stub);
    layout
        .add_pane(
            2,
            &PaneKindRecord::Notes,
            Some(1),
            Position::Tab,
            counter(9),
            stub,
        )
        .unwrap();
    layout
        .move_pane(2, Some(2), Position::Right, counter(9))
        .unwrap();
    assert_eq!(
        line_rect(&layout, 1),
        tree::Rect {
            x: 0,
            y: 0,
            w: 12,
            h: 24
        }
    );
    assert_eq!(
        line_rect(&layout, 2),
        tree::Rect {
            x: 12,
            y: 0,
            w: 12,
            h: 24
        }
    );
}

#[test]
fn a_moved_pane_leaves_its_stack_collapsed_and_lands_beside_the_anchor() {
    let mut layout = laid(Preset::ThreeCol, &[1, 2, 3], stub);
    layout
        .move_pane(3, Some(1), Position::Below, counter(9))
        .unwrap();
    // 3's column is gone; 2 takes its line, 1 halves for 3.
    assert_eq!(
        line_rect(&layout, 2),
        tree::Rect {
            x: 8,
            y: 0,
            w: 16,
            h: 24
        }
    );
    assert_eq!(
        line_rect(&layout, 1),
        tree::Rect {
            x: 0,
            y: 0,
            w: 8,
            h: 12
        }
    );
    assert_eq!(
        line_rect(&layout, 3),
        tree::Rect {
            x: 0,
            y: 12,
            w: 8,
            h: 12
        }
    );
}

#[test]
fn the_popup_moves_into_the_tree() {
    let mut layout = laid(Preset::Single, &[1], stub);
    let popup = layout
        .popup_pane(&PaneKindRecord::Watchlist, || {
            (2, kind(PaneKindRecord::Watchlist)(2))
        })
        .unwrap();
    layout
        .move_pane(popup, None, Position::Right, counter(9))
        .unwrap();
    assert_eq!(layout.popup(), None);
    assert_eq!(layout.pane_ids(), vec![1, 2]);
}

#[test]
fn a_resize_moves_its_line_clamped() {
    let mut layout = laid(Preset::TwoCol, &[1, 2], stub);
    layout.resize(100, 23).unwrap();
    assert_eq!(line_rect(&layout, 2).w, tree::MIN);
    assert!(matches!(
        layout.resize(7, 10),
        Err(PaneLayoutError::Tree(TreeError::UnknownSplit(7)))
    ));
}

// ── Focus and pixels ────────────────────────────────────────────────

#[test]
fn focus_makes_a_pane_its_stacks_active_tab() {
    let mut layout = laid(Preset::Single, &[1], stub);
    layout
        .add_pane(
            2,
            &PaneKindRecord::Notes,
            Some(1),
            Position::Tab,
            counter(9),
            stub,
        )
        .unwrap();
    layout.set_active_pane(1).unwrap();
    assert_eq!(layout.tree().unwrap().stack(2), Some((&[1, 2][..], 1)));
    assert!(matches!(
        layout.set_active_pane(9),
        Err(PaneLayoutError::Tree(TreeError::UnknownPane(9)))
    ));
}

#[test]
fn each_pane_is_sized_to_its_share_of_the_window_and_hit_only_when_drawn() {
    let resizes = Arc::new(Mutex::new(Vec::new()));
    let make = |id| -> Box<dyn Pane> {
        Box::new(Stub {
            id,
            resizes: resizes.clone(),
        })
    };
    let mut layout = laid(Preset::LeftMajorRightStacked, &[1, 2, 3], make);
    assert_eq!(layout.pane_id_at_position(10.0, 10.0), None, "unsized");
    layout.on_window_resized(Rect::new(0.0, 0.0, 1200.0, 720.0));
    let mut sent = resizes.lock().unwrap().clone();
    sent.sort_by_key(|(id, _)| *id);
    assert_eq!(
        sent,
        vec![
            (1, Rect::new(0.0, 0.0, 800.0, 720.0)),
            (2, Rect::new(800.0, 0.0, 400.0, 360.0)),
            (3, Rect::new(800.0, 360.0, 400.0, 360.0)),
        ]
    );
    assert_eq!(layout.pane_id_at_position(900.0, 500.0), Some(3));

    resizes.lock().unwrap().clear();
    layout.on_window_resized(Rect::new(0.0, 0.0, 1200.0, 720.0));
    assert!(
        resizes.lock().unwrap().is_empty(),
        "unchanged bounds send nothing"
    );

    layout
        .add_pane(
            4,
            &PaneKindRecord::Notes,
            Some(3),
            Position::Tab,
            counter(9),
            make,
        )
        .unwrap();
    assert_eq!(layout.pane_id_at_position(900.0, 500.0), Some(4));
    layout.set_active_pane(3).unwrap();
    assert_eq!(layout.pane_id_at_position(900.0, 500.0), Some(3));
}

#[test]
fn a_kind_spans_its_least_size_in_lines() {
    assert_eq!(PaneKindRecord::Chart.least(), (6, 6));
    assert_eq!(PaneKindRecord::Ladder.least(), (5, 7));
    assert_eq!(PaneKindRecord::Book.least(), (7, 4));
    assert_eq!(PaneKindRecord::Chain.least(), (9, 7));
    assert_eq!(PaneKindRecord::Notes.least(), (tree::MIN, tree::MIN));
    assert_eq!(
        PaneKindRecord::Plugin("solo.hello".into()).least(),
        (tree::MIN, tree::MIN)
    );
}

#[test]
fn an_add_with_no_room_beside_the_focused_pane_takes_the_largest_stack_with_room() {
    let mut layout = laid(Preset::Single, &[1], aapl);
    let chain = &PaneKindRecord::Chain;
    layout
        .add_pane(
            2,
            chain,
            None,
            Position::Right,
            counter(9),
            kind(chain.clone()),
        )
        .unwrap();
    assert!(matches!(
        layout.add_pane(
            3,
            chain,
            Some(2),
            Position::Right,
            counter(19),
            kind(chain.clone())
        ),
        Err(PaneLayoutError::Tree(TreeError::NoRoom))
    ));
    layout
        .add_pane(
            3,
            chain,
            None,
            Position::Right,
            counter(19),
            kind(chain.clone()),
        )
        .unwrap();
    assert_eq!(
        (line_rect(&layout, 1), line_rect(&layout, 3)),
        (
            tree::Rect {
                x: 0,
                y: 0,
                w: 12,
                h: 12
            },
            tree::Rect {
                x: 0,
                y: 12,
                w: 12,
                h: 12
            }
        ),
        "below the chart: a chain spans 9 lines across, the chart 6"
    );
}

#[test]
fn a_resize_holds_each_side_to_its_kinds_least_size() {
    let make = |id| {
        if id == 1 {
            aapl(id)
        } else {
            kind(PaneKindRecord::Book)(id)
        }
    };
    let mut layout = laid(Preset::TwoCol, &[1, 2], make);
    layout.resize(100, 2).unwrap();
    assert_eq!(line_rect(&layout, 1).w, 6, "a chart spans 6 lines across");
    layout.resize(100, 23).unwrap();
    assert_eq!(line_rect(&layout, 2).w, 7, "a book spans 7");
}

#[test]
fn a_preset_has_room_when_every_slot_spans_its_pane() {
    let chain = PaneKindRecord::Chain;
    let no_room =
        |r: Result<(), PaneLayoutError>| matches!(r, Err(PaneLayoutError::Tree(TreeError::NoRoom)));
    let layout = laid(Preset::Single, &[1], aapl);
    // 8 lines across under a chain's 9, 12 over it; a chart's 6x6 fits every slot.
    assert!(no_room(
        layout.preset_has_room(Preset::ThreeCol, &[(1, chain.clone())])
    ));
    assert!(no_room(layout.preset_has_room(
        Preset::LeftMajorRightStacked,
        &[(2, chain.clone())]
    )));
    layout
        .preset_has_room(Preset::TwoCol, &[(1, chain.clone())])
        .unwrap();
    for preset in [
        Preset::Single,
        Preset::TwoCol,
        Preset::TwoRow,
        Preset::ThreeCol,
        Preset::LeftMajorRightStacked,
        Preset::QuadGrid,
    ] {
        layout.preset_has_room(preset, &[]).unwrap();
    }

    // A held chain is squeezed by a narrower slot too.
    let layout = laid(Preset::TwoCol, &[1, 2], |id| kind(chain.clone())(id));
    assert!(no_room(layout.preset_has_room(Preset::ThreeCol, &[])));
    layout.preset_has_room(Preset::TwoRow, &[]).unwrap();
}

#[test]
fn a_tab_joins_a_stack_only_as_large_as_the_panes_least_size() {
    let chain = &PaneKindRecord::Chain;
    let mut layout = laid(Preset::ThreeCol, &[1, 2, 3], aapl);
    assert!(
        matches!(
            layout.add_pane(
                4,
                chain,
                Some(1),
                Position::Tab,
                counter(9),
                kind(chain.clone())
            ),
            Err(PaneLayoutError::Tree(TreeError::NoRoom))
        ),
        "a chain spans 9 lines across, the stack 8"
    );
    let mut layout = laid(Preset::TwoCol, &[1, 2], aapl);
    layout
        .add_pane(
            3,
            chain,
            Some(1),
            Position::Tab,
            counter(9),
            kind(chain.clone()),
        )
        .unwrap();
    layout
        .add_pane(
            4,
            &PaneKindRecord::Chart,
            Some(2),
            Position::Right,
            counter(19),
            aapl,
        )
        .unwrap();
    let before = layout.tree().cloned();
    assert!(matches!(
        layout.move_pane(3, Some(4), Position::Tab, counter(29)),
        Err(PaneLayoutError::Tree(TreeError::NoRoom))
    ));
    assert_eq!(layout.tree().cloned(), before);
}

#[test]
fn a_move_with_no_room_beside_the_focused_pane_takes_the_largest_stack_with_room() {
    let make = |id| {
        if id == 1 {
            aapl(id)
        } else {
            kind(PaneKindRecord::Notes)(id)
        }
    };
    let mut layout = laid(Preset::TwoCol, &[1, 2], make);
    let notes = &PaneKindRecord::Notes;
    for (id, anchor, position) in [(3, 2, Position::Right), (4, 3, Position::Below)] {
        layout
            .add_pane(id, notes, Some(anchor), position, counter(9 + id), make)
            .unwrap();
    }
    assert_eq!(layout.active_pane(), Some(4));
    layout
        .move_pane(1, None, Position::Right, counter(29))
        .unwrap();
    assert_eq!(
        (line_rect(&layout, 2), line_rect(&layout, 1)),
        (
            tree::Rect {
                x: 0,
                y: 0,
                w: 9,
                h: 24
            },
            tree::Rect {
                x: 9,
                y: 0,
                w: 9,
                h: 24
            }
        ),
        "beside 4, 6 lines across, a chart's half would be 3: right of 2 instead"
    );
}

// ── The popup ───────────────────────────────────────────────────────

#[test]
fn the_popup_opens_answers_refuses_another_kind_and_reopens_after_a_close() {
    let mut layout = laid(Preset::Single, &[1], stub);
    let mut mint = counter(1);
    let mut open = |layout: &mut PaneLayout, k: PaneKindRecord| {
        let id = mint();
        layout.popup_pane(&k.clone(), || (id, kind(k)(id)))
    };
    let watchlist = open(&mut layout, PaneKindRecord::Watchlist).unwrap();
    assert_eq!(layout.popup(), Some(watchlist));
    assert!(!layout.pane_ids().contains(&watchlist), "in no stack");
    assert_eq!(
        open(&mut layout, PaneKindRecord::Watchlist).unwrap(),
        watchlist
    );
    assert!(matches!(
        open(&mut layout, PaneKindRecord::Ladder),
        Err(PaneLayoutError::PopupOpen)
    ));
    layout.close_pane(watchlist).unwrap();
    assert!(layout.pane(watchlist).is_none());
    let ladder = open(&mut layout, PaneKindRecord::Ladder).unwrap();
    assert_eq!(layout.popup(), Some(ladder));
}

#[test]
fn the_popup_of_a_kind_is_answered_before_a_pane_of_it_in_the_tree() {
    let mut layout = laid(Preset::Single, &[1], aapl);
    let watchlist = &PaneKindRecord::Watchlist;
    let popup = layout
        .popup_pane(watchlist, || (4, kind(watchlist.clone())(4)))
        .unwrap();
    layout
        .add_pane(
            5,
            watchlist,
            Some(1),
            Position::Tab,
            counter(9),
            kind(watchlist.clone()),
        )
        .unwrap();
    layout.set_active_pane(1).unwrap();
    assert_eq!(
        layout
            .popup_pane(watchlist, || panic!("no new pane"))
            .unwrap(),
        popup
    );
    assert_eq!(
        layout.active_pane(),
        Some(1),
        "the tree's watchlist is not focused"
    );
}

#[test]
fn a_popup_of_a_kind_already_in_the_tree_focuses_that_pane() {
    let mut layout = PaneLayout::create();
    layout
        .add_pane(
            1,
            &PaneKindRecord::Watchlist,
            None,
            Position::Right,
            counter(9),
            kind(PaneKindRecord::Watchlist),
        )
        .unwrap();
    layout
        .add_pane(
            2,
            &PaneKindRecord::Chart,
            Some(1),
            Position::Right,
            counter(19),
            aapl,
        )
        .unwrap();
    assert_eq!(layout.active_pane(), Some(2));
    let answered = layout
        .popup_pane(&PaneKindRecord::Watchlist, || {
            unreachable!("nothing is built")
        })
        .unwrap();
    assert_eq!(
        (answered, layout.active_pane(), layout.popup()),
        (1, Some(1), None)
    );
}

// ── Desk: Empty, the chart pane, and pane-less verbs ────────────────

#[test]
fn closing_the_chart_pane_hands_it_on_and_the_last_pane_leaves_empty() {
    let mut desk = Desk::new(laid(Preset::TwoCol, &[1, 2], aapl));
    desk.set_primary_chart_pane_id(1);
    desk.close_pane(1).unwrap();
    assert_eq!(desk.primary_chart_pane_id, Some(2));
    desk.close_pane(2).unwrap();
    assert!(desk.layout.is_empty());
    assert_eq!(desk.primary_chart_pane_id, None);

    desk.add_pane(
        3,
        &PaneKindRecord::Chart,
        None,
        Position::Right,
        counter(9),
        aapl,
    )
    .unwrap();
    assert_eq!(
        desk.primary_chart_pane_id,
        Some(3),
        "a chart on an empty desk is its chart pane"
    );
}

#[test]
fn a_desk_whose_only_pane_is_the_popup_is_not_empty() {
    let mut desk = Desk::new(laid(Preset::Single, &[1], stub));
    desk.popup(&PaneKindRecord::Book, || (2, kind(PaneKindRecord::Book)(2)))
        .unwrap();
    desk.close_pane(1).unwrap();
    let grid = desk.layout.as_grid().expect("the popup holds the desk");
    assert_eq!((grid.tree(), grid.popup()), (None, Some(2)));
    desk.close_pane(2).unwrap();
    assert!(matches!(desk.layout, DeskLayout::Empty));
}

#[test]
fn a_pane_less_verb_means_the_focused_chart_else_the_primary_else_none() {
    let mut layout = PaneLayout::create();
    layout.insert_pane_with(1, aapl);
    layout.insert_pane_with(2, aapl);
    layout.insert_pane_with(3, stub);
    layout
        .set_workspace_layout(tree::preset(Preset::ThreeCol, &[1, 2, 3], counter(9)))
        .unwrap();
    layout.set_active_pane(2).unwrap();
    assert_eq!(
        layout.focused_chart_pane_or_primary(layout.active_pane(), Some(1)),
        Some(2)
    );
    layout.set_active_pane(3).unwrap();
    assert_eq!(
        layout.focused_chart_pane_or_primary(layout.active_pane(), Some(1)),
        Some(1)
    );
    assert_eq!(
        layout.focused_chart_pane_or_primary(layout.active_pane(), Some(3)),
        None
    );
}

#[test]
fn an_extra_pane_binds_as_the_focused_chart_else_any_chart() {
    let mut desk = Desk::new(laid(Preset::TwoCol, &[1, 2], |id| {
        if id == 1 {
            chart("MSFT", Timeframe::OneHour)(id)
        } else {
            stub(id)
        }
    }));
    desk.layout
        .as_grid_mut()
        .unwrap()
        .set_active_pane(1)
        .unwrap();
    assert_eq!(desk.resolve_extra_pane_binding().symbol, item("MSFT"));
    desk.layout
        .as_grid_mut()
        .unwrap()
        .set_active_pane(2)
        .unwrap();
    let binding = desk.resolve_extra_pane_binding();
    assert_eq!(
        (binding.symbol, binding.timeframe),
        (item("MSFT"), Timeframe::OneHour)
    );
}

#[test]
fn an_extra_pane_on_a_desk_with_no_chart_binds_spy_5m() {
    let desk = Desk::new(laid(Preset::Single, &[1], stub));
    let binding = desk.resolve_extra_pane_binding();
    assert_eq!(
        (binding.symbol, binding.timeframe),
        (item("SPY"), Timeframe::FiveMinute)
    );
}

#[test]
fn an_extra_pane_on_an_empty_desk_binds_spy_5m() {
    let mut desk = Desk::new(PaneLayout::create());
    desk.layout = DeskLayout::Empty;
    let binding = desk.resolve_extra_pane_binding();
    assert_eq!(
        (binding.symbol, binding.timeframe),
        (item("SPY"), Timeframe::FiveMinute)
    );
}

// ── Desks: one counter for panes and splits ─────────────────────────

#[test]
fn the_desks_mint_pane_and_split_ids_from_one_counter() {
    let mut desks = Desks::empty();
    let mut desk = Desk::new(PaneLayout::create());
    desk.layout = DeskLayout::Empty;
    desks.add(desk);
    let first = desks.mint_pane_id();
    desks.birth_from_empty(first, aapl);
    let second = desks
        .add_pane(&PaneKindRecord::Chart, None, Position::Right, aapl)
        .unwrap();
    assert_eq!((first, second), (1, 2));
    let tree = desks
        .active()
        .unwrap()
        .layout
        .as_grid()
        .unwrap()
        .tree()
        .unwrap()
        .clone();
    let Node::Split { id, dir, at, .. } = tree.root else {
        panic!("a split");
    };
    assert_eq!((id, dir, at), (3, Dir::Row, 12));
    assert_eq!(desks.mint_pane_id(), 4);

    desks.set_preset(Preset::QuadGrid, aapl).unwrap();
    let grid = desks.active().unwrap().layout.as_grid().unwrap();
    assert_eq!(grid.pane_ids(), vec![1, 2, 5, 6]);
    assert_eq!(grid.tree().unwrap().splits(), vec![9, 7, 8]);

    let popup = desks
        .popup(&PaneKindRecord::Ladder, kind(PaneKindRecord::Ladder))
        .unwrap();
    assert_eq!(popup, 10);
    desks.move_pane(popup, Some(1), Position::Tab).unwrap();
    assert_eq!(
        desks.primary_chart_pane_id(),
        Some(second),
        "the chart focused last"
    );
}
