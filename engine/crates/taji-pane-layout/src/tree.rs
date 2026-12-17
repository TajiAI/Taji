//! The canvas as a split tree. Every boundary lies on one of the canvas's 24
//! by 24 lines, so a rectangle is integer arithmetic and the stacks always
//! tile the canvas. Each verb is a pure function from a tree to a new tree;
//! split ids come from the caller's pane-id counter.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use taji_chart::PaneId;
use thiserror::Error;

/// Lines on each axis of the canvas.
pub const LINES: u8 = 24;
/// The fewest lines a stack spans on either axis.
pub const MIN: u8 = 3;

/// The fewest lines a pane spans, `(across, down)`: each at least [`MIN`].
pub type Least = (u8, u8);

/// A pane's [`Least`] when its kind names none.
#[must_use]
pub fn any_least(_: PaneId) -> Least {
    (MIN, MIN)
}

/// `Row`: `a` left of `b`. `Col`: `a` above `b`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Dir {
    Row,
    Col,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "SplitNode")]
pub enum Node {
    /// `at` is the boundary's absolute canvas line along `dir`.
    Split {
        /// The split's id, from the desk's pane-id counter.
        id: u32,
        dir: Dir,
        /// The boundary's canvas line along `dir`, of the 24.
        at: u8,
        /// Left of `b` in a `row`, above it in a `col`.
        a: Box<Node>,
        /// Right of `a` in a `row`, below it in a `col`.
        b: Box<Node>,
    },
    /// Tabs; `active` is the one drawn.
    Stack {
        /// The tabs' panes, in tab order.
        panes: Vec<PaneId>,
        /// The tab drawn, one of `panes`.
        active: PaneId,
    },
}

/// The canvas's split tree and the pane that holds focus.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Tree {
    /// The canvas's outermost split, or its only stack.
    pub root: Node,
    /// The pane that holds focus; one of the tree's panes.
    pub focused: PaneId,
}

/// In canvas lines.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: u8,
    pub y: u8,
    pub w: u8,
    pub h: u8,
}

/// Every pane's rectangle (a stack's tabs share it) and every split's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rects {
    pub panes: BTreeMap<PaneId, Rect>,
    pub splits: BTreeMap<u32, Rect>,
}

/// Where a pane lands against an anchor pane.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Position {
    Left,
    Right,
    Above,
    Below,
    Tab,
}

/// `set_layout`'s shapes. A slot is a stack, counted depth-first.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Preset {
    Single,
    TwoCol,
    TwoRow,
    ThreeCol,
    LeftMajorRightStacked,
    QuadGrid,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum TreeError {
    #[error("a pane there would sit under its least size")]
    NoRoom,
    #[error("unknown pane {0}")]
    UnknownPane(PaneId),
    #[error("unknown split {0}")]
    UnknownSplit(u32),
    #[error("{panes} panes do not fit the preset's {slots} slots")]
    TooMany { panes: usize, slots: usize },
}

impl Rect {
    pub const CANVAS: Rect = Rect {
        x: 0,
        y: 0,
        w: LINES,
        h: LINES,
    };

    /// `(start, extent)` along `dir`.
    #[must_use]
    pub fn along(self, dir: Dir) -> (u8, u8) {
        match dir {
            Dir::Row => (self.x, self.w),
            Dir::Col => (self.y, self.h),
        }
    }

    /// Whether it spans `least` lines across and down.
    #[must_use]
    pub fn spans(self, least: Least) -> bool {
        self.w >= least.0 && self.h >= least.1
    }

    /// Its extent across `dir`.
    fn across(self, dir: Dir) -> u8 {
        match dir {
            Dir::Row => self.h,
            Dir::Col => self.w,
        }
    }

    fn cut(self, dir: Dir, at: u8) -> (Rect, Rect) {
        match dir {
            Dir::Row => (
                Rect {
                    w: at - self.x,
                    ..self
                },
                Rect {
                    x: at,
                    w: self.x + self.w - at,
                    ..self
                },
            ),
            Dir::Col => (
                Rect {
                    h: at - self.y,
                    ..self
                },
                Rect {
                    y: at,
                    h: self.y + self.h - at,
                    ..self
                },
            ),
        }
    }
}

