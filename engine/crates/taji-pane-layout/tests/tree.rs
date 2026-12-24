//! The split tree: each verb, each preset, and a fuzz that the stacks always
//! tile the 24 by 24 canvas with no stack under 3 lines.

use std::collections::HashSet;

use proptest::prelude::*;
use taji_chart::PaneId;
use taji_pane_layout::tree::{
    Dir, LINES, MIN, Node, Position, Preset, Rect, Tree, TreeError, any_least, bounds, fill, focus,
    place, preset, rects, resize, split, take,
};

fn counter(from: u32) -> impl FnMut() -> u32 {
    let mut next = from;
    move || {
        next += 1;
        next
    }
}

fn r(x: u8, y: u8, w: u8, h: u8) -> Rect {
    Rect { x, y, w, h }
}

fn stack(panes: &[PaneId], active: PaneId) -> Node {
    Node::Stack {
        panes: panes.to_vec(),
        active,
    }
}

fn cut(id: u32, dir: Dir, at: u8, a: Node, b: Node) -> Node {
    Node::Split {
        id,
        dir,
        at,
        a: Box::new(a),
        b: Box::new(b),
    }
}

/// 1 | (2 over 3), split ids 10 and 11.
fn three() -> Tree {
    Tree {
        root: cut(
            10,
            Dir::Row,
            12,
            stack(&[1], 1),
            cut(11, Dir::Col, 12, stack(&[2], 2), stack(&[3], 3)),
        ),
        focused: 1,
    }
}

/// Every stack's rectangle, from its first pane.
fn stacks(tree: &Tree) -> Vec<Rect> {
    fn walk(node: &Node, out: &mut Vec<PaneId>) {
        match node {
            Node::Split { a, b, .. } => {
                walk(a, out);
                walk(b, out);
            }
            Node::Stack { panes, .. } => out.push(panes[0]),
        }
    }
    let mut firsts = Vec::new();
    walk(&tree.root, &mut firsts);
    let all = rects(tree);
    firsts.iter().map(|p| all.panes[p]).collect()
}

/// The stacks tile the canvas, none is under `MIN` lines, ids are unique,
/// every `active` is in its stack and `focused` is in the tree.
fn assert_sound(tree: &Tree) {
    let mut cover = [[0u8; LINES as usize]; LINES as usize];
    for s in stacks(tree) {
        assert!(s.w >= MIN && s.h >= MIN, "stack under {MIN} lines: {s:?}");
        for x in s.x..s.x + s.w {
            for y in s.y..s.y + s.h {
                cover[x as usize][y as usize] += 1;
            }
        }
    }
    assert!(
        cover.iter().flatten().all(|&c| c == 1),
        "stacks do not tile the canvas: {tree:?}"
    );
    let panes = tree.panes();
    assert_eq!(panes.iter().collect::<HashSet<_>>().len(), panes.len());
    assert!(panes.contains(&tree.focused));
    fn actives(node: &Node) {
        match node {
            Node::Split { a, b, .. } => {
                actives(a);
                actives(b);
            }
            Node::Stack { panes, active } => assert!(panes.contains(active)),
        }
    }
    actives(&tree.root);
}

#[test]
fn serializes_as_the_record() {
    let tree = Tree {
        root: cut(
            7,
            Dir::Row,
            12,
            stack(&[1, 2], 2),
            cut(8, Dir::Col, 6, stack(&[3], 3), stack(&[4], 4)),
        ),
        focused: 2,
    };
    let json = serde_json::to_value(&tree).unwrap();
    assert_eq!(
        json,
        serde_json::json!({
            "root": {"split": {"id": 7, "dir": "row", "at": 12,
                "a": {"stack": {"panes": [1, 2], "active": 2}},
                "b": {"split": {"id": 8, "dir": "col", "at": 6,
                    "a": {"stack": {"panes": [3], "active": 3}},
                    "b": {"stack": {"panes": [4], "active": 4}}}}}},
            "focused": 2
        })
    );
    assert_eq!(serde_json::from_value::<Tree>(json).unwrap(), tree);
}

#[test]
fn rects_cover_panes_and_splits() {
    let mut tree = three();
    tree.root = cut(
        10,
        Dir::Row,
        12,
        stack(&[1, 4], 1),
        cut(11, Dir::Col, 12, stack(&[2], 2), stack(&[3], 3)),
    );
    let all = rects(&tree);
    assert_eq!(all.panes[&1], r(0, 0, 12, 24));
    assert_eq!(
        all.panes[&4],
        r(0, 0, 12, 24),
        "an inactive tab shares its stack's"
    );
    assert_eq!(all.panes[&2], r(12, 0, 12, 12));
    assert_eq!(all.panes[&3], r(12, 12, 12, 12));
    assert_eq!(all.splits[&10], Rect::CANVAS);
    assert_eq!(all.splits[&11], r(12, 0, 12, 24));
}

#[test]
fn a_split_halves_the_anchors_stack_or_adds_a_tab_to_it_and_focuses_the_new_pane() {
    let tree = three();
    let odd = resize(&tree, 10, 7, any_least).unwrap();
    for (case, tree, anchor, position, held, new, halved) in [
        (
            "right of 2",
            &tree,
            2,
            Position::Right,
            r(12, 0, 6, 12),
            r(18, 0, 6, 12),
            r(12, 0, 12, 12),
        ),
        (
            "left of 2",
            &tree,
            2,
            Position::Left,
            r(18, 0, 6, 12),
            r(12, 0, 6, 12),
            r(12, 0, 12, 12),
        ),
        (
            "above 1",
            &tree,
            1,
            Position::Above,
            r(0, 12, 12, 12),
            r(0, 0, 12, 12),
            r(0, 0, 12, 24),
        ),
        (
            "below 1",
            &tree,
            1,
            Position::Below,
            r(0, 0, 12, 12),
            r(0, 12, 12, 12),
            r(0, 0, 12, 24),
        ),
        (
            "an odd extent's first half is the lesser",
            &odd,
            1,
            Position::Right,
            r(0, 0, 3, 24),
            r(3, 0, 4, 24),
            r(0, 0, 7, 24),
        ),
    ] {
        let next = split(tree, anchor, 9, position, counter(20), any_least).unwrap();
        let all = rects(&next);
        assert_eq!((all.panes[&anchor], all.panes[&9]), (held, new), "{case}");
        assert_eq!(all.splits[&21], halved, "{case}: the split's id is minted");
        assert_eq!(next.focused, 9, "{case}");
    }

    let tabbed = split(&tree, 3, 9, Position::Tab, counter(20), any_least).unwrap();
    assert_eq!(
        tabbed.root,
        cut(
            10,
            Dir::Row,
            12,
            stack(&[1], 1),
            cut(11, Dir::Col, 12, stack(&[2], 2), stack(&[3, 9], 9))
        )
    );
    assert_eq!(tabbed.focused, 9);
}

/// Pane 9 spans at least 6 lines each way; pane 2 at least 8 across.
fn kinds(pane: PaneId) -> (u8, u8) {
    match pane {
        9 => (6, 6),
        2 => (8, MIN),
        _ => (MIN, MIN),
    }
}

#[test]
fn a_split_is_refused_beside_an_unknown_pane_or_with_a_half_under_its_panes_least() {
    let tree = three();
    let thin = resize(&tree, 10, 5, any_least).unwrap();
    let low = resize(&tree, 11, 19, any_least).unwrap();
    let any: fn(PaneId) -> (u8, u8) = any_least;
    let by_kind: fn(PaneId) -> (u8, u8) = kinds;
    let no_room = Err(TreeError::NoRoom);
    for (case, tree, anchor, position, least, want) in [
        ("5 across, halved", &thin, 1, Position::Left, any, &no_room),
        (
            "5 across, halved down",
            &thin,
            1,
            Position::Below,
            any,
            &Ok(()),
        ),
        ("5 across, a tab", &thin, 1, Position::Tab, any, &Ok(())),
        ("9 at 6 across", &tree, 1, Position::Right, by_kind, &Ok(())),
        (
            "2 keeps 6 of its 8",
            &tree,
            2,
            Position::Right,
            by_kind,
            &no_room,
        ),
        (
            "2 keeps its 12",
            &tree,
            2,
            Position::Below,
            by_kind,
            &Ok(()),
        ),
        (
            "9 needs 6 lines down, stack 3 spans 5",
            &low,
            3,
            Position::Right,
            by_kind,
            &no_room,
        ),
        (
            "an unknown anchor",
            &tree,
            42,
            Position::Right,
            any,
            &Err(TreeError::UnknownPane(42)),
        ),
    ] {
        let got = split(tree, anchor, 9, position, counter(20), least).map(drop);
        assert_eq!(&got, want, "{case}");
    }
}