impl Node {
    fn stack(pane: PaneId) -> Node {
        Node::Stack {
            panes: vec![pane],
            active: pane,
        }
    }

    fn contains(&self, pane: PaneId) -> bool {
        match self {
            Node::Split { a, b, .. } => a.contains(pane) || b.contains(pane),
            Node::Stack { panes, .. } => panes.contains(&pane),
        }
    }

    fn stack_of(&self, pane: PaneId) -> Option<&Node> {
        match self {
            Node::Stack { panes, .. } if panes.contains(&pane) => Some(self),
            Node::Split { a, b, .. } => a.stack_of(pane).or_else(|| b.stack_of(pane)),
            Node::Stack { .. } => None,
        }
    }

    fn stack_of_mut(&mut self, pane: PaneId) -> Option<&mut Node> {
        if matches!(self, Node::Stack { panes, .. } if panes.contains(&pane)) {
            return Some(self);
        }
        match self {
            Node::Split { a, b, .. } => a.stack_of_mut(pane).or_else(|| b.stack_of_mut(pane)),
            Node::Stack { .. } => None,
        }
    }

    fn split_of(&self, split: u32) -> Option<&Node> {
        match self {
            Node::Split { id, .. } if *id == split => Some(self),
            Node::Split { a, b, .. } => a.split_of(split).or_else(|| b.split_of(split)),
            Node::Stack { .. } => None,
        }
    }

    fn split_mut(&mut self, split: u32) -> Option<&mut Node> {
        if matches!(self, Node::Split { id, .. } if *id == split) {
            return Some(self);
        }
        match self {
            Node::Split { a, b, .. } => a.split_mut(split).or_else(|| b.split_mut(split)),
            Node::Stack { .. } => None,
        }
    }

    fn first_active(&self) -> PaneId {
        match self {
            Node::Split { a, .. } => a.first_active(),
            Node::Stack { active, .. } => *active,
        }
    }

    /// Each stack's tabs and rectangle, depth-first.
    fn stacks<'a>(&'a self, r: Rect, out: &mut Vec<(&'a [PaneId], Rect)>) {
        match self {
            Node::Split { dir, at, a, b, .. } => {
                let (ra, rb) = r.cut(*dir, *at);
                a.stacks(ra, out);
                b.stacks(rb, out);
            }
            Node::Stack { panes, .. } => out.push((panes, r)),
        }
    }

    fn panes(&self, out: &mut Vec<PaneId>) {
        match self {
            Node::Split { a, b, .. } => {
                a.panes(out);
                b.panes(out);
            }
            Node::Stack { panes, .. } => out.extend(panes),
        }
    }

    fn splits(&self, out: &mut Vec<u32>) {
        if let Node::Split { id, a, b, .. } = self {
            out.push(*id);
            a.splits(out);
            b.splits(out);
        }
    }

    /// Every line lies `MIN` inside its rectangle and every stack names its
    /// active tab.
    fn valid(&self, r: Rect) -> bool {
        match self {
            Node::Split { dir, at, a, b, .. } => {
                let (start, extent) = r.along(*dir);
                if *at < start + MIN || *at > (start + extent).saturating_sub(MIN) {
                    return false;
                }
                let (ra, rb) = r.cut(*dir, *at);
                a.valid(ra) && b.valid(rb)
            }
            Node::Stack { panes, active } => panes.contains(active),
        }
    }

    fn rects(&self, r: Rect, out: &mut Rects) {
        match self {
            Node::Split { id, dir, at, a, b } => {
                out.splits.insert(*id, r);
                let (ra, rb) = r.cut(*dir, *at);
                a.rects(ra, out);
                b.rects(rb, out);
            }
            Node::Stack { panes, .. } => {
                out.panes.extend(panes.iter().map(|&p| (p, r)));
            }
        }
    }
}