#[test]
fn the_default_place_falls_to_the_largest_stack_with_room() {
    // 1 spans 18 by 24; 2 and 3 span 6 by 12, 3 focused.
    let tree = Tree {
        focused: 3,
        ..resize(&three(), 10, 18, any_least).unwrap()
    };
    let placed = place(&tree, 9, Position::Right, counter(20), kinds).unwrap();
    assert_eq!(rects(&placed).panes[&9], r(9, 0, 9, 24));
    assert_eq!(placed.focused, 9);

    // Columns 6, 11 and 7 wide, every pane at least 6 by 6: nowhere splits
    // right, and the largest splits below.
    let columns = Tree {
        root: cut(
            10,
            Dir::Row,
            6,
            stack(&[1], 1),
            cut(11, Dir::Row, 17, stack(&[2], 2), stack(&[3], 3)),
        ),
        focused: 1,
    };
    let below = place(&columns, 9, Position::Right, counter(20), |_| (6, 6)).unwrap();
    assert_eq!(rects(&below).panes[&9], r(6, 12, 11, 12));

    let crowded = preset(Preset::QuadGrid, &[1, 2, 3, 4], counter(10));
    let crowded = place(&crowded, 5, Position::Right, counter(20), |_| (7, 7));
    assert_eq!(crowded, Err(TreeError::NoRoom), "no stack has room");
}

#[test]
fn take_hands_on_an_empty_stacks_lines_and_the_taken_panes_tab_and_focus() {
    let tree = resize(&three(), 11, 6, any_least).unwrap();
    let tabs = |panes: &[PaneId], active| Tree {
        root: stack(panes, active),
        focused: active,
    };
    let sibling = Tree {
        root: cut(11, Dir::Col, 6, stack(&[2], 2), stack(&[3], 3)),
        focused: 2,
    };
    let all = rects(&sibling);
    assert_eq!(
        (all.panes[&2], all.panes[&3]),
        (r(0, 0, 24, 6), r(0, 6, 24, 18))
    );
    for (case, tree, pane, want) in [
        (
            "the sibling's lines stay, its first stack is focused",
            &tree,
            1,
            Ok(Some(sibling)),
        ),
        (
            "an unfocused pane leaves focus alone",
            &tree,
            3,
            Ok(Some(Tree {
                root: cut(10, Dir::Row, 12, stack(&[1], 1), stack(&[2], 2)),
                focused: 1,
            })),
        ),
        (
            "the active tab, to its left",
            &tabs(&[1, 2, 3], 2),
            2,
            Ok(Some(tabs(&[1, 3], 1))),
        ),
        (
            "the first tab, to its right",
            &tabs(&[1, 2, 3], 1),
            1,
            Ok(Some(tabs(&[2, 3], 2))),
        ),
        (
            "an inactive tab",
            &tabs(&[1, 2, 3], 1),
            3,
            Ok(Some(tabs(&[1, 2], 1))),
        ),
        ("the last pane", &Tree::single(1), 1, Ok(None)),
        (
            "an unknown pane",
            &tree,
            42,
            Err(TreeError::UnknownPane(42)),
        ),
    ] {
        assert_eq!(take(tree, pane), want, "{case}");
    }
}