impl Tree {
    #[must_use]
    pub fn single(pane: PaneId) -> Tree {
        Tree {
            root: Node::stack(pane),
            focused: pane,
        }
    }

    /// The `set_layout` slot order: stacks depth-first, tabs in stack order.
    #[must_use]
    pub fn panes(&self) -> Vec<PaneId> {
        let mut out = Vec::new();
        self.root.panes(&mut out);
        out
    }

    /// Every split id, depth-first.
    #[must_use]
    pub fn splits(&self) -> Vec<u32> {
        let mut out = Vec::new();
        self.root.splits(&mut out);
        out
    }

    /// The tabs of the stack holding `pane`, and the active one.
    #[must_use]
    pub fn stack(&self, pane: PaneId) -> Option<(&[PaneId], PaneId)> {
        match self.root.stack_of(pane)? {
            Node::Stack { panes, active } => Some((panes, *active)),
            Node::Split { .. } => None,
        }
    }

    /// A tree read from disk holds every rule the verbs keep: each line
    /// inside its rectangle with `MIN` lines either side, each pane once,
    /// each stack's `active` among its tabs, `focused` a pane of the tree.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        let panes = self.panes();
        let unique: std::collections::BTreeSet<_> = panes.iter().collect();
        unique.len() == panes.len()
            && panes.contains(&self.focused)
            && self.root.valid(Rect::CANVAS)
    }
}

impl Position {
    /// The split a side makes, and whether the new pane is its `a`.
    fn side(self) -> Option<(Dir, bool)> {
        match self {
            Position::Left => Some((Dir::Row, true)),
            Position::Right => Some((Dir::Row, false)),
            Position::Above => Some((Dir::Col, true)),
            Position::Below => Some((Dir::Col, false)),
            Position::Tab => None,
        }
    }

    /// The side a quarter turn away: right to below, above to left.
    fn turned(self) -> Position {
        match self {
            Position::Left => Position::Above,
            Position::Right => Position::Below,
            Position::Above => Position::Left,
            Position::Below => Position::Right,
            Position::Tab => Position::Tab,
        }
    }
}

impl From<taji_chart_objects::AgentLayoutPreset> for Preset {
    fn from(preset: taji_chart_objects::AgentLayoutPreset) -> Self {
        use taji_chart_objects::AgentLayoutPreset as A;
        match preset {
            A::Single => Preset::Single,
            A::TwoCol => Preset::TwoCol,
            A::TwoRow => Preset::TwoRow,
            A::ThreeCol => Preset::ThreeCol,
            A::LeftMajorRightStacked => Preset::LeftMajorRightStacked,
            A::QuadGrid => Preset::QuadGrid,
            // `#[non_exhaustive]` from here: a word this build does not know
            // grows nothing.
            _ => Preset::Single,
        }
    }
}

impl Preset {
    #[must_use]
    pub fn slots(self) -> usize {
        match self {
            Preset::Single => 1,
            Preset::TwoCol | Preset::TwoRow => 2,
            Preset::ThreeCol | Preset::LeftMajorRightStacked => 3,
            Preset::QuadGrid => 4,
        }
    }
}

#[must_use]
pub fn rects(tree: &Tree) -> Rects {
    let mut out = Rects::default();
    tree.root.rects(Rect::CANVAS, &mut out);
    out
}