#[test]
fn resize_moves_only_its_line_clamped_inside_each_side_or_leaves_it_where_none_fits() {
    let tree = three();
    // (1 | 2 at 4) over 5, beside 3 | 7 at 20, outer row line at 12.
    let nested = Tree {
        root: cut(
            10,
            Dir::Row,
            12,
            cut(
                11,
                Dir::Col,
                12,
                cut(12, Dir::Row, 4, stack(&[1], 1), stack(&[2], 2)),
                stack(&[5], 5),
            ),
            cut(13, Dir::Row, 20, stack(&[3], 3), stack(&[7], 7)),
        ),
        focused: 1,
    };
    for (case, tree, id, want) in [
        ("the canvas's edges across", &tree, 10, (3, 21)),
        ("the canvas's edges down", &tree, 11, (3, 21)),
        ("the nearest line each side", &nested, 10, (7, 17)),
        ("short of the outer line", &nested, 12, (3, 9)),
        ("past the outer line", &nested, 13, (15, 21)),
    ] {
        assert_eq!(bounds(tree, id, any_least), Ok(want), "{case}");
    }

    let least = rects(&resize(&tree, 10, 1, any_least).unwrap());
    assert_eq!(least.splits[&11], r(3, 0, 21, 24));
    let most = rects(&resize(&tree, 10, 23, any_least).unwrap());
    assert_eq!(most.panes[&1], r(0, 0, 21, 24));
    let moved = rects(&resize(&nested, 10, 0, any_least).unwrap());
    assert_eq!(moved.panes[&2], r(4, 0, 3, 12));
    assert_eq!(moved.panes[&7], r(20, 0, 4, 24), "only that line moves");
    assert_eq!(
        resize(&tree, 7, 5, any_least),
        Err(TreeError::UnknownSplit(7))
    );

    // 12 | 12, each pane wanting 13: no line serves both.
    let pair = Tree {
        root: cut(10, Dir::Row, 12, stack(&[1], 1), stack(&[2], 2)),
        focused: 1,
    };
    let wide = |_: PaneId| (13, MIN);
    assert_eq!(bounds(&pair, 10, wide), Ok((13, 11)));
    for at in [0, 11, 12, 13, 23] {
        assert_eq!(resize(&pair, 10, at, wide), Ok(pair.clone()), "at {at}");
    }
}

#[test]
fn focus_activates_the_tab() {
    let tree = split(&three(), 3, 9, Position::Tab, counter(20), any_least).unwrap();
    let focused = focus(&tree, 3).unwrap();
    assert_eq!(focused.focused, 3);
    assert_eq!(
        focused.root,
        cut(
            10,
            Dir::Row,
            12,
            stack(&[1], 1),
            cut(11, Dir::Col, 12, stack(&[2], 2), stack(&[3, 9], 3))
        )
    );
    assert_eq!(focus(&tree, 42), Err(TreeError::UnknownPane(42)));
}

#[test]
fn presets_on_whole_lines() {
    let cases: [(Preset, &[Rect]); 6] = [
        (Preset::Single, &[Rect::CANVAS]),
        (Preset::TwoCol, &[r(0, 0, 12, 24), r(12, 0, 12, 24)]),
        (Preset::TwoRow, &[r(0, 0, 24, 12), r(0, 12, 24, 12)]),
        (
            Preset::ThreeCol,
            &[r(0, 0, 8, 24), r(8, 0, 8, 24), r(16, 0, 8, 24)],
        ),
        (
            Preset::LeftMajorRightStacked,
            &[r(0, 0, 16, 24), r(16, 0, 8, 12), r(16, 12, 8, 12)],
        ),
        (
            Preset::QuadGrid,
            &[
                r(0, 0, 12, 12),
                r(12, 0, 12, 12),
                r(0, 12, 12, 12),
                r(12, 12, 12, 12),
            ],
        ),
    ];
    for (shape, want) in cases {
        let ids: Vec<PaneId> = (1..=shape.slots() as u32).collect();
        let tree = preset(shape, &ids, counter(100));
        assert_eq!(tree.panes(), ids, "{shape:?}: slots depth-first");
        assert_eq!(tree.focused, 1);
        let all = rects(&tree);
        let got: Vec<Rect> = ids.iter().map(|p| all.panes[p]).collect();
        assert_eq!(got, want, "{shape:?}");
        assert_eq!(all.splits.len(), shape.slots() - 1);
        assert!(
            all.splits.keys().all(|&id| id > 100),
            "{shape:?}: minted ids"
        );
        assert_sound(&tree);
    }
}