/// Places `pane` (not yet in the tree) against `anchor`'s stack: `Tab`
/// appends it as the active tab, a side halves the stack at
/// `edge + floor(extent / 2)`. The new pane is focused. A tab has room when
/// the stack spans `pane`'s [`Least`]; a side when each half spans its panes'
/// along the split and the stack spans `pane`'s across it.
pub fn split(
    tree: &Tree,
    anchor: PaneId,
    pane: PaneId,
    position: Position,
    mut mint: impl FnMut() -> u32,
    least: impl Fn(PaneId) -> Least,
) -> Result<Tree, TreeError> {
    let rect = *rects(tree)
        .panes
        .get(&anchor)
        .ok_or(TreeError::UnknownPane(anchor))?;
    let mut out = tree.clone();
    let node = out
        .root
        .stack_of_mut(anchor)
        .expect("a pane with a rectangle has a stack");
    match position.side() {
        None => {
            let (across, down) = least(pane);
            if rect.w < across || rect.h < down {
                return Err(TreeError::NoRoom);
            }
            if let Node::Stack { panes, active } = node {
                panes.push(pane);
                *active = pane;
            }
        }
        Some((dir, new_first)) => {
            let (start, extent) = rect.along(dir);
            let Node::Stack { panes, .. } = &*node else {
                unreachable!("stack_of_mut answers a stack");
            };
            let along = |p: PaneId| match dir {
                Dir::Row => least(p).0,
                Dir::Col => least(p).1,
            };
            let held = panes.iter().map(|&p| along(p)).max().unwrap_or(MIN);
            let (first, second) = (extent / 2, extent - extent / 2);
            let (new_side, old_side) = if new_first {
                (first, second)
            } else {
                (second, first)
            };
            let across = match dir {
                Dir::Row => least(pane).1,
                Dir::Col => least(pane).0,
            };
            if new_side < along(pane).max(MIN)
                || old_side < held.max(MIN)
                || rect.across(dir) < across
            {
                return Err(TreeError::NoRoom);
            }
            let old = std::mem::replace(node, Node::stack(pane));
            let (a, b) = if new_first {
                (Node::stack(pane), old)
            } else {
                (old, Node::stack(pane))
            };
            *node = Node::Split {
                id: mint(),
                dir,
                at: start + extent / 2,
                a: Box::new(a),
                b: Box::new(b),
            };
        }
    }
    out.focused = pane;
    Ok(out)
}

/// `pane` at the default place: `position` against the focused pane, else,
/// with no room there, against the largest stack that has room (by area, the
/// first depth-first on a tie), at `position` and then a quarter turn from it.
pub fn place(
    tree: &Tree,
    pane: PaneId,
    position: Position,
    mut mint: impl FnMut() -> u32,
    least: impl Fn(PaneId) -> Least,
) -> Result<Tree, TreeError> {
    match split(tree, tree.focused, pane, position, &mut mint, &least) {
        Err(TreeError::NoRoom) => {}
        placed => return placed,
    }
    let mut stacks = Vec::new();
    tree.root.stacks(Rect::CANVAS, &mut stacks);
    stacks.sort_by_key(|(_, r)| std::cmp::Reverse(u16::from(r.w) * u16::from(r.h)));
    stacks
        .iter()
        .flat_map(|(tabs, _)| [(tabs[0], position), (tabs[0], position.turned())])
        .find_map(|(anchor, side)| split(tree, anchor, pane, side, &mut mint, &least).ok())
        .ok_or(TreeError::NoRoom)
}

/// Moves `pane`, in the tree, to `position` against `anchor` as [`split`]
/// places a new one; a stack it leaves empty collapses. Onto its own stack
/// as a tab, or beside itself as its stack's only tab, the tree is
/// unchanged. Beside itself in a stack of several, it splits out of it.
pub fn shift(
    tree: &Tree,
    pane: PaneId,
    anchor: PaneId,
    position: Position,
    mint: impl FnMut() -> u32,
    least: impl Fn(PaneId) -> Least,
) -> Result<Tree, TreeError> {
    let (anchor_tabs, _) = tree.stack(anchor).ok_or(TreeError::UnknownPane(anchor))?;
    let (tabs, _) = tree.stack(pane).ok_or(TreeError::UnknownPane(pane))?;
    if anchor_tabs == tabs && (position == Position::Tab || tabs.len() == 1) {
        return Ok(tree.clone());
    }
    let anchor = if anchor == pane {
        *tabs
            .iter()
            .find(|&&t| t != pane)
            .expect("a stack of several")
    } else {
        anchor
    };
    match take(tree, pane)? {
        Some(rest) => split(&rest, anchor, pane, position, mint, least),
        None => Ok(Tree::single(pane)),
    }
}