#[test]
fn fill_keeps_the_panes_in_slot_order_and_mints_the_rest() {
    let tree = Tree {
        root: cut(10, Dir::Row, 12, stack(&[1, 4], 4), stack(&[2], 2)),
        focused: 2,
    };
    let quad = fill(Some(&tree), Preset::QuadGrid, counter(20)).unwrap();
    assert_eq!(quad.panes(), [1, 4, 2, 21]);
    assert_eq!(quad.focused, 2);
    assert!(
        rects(&quad).splits.keys().all(|&id| id > 21),
        "splits minted after panes"
    );

    assert_eq!(
        fill(Some(&tree), Preset::TwoCol, counter(20)),
        Err(TreeError::TooMany { panes: 3, slots: 2 })
    );
    let fresh = fill(None, Preset::TwoRow, counter(20)).unwrap();
    assert_eq!((fresh.panes(), fresh.focused), (vec![21, 22], 21));
}

fn line(node: &Node, split: u32) -> Option<u8> {
    match node {
        Node::Split { id, at, .. } if *id == split => Some(*at),
        Node::Split { a, b, .. } => line(a, split).or_else(|| line(b, split)),
        Node::Stack { .. } => None,
    }
}

#[derive(Clone, Debug)]
enum Op {
    Split(usize, Position),
    Take(usize),
    Resize(usize, u8),
    Focus(usize),
    Fill(Preset),
}

fn op() -> impl Strategy<Value = Op> {
    let position = prop_oneof![
        Just(Position::Left),
        Just(Position::Right),
        Just(Position::Above),
        Just(Position::Below),
        Just(Position::Tab),
    ];
    let shape = prop_oneof![
        Just(Preset::Single),
        Just(Preset::TwoCol),
        Just(Preset::TwoRow),
        Just(Preset::ThreeCol),
        Just(Preset::LeftMajorRightStacked),
        Just(Preset::QuadGrid),
    ];
    prop_oneof![
        5 => (any::<usize>(), position).prop_map(|(i, p)| Op::Split(i, p)),
        2 => any::<usize>().prop_map(Op::Take),
        4 => (any::<usize>(), 0..=LINES).prop_map(|(i, at)| Op::Resize(i, at)),
        1 => any::<usize>().prop_map(Op::Focus),
        1 => shape.prop_map(Op::Fill),
    ]
}

proptest! {
    #[test]
    fn the_stacks_always_tile_the_canvas(ops in prop::collection::vec(op(), 0..80)) {
        let mut next: u32 = 0;
        let mut mint = move || {
            next += 1;
            next
        };
        let mut tree = Some(Tree::single(mint()));
        for op in ops {
            let Some(now) = tree.as_ref() else {
                tree = Some(Tree::single(mint()));
                continue;
            };
            let panes = now.panes();
            let pick = |i: usize| panes[i % panes.len()];
            tree = match op {
                Op::Split(i, position) => {
                    let pane = mint();
                    match split(now, pick(i), pane, position, &mut mint, any_least) {
                        Ok(t) => Some(t),
                        Err(e) => {
                            prop_assert_eq!(e, TreeError::NoRoom);
                            tree
                        }
                    }
                }
                Op::Take(i) => take(now, pick(i)).unwrap(),
                Op::Resize(i, at) => {
                    let splits: Vec<u32> = rects(now).splits.into_keys().collect();
                    if splits.is_empty() {
                        tree
                    } else {
                        let id = splits[i % splits.len()];
                        let (lo, hi) = bounds(now, id, any_least).unwrap();
                        let moved = resize(now, id, at, any_least).unwrap();
                        prop_assert_eq!(line(&moved.root, id), Some(at.clamp(lo, hi)));
                        Some(moved)
                    }
                }
                Op::Focus(i) => Some(focus(now, pick(i)).unwrap()),
                Op::Fill(shape) => match fill(Some(now), shape, &mut mint) {
                    Ok(t) => Some(t),
                    Err(e) => {
                        assert!(matches!(e, TreeError::TooMany { .. }));
                        tree
                    }
                },
            };
            if let Some(t) = &tree {
                assert_sound(t);
            }
        }
    }
}