/// `pane`, in the tree, moved as [`place`] places a new one: [`shift`]
/// against the focused pane, else onto the largest stack with room.
pub fn shift_place(
    tree: &Tree,
    pane: PaneId,
    position: Position,
    mut mint: impl FnMut() -> u32,
    least: impl Fn(PaneId) -> Least,
) -> Result<Tree, TreeError> {
    match shift(tree, pane, tree.focused, position, &mut mint, &least) {
        Err(TreeError::NoRoom) => {}
        moved => return moved,
    }
    let rest = take(tree, pane)?.ok_or(TreeError::NoRoom)?;
    place(&rest, pane, position, mint, least)
}

/// Removes `pane`. A stack whose active tab leaves shows the tab to its
/// left, else its right; a stack left empty is removed and its sibling takes
/// the split's rectangle, lines inside the sibling unchanged. A focused pane
/// hands focus to its stack's new active tab, else the sibling's first.
/// `None` is the empty layout. This is `close` as well: the tree holds no
/// pane state, so closing a pane and taking it to move it are one change.
pub fn take(tree: &Tree, pane: PaneId) -> Result<Option<Tree>, TreeError> {
    if !tree.root.contains(pane) {
        return Err(TreeError::UnknownPane(pane));
    }
    let (Some(root), heir) = remove(tree.root.clone(), pane) else {
        return Ok(None);
    };
    let focused = if tree.focused == pane {
        heir.expect("a surviving subtree names an heir")
    } else {
        tree.focused
    };
    Ok(Some(Tree { root, focused }))
}

/// `node` holds `pane`. Answers what is left and the pane that inherits
/// focus (`None` only when nothing is left).
fn remove(node: Node, pane: PaneId) -> (Option<Node>, Option<PaneId>) {
    match node {
        Node::Stack { mut panes, active } => {
            let ix = panes
                .iter()
                .position(|&p| p == pane)
                .expect("remove is called on the stack holding the pane");
            panes.remove(ix);
            if panes.is_empty() {
                return (None, None);
            }
            let active = if active == pane {
                panes[ix.saturating_sub(1)]
            } else {
                active
            };
            (Some(Node::Stack { panes, active }), Some(active))
        }
        Node::Split { id, dir, at, a, b } => {
            let a_holds = a.contains(pane);
            let (holder, sibling) = if a_holds { (*a, *b) } else { (*b, *a) };
            match remove(holder, pane) {
                (Some(left), heir) => {
                    let (a, b) = if a_holds {
                        (left, sibling)
                    } else {
                        (sibling, left)
                    };
                    let split = Node::Split {
                        id,
                        dir,
                        at,
                        a: Box::new(a),
                        b: Box::new(b),
                    };
                    (Some(split), heir)
                }
                (None, _) => {
                    let heir = sibling.first_active();
                    (Some(sibling), Some(heir))
                }
            }
        }
    }
}

/// The lines `split` may move to: each stack that borders the line keeps its
/// panes' [`Least`] along it, and at least `MIN`. `lo > hi` when the stacks
/// already span less than that.
pub fn bounds(
    tree: &Tree,
    split: u32,
    least: impl Fn(PaneId) -> Least,
) -> Result<(u8, u8), TreeError> {
    let rect = *rects(tree)
        .splits
        .get(&split)
        .ok_or(TreeError::UnknownSplit(split))?;
    let Some(Node::Split { dir, at, a, b, .. }) = tree.root.split_of(split) else {
        unreachable!("a split with a rectangle is in the tree");
    };
    let (dir, at) = (*dir, *at);
    let held = |tabs: &[PaneId]| {
        tabs.iter()
            .map(|&p| match dir {
                Dir::Row => least(p).0,
                Dir::Col => least(p).1,
            })
            .fold(MIN, u8::max)
    };
    let (ra, rb) = rect.cut(dir, at);
    let (mut in_a, mut in_b) = (Vec::new(), Vec::new());
    a.stacks(ra, &mut in_a);
    b.stacks(rb, &mut in_b);
    let lo = in_a
        .iter()
        .filter(|(_, r)| r.along(dir).0 + r.along(dir).1 == at)
        .map(|(tabs, r)| r.along(dir).0 + held(tabs))
        .max()
        .expect("a side borders its line");
    let hi = in_b
        .iter()
        .filter(|(_, r)| r.along(dir).0 == at)
        .map(|(tabs, r)| (r.along(dir).0 + r.along(dir).1).saturating_sub(held(tabs)))
        .min()
        .expect("a side borders its line");
    Ok((lo, hi))
}

/// Moves only `split`'s line, to `at` clamped by [`bounds`]; where no line
/// holds both sides (`lo > hi`), it stays.
pub fn resize(
    tree: &Tree,
    split: u32,
    at: u8,
    least: impl Fn(PaneId) -> Least,
) -> Result<Tree, TreeError> {
    let (lo, hi) = bounds(tree, split, least)?;
    let mut out = tree.clone();
    if lo <= hi
        && let Some(Node::Split { at: line, .. }) = out.root.split_mut(split)
    {
        *line = at.clamp(lo, hi);
    }
    Ok(out)
}

/// Focuses `pane` and makes it its stack's active tab.
pub fn focus(tree: &Tree, pane: PaneId) -> Result<Tree, TreeError> {
    let mut out = tree.clone();
    let Some(Node::Stack { active, .. }) = out.root.stack_of_mut(pane) else {
        return Err(TreeError::UnknownPane(pane));
    };
    *active = pane;
    out.focused = pane;
    Ok(out)
}

/// The preset's tree with `ids[i]` alone in its `i`th stack depth-first
/// (row-major reading order, as the grid's presets numbered them); the
/// first is focused.
///
/// # Panics
/// When `ids` does not hold exactly `preset.slots()` panes.
#[must_use]
pub fn preset(preset: Preset, ids: &[PaneId], mut mint: impl FnMut() -> u32) -> Tree {
    assert_eq!(
        ids.len(),
        preset.slots(),
        "{preset:?} takes {} panes",
        preset.slots()
    );
    let half = LINES / 2;
    let mut cut = |dir: Dir, at: u8, a: Node, b: Node| Node::Split {
        id: mint(),
        dir,
        at,
        a: Box::new(a),
        b: Box::new(b),
    };
    let s = |i: usize| Node::stack(ids[i]);
    let root = match preset {
        Preset::Single => s(0),
        Preset::TwoCol => cut(Dir::Row, half, s(0), s(1)),
        Preset::TwoRow => cut(Dir::Col, half, s(0), s(1)),
        Preset::ThreeCol => {
            let right = cut(Dir::Row, 2 * LINES / 3, s(1), s(2));
            cut(Dir::Row, LINES / 3, s(0), right)
        }
        Preset::LeftMajorRightStacked => {
            let right = cut(Dir::Col, half, s(1), s(2));
            cut(Dir::Row, 2 * LINES / 3, s(0), right)
        }
        Preset::QuadGrid => {
            let top = cut(Dir::Row, half, s(0), s(1));
            let bottom = cut(Dir::Row, half, s(2), s(3));
            cut(Dir::Col, half, top, bottom)
        }
    };
    Tree {
        root,
        focused: ids[0],
    }
}

/// `set_layout`: the layout's panes in slot order fill the preset's slots,
/// then new panes from `mint` fill the rest; more panes than slots is
/// refused. Split ids are minted after the panes. Focus stays where it was.
pub fn fill(
    old: Option<&Tree>,
    shape: Preset,
    mut mint: impl FnMut() -> u32,
) -> Result<Tree, TreeError> {
    let mut ids = old.map_or_else(Vec::new, Tree::panes);
    if ids.len() > shape.slots() {
        return Err(TreeError::TooMany {
            panes: ids.len(),
            slots: shape.slots(),
        });
    }
    while ids.len() < shape.slots() {
        ids.push(mint());
    }
    let mut tree = preset(shape, &ids, &mut mint);
    if let Some(old) = old {
        tree.focused = old.focused;
    }
    Ok(tree)
}
