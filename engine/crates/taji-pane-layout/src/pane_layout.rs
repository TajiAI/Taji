use std::collections::HashMap;

use taji_chart::{DirtyReasons, Pane, PaneEvent, PaneId, Rect};
use taji_chart_objects::{Annotation, AnnotationScope, AnnotationSet, ChartObject};

use crate::error::{PaneLayoutError, Result};
use crate::persist::PaneKindRecord;
use crate::tree::{self, Position, Preset, Tree, TreeError};

/// A pane that is not a chart: the window draws its kind's body, and the
/// kernel holds nothing for it but the kind and its props.
pub struct KindPane {
    pub id: PaneId,
    pub kind: PaneKindRecord,
    /// The kind's own settings, whole; null for a kind with none.
    pub props: serde_json::Value,
    /// Why this Taji cannot read `props`: no reader is served them, every
    /// writer keeps them. In memory alone, worked out at each load.
    pub unread: Option<String>,
}

impl Pane for KindPane {
    fn id(&self) -> PaneId {
        self.id
    }
    fn version(&self) -> u64 {
        0
    }
    fn handle_event(&mut self, _event: &PaneEvent) -> DirtyReasons {
        DirtyReasons::empty()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

/// Scope- + visibility-filter a symbol's [`AnnotationSet`] for one chart pane
/// as a borrowed `&dyn ChartObject` slice.
///
/// Inclusion rule — an annotation shows on this pane iff `visible == true`
/// AND its scope is one of:
/// - [`AnnotationScope::Desk`] / [`AnnotationScope::Global`] — shared across
///   every pane in the desk (and globally); shows on this pane regardless of
///   `pane_id`. This is what lets a Desk-scoped line render on BOTH same-symbol
///   panes (multi-pane sharing).
/// - [`AnnotationScope::Pane { pane_id }`] — pane-private; shows ONLY when
///   `pane_id == this_pane_id`. A `Pane{P2}` annotation is excluded from P1.
///
/// `None` set (non-chart pane, or a symbol with no annotations yet) → empty.
/// `#[non_exhaustive]` on `AnnotationScope` is handled by the explicit two
/// `matches!` checks (no wildcard fall-through that would silently include a
/// future variant) — a new scope variant defaults to "not shown" until it's
/// taught here, which is the safe default.
///
/// The returned `Vec` borrows from `set.state.objects`.
#[must_use]
pub fn filter_annotations_for_pane(
    set: Option<&AnnotationSet>,
    this_pane_id: u32,
) -> Vec<&dyn ChartObject> {
    let Some(set) = set else {
        return Vec::new();
    };
    set.state
        .objects
        .values()
        .filter_map(|obj| {
            let ann = obj.as_any().downcast_ref::<Annotation>()?;
            annotation_shows_on_pane(ann, this_pane_id).then_some(obj.as_ref() as &dyn ChartObject)
        })
        .collect()
}

/// Shared scope- + visibility-inclusion predicate for one annotation on one
/// pane. Factored out of
/// [`filter_annotations_for_pane`] so every per-pane annotation slice applies
/// the IDENTICAL rule.
///
/// An annotation shows on `this_pane_id` iff `visible == true` AND its scope is
/// [`AnnotationScope::Desk`] / [`AnnotationScope::Global`] (shared) OR
/// [`AnnotationScope::Pane { pane_id }`] with `pane_id == this_pane_id`. The two
/// `matches!` checks are exhaustive against the current scope variants with no
/// wildcard fall-through, so a future `#[non_exhaustive]` scope variant defaults
/// to "not shown" until taught here (the safe default).
#[must_use]
pub fn annotation_shows_on_pane(ann: &Annotation, this_pane_id: u32) -> bool {
    if !ann.visible {
        return false;
    }
    matches!(ann.scope, AnnotationScope::Desk | AnnotationScope::Global)
        || matches!(ann.scope, AnnotationScope::Pane { pane_id } if pane_id == this_pane_id)
}

/// A layout's panes: the split tree that places them on the canvas, the popup
/// beside it, and every pane's object, each sized to its share of the bounds.
pub struct PaneLayout {
    /// Every pane, the tree's and the popup. `Box<dyn Pane>` because impls are
    /// heterogeneous; dropping one ends its pipeline subscription.
    panes: HashMap<PaneId, Box<dyn Pane>>,
    /// `None` is the empty canvas.
    tree: Option<Tree>,
    /// A pane in `panes` that is in no stack.
    popup: Option<PaneId>,
    /// Each tree pane's rectangle of `cached_window_bounds`, physical pixels;
    /// a stack's tabs share their stack's.
    cached_layout_rects: HashMap<PaneId, Rect>,
    /// `None` until the first `on_window_resized`; until then no pane is
    /// sized and no point hits a pane.
    cached_window_bounds: Option<Rect>,
}

impl PaneLayout {
    /// An empty canvas with no panes.
    #[must_use]
    pub fn create() -> Self {
        Self {
            panes: HashMap::new(),
            tree: None,
            popup: None,
            cached_layout_rects: HashMap::new(),
            cached_window_bounds: None,
        }
    }

    /// A restored layout: `panes` hold exactly the tree's and the popup's ids.
    pub(crate) fn from_parts(
        panes: HashMap<PaneId, Box<dyn Pane>>,
        tree: Option<Tree>,
        popup: Option<PaneId>,
    ) -> Self {
        Self {
            panes,
            tree,
            popup,
            ..Self::create()
        }
    }

    // ── Pane insertion and access ──────────────────────────────────────

    /// Insert a pane at the caller-minted `id` without placing it; a verb or
    /// [`Self::set_workspace_layout`] places it. Panics on a duplicate id:
    /// ids come from one counter, so a duplicate is a mint bug.
    pub fn insert_pane_with<F>(&mut self, id: PaneId, build: F)
    where
        F: FnOnce(PaneId) -> Box<dyn Pane>,
    {
        use std::collections::hash_map::Entry;
        match self.panes.entry(id) {
            Entry::Vacant(slot) => {
                slot.insert(build(id));
            }
            Entry::Occupied(_) => panic!(
                "invariant: PaneId {id} already present in PaneLayout — duplicate \
                 mint or DnD reuse without remove"
            ),
        }
    }

    /// Borrow a pane by id. Returns `None` for unknown ids.
    #[must_use]
    pub fn pane(&self, id: PaneId) -> Option<&dyn Pane> {
        self.panes.get(&id).map(std::convert::AsRef::as_ref)
    }

    /// Typed accessor for data ingestion, which is not a `PaneEvent`. Returns
    /// `Some(&mut ChartPane)` iff the pane at `id` is a `ChartPane`, downcast
    /// via the `Any` supertrait, so `ChartEngine::{set_data, append_bar,
    /// update_bar}` callers quarantine the downcast here. Auto-bumps
    /// `ChartPane.version` via `ChartEngineGuard`'s Drop impl.
    pub fn chart_pane_mut(&mut self, id: PaneId) -> Option<&mut taji_chart::ChartPane> {
        self.panes
            .get_mut(&id)
            .and_then(|b| b.as_any_mut().downcast_mut::<taji_chart::ChartPane>())
    }

    /// Read-only typed accessor. Mirrors `chart_pane_mut` for immutable reads
    /// that must not bump version.
    #[must_use]
    pub fn chart_pane(&self, id: PaneId) -> Option<&taji_chart::ChartPane> {
        self.panes
            .get(&id)
            .and_then(|b| b.as_any().downcast_ref::<taji_chart::ChartPane>())
    }

    /// The kind of the pane at `id`: a [`taji_chart::ChartPane`] is `Chart`,
    /// a [`KindPane`] its own. `None` for an unknown id or any other pane.
    #[must_use]
    pub fn pane_kind(&self, id: PaneId) -> Option<PaneKindRecord> {
        let pane = self.panes.get(&id)?.as_any();
        if pane.is::<taji_chart::ChartPane>() {
            return Some(PaneKindRecord::Chart);
        }
        pane.downcast_ref::<KindPane>().map(|k| k.kind.clone())
    }

    /// Swap the pane at `id` for `pane`, same id and place; the old one is
    /// answered for the caller to tear down. `None` (and `pane` dropped) for
    /// an unknown id.
    pub fn replace_pane(&mut self, id: PaneId, pane: Box<dyn Pane>) -> Option<Box<dyn Pane>> {
        let slot = self.panes.get_mut(&id)?;
        Some(std::mem::replace(slot, pane))
    }

    /// Every pane, the popup included. Order is unspecified (HashMap-backed);
    /// sort by `id` for a deterministic order.
    pub fn panes_iter(&self) -> impl Iterator<Item = (PaneId, &dyn Pane)> + '_ {
        self.panes.iter().map(|(id, pane)| (*id, pane.as_ref()))
    }

    // ── The tree ───────────────────────────────────────────────────────

    /// `None` while the canvas is empty.
    #[must_use]
    pub fn tree(&self) -> Option<&Tree> {
        self.tree.as_ref()
    }

    #[must_use]
    pub fn popup(&self) -> Option<PaneId> {
        self.popup
    }

    /// The tree's panes in slot order (stacks depth-first, tabs in order);
    /// not the popup.
    #[must_use]
    pub fn pane_ids(&self) -> Vec<PaneId> {
        self.tree.as_ref().map_or_else(Vec::new, Tree::panes)
    }

    /// The focused pane, the one chrome and pane-less verbs target; `None`
    /// while the canvas is empty.
    #[must_use]
    pub fn active_pane(&self) -> Option<PaneId> {
        self.tree.as_ref().map(|t| t.focused)
    }

    /// Focus `id` and make it its stack's active tab.
    ///
    /// # Errors
    /// [`TreeError::UnknownPane`] for a pane in no stack.
    pub fn set_active_pane(&mut self, id: PaneId) -> Result<()> {
        let tree = self.tree.as_ref().ok_or(TreeError::UnknownPane(id))?;
        let next = tree::focus(tree, id)?;
        self.tree = Some(next);
        Ok(())
    }

    /// The ONE chart pane a **pane-less** window-chrome verb means — a verb
    /// typed into a surface that belongs to the window rather than to any pane,
    /// so it arrives with no pane in hand and something has to choose one.
    /// Its live consumer is the timezone picker's target, chosen once when that
    /// picker opens; the consumer list lives in `taji_chart::time_format`'s
    /// module doc alone.
    ///
    /// `focused` when it names a live chart pane, else `primary` when it does,
    /// else `None`: the desk holds no chart pane. Pure in both arguments; it
    /// reads only the pane map.
    #[must_use]
    pub fn focused_chart_pane_or_primary(
        &self,
        focused: Option<PaneId>,
        primary: Option<PaneId>,
    ) -> Option<PaneId> {
        focused
            .filter(|id| self.chart_pane(*id).is_some())
            .or_else(|| primary.filter(|id| self.chart_pane(*id).is_some()))
    }

    /// Install `tree` over panes already inserted. Answers the panes a
    /// changed rectangle dirtied.
    ///
    /// # Errors
    /// [`PaneLayoutError::LayoutReferencesUnknownPane`] for a pane of `tree`
    /// that was never inserted.
    pub fn set_workspace_layout(&mut self, tree: Tree) -> Result<HashMap<PaneId, DirtyReasons>> {
        if let Some(&id) = tree.panes().iter().find(|id| !self.panes.contains_key(id)) {
            return Err(PaneLayoutError::LayoutReferencesUnknownPane(id));
        }
        Ok(self.install(Some(tree)))
    }

    /// `set_layout`: the preset's tree, the layout's panes filling its slots
    /// in slot order and `make_pane` the rest; more panes than slots is
    /// refused. `mint` draws the new pane ids, then the split ids. The popup
    /// stays.
    ///
    /// # Errors
    /// [`TreeError::TooMany`].
    pub fn set_preset(
        &mut self,
        preset: Preset,
        mint: impl FnMut() -> u32,
        mut make_pane: impl FnMut(PaneId) -> Box<dyn Pane>,
    ) -> Result<()> {
        let next = tree::fill(self.tree.as_ref(), preset, mint)?;
        let old = self.pane_ids();
        for id in next.panes().into_iter().filter(|id| !old.contains(id)) {
            self.insert_pane_with(id, &mut make_pane);
        }
        self.install(Some(next));
        Ok(())
    }

    /// Whether `set_preset(preset)` would leave every pane in a slot spanning
    /// its least size, a pane held as of its kind and slot `s` as of `kinds`'
    /// kind for `s`. A new pane is a chart, which every slot spans.
    ///
    /// # Errors
    /// [`TreeError::NoRoom`]; [`TreeError::TooMany`].
    pub fn preset_has_room(&self, preset: Preset, kinds: &[(usize, PaneKindRecord)]) -> Result<()> {
        // Ids no pane holds, for the panes the preset would add.
        let mut fresh = u32::MAX;
        let next = tree::fill(self.tree.as_ref(), preset, || {
            fresh -= 1;
            fresh
        })?;
        let rects = tree::rects(&next);
        for (slot, id) in next.panes().into_iter().enumerate() {
            let least = kinds
                .iter()
                .find(|(s, _)| *s == slot)
                .map_or_else(|| self.least(id), |(_, kind)| kind.least());
            if !rects.panes[&id].spans(least) {
                return Err(TreeError::NoRoom.into());
            }
        }
        Ok(())
    }

    /// Whether `id`, taken as of `kind`, still fits its stack. The popup has
    /// no stack and always does.
    ///
    /// # Errors
    /// [`TreeError::NoRoom`].
    pub fn has_room_as(&self, id: PaneId, kind: &PaneKindRecord) -> Result<()> {
        let rect = self
            .tree
            .as_ref()
            .and_then(|t| tree::rects(t).panes.get(&id).copied());
        match rect {
            Some(rect) if !rect.spans(kind.least()) => Err(TreeError::NoRoom.into()),
            _ => Ok(()),
        }
    }

    /// Place the new pane `id`, of `kind`, at `position` against `anchor`;
    /// with none, at [`tree::place`]'s default place. On an empty canvas it is
    /// the root. It is focused.
    ///
    /// # Errors
    /// [`TreeError::NoRoom`]; [`TreeError::UnknownPane`] for an anchor in no
    /// stack. Nothing is built on an error.
    pub fn add_pane<F>(
        &mut self,
        id: PaneId,
        kind: &PaneKindRecord,
        anchor: Option<PaneId>,
        position: Position,
        mint: impl FnMut() -> u32,
        make_pane: F,
    ) -> Result<PaneId>
    where
        F: FnOnce(PaneId) -> Box<dyn Pane>,
    {
        let next = {
            let least = self.least_with(id, kind);
            match (&self.tree, anchor) {
                (Some(tree), Some(anchor)) => tree::split(tree, anchor, id, position, mint, least)?,
                (Some(tree), None) => tree::place(tree, id, position, mint, least)?,
                (None, Some(anchor)) => return Err(TreeError::UnknownPane(anchor).into()),
                (None, None) => Tree::single(id),
            }
        };
        self.insert_pane_with(id, make_pane);
        self.install(Some(next));
        Ok(id)
    }

    /// Move `pane` (a tree pane or the popup) to `position` against `anchor`,
    /// as [`tree::shift`] moves a tree pane and [`tree::split`] places the
    /// popup; with none, at [`tree::place`]'s default place.
    ///
    /// # Errors
    /// [`TreeError::UnknownPane`] for a pane or anchor not in the layout;
    /// [`TreeError::NoRoom`]. Nothing changes on an error.
    pub fn move_pane(
        &mut self,
        pane: PaneId,
        anchor: Option<PaneId>,
        position: Position,
        mint: impl FnMut() -> u32,
    ) -> Result<()> {
        let from_popup = self.popup == Some(pane);
        let least = |id: PaneId| self.least(id);
        let next = match &self.tree {
            None if from_popup && anchor.is_none() => Tree::single(pane),
            None => return Err(TreeError::UnknownPane(anchor.unwrap_or(pane)).into()),
            Some(tree) => match (from_popup, anchor) {
                (true, Some(anchor)) => tree::split(tree, anchor, pane, position, mint, least)?,
                (true, None) => tree::place(tree, pane, position, mint, least)?,
                (false, Some(anchor)) => tree::shift(tree, pane, anchor, position, mint, least)?,
                (false, None) => tree::shift_place(tree, pane, position, mint, least)?,
            },
        };
        if from_popup {
            self.popup = None;
        }
        self.install(Some(next));
        Ok(())
    }

    /// The fewest lines `id` spans: its kind's [`PaneKindRecord::least`],
    /// else [`tree::MIN`].
    #[must_use]
    pub fn least(&self, id: PaneId) -> tree::Least {
        self.pane_kind(id)
            .map_or_else(|| tree::any_least(id), |kind| kind.least())
    }

    /// [`Self::least`], `id` taken as of `kind` before it is inserted.
    fn least_with<'a>(
        &'a self,
        id: PaneId,
        kind: &'a PaneKindRecord,
    ) -> impl Fn(PaneId) -> tree::Least + 'a {
        move |p| {
            if p == id { kind.least() } else { self.least(p) }
        }
    }

    /// Move `split`'s line to `at`, clamped so each stack beside it keeps
    /// its kinds' [`Self::least`] lines, as [`tree::resize`].
    ///
    /// # Errors
    /// [`TreeError::UnknownSplit`].
    pub fn resize(&mut self, split: u32, at: u8) -> Result<()> {
        let tree = self.tree.as_ref().ok_or(TreeError::UnknownSplit(split))?;
        let next = tree::resize(tree, split, at, |id| self.least(id))?;
        self.install(Some(next));
        Ok(())
    }

    /// Close `id`, a tree pane or the popup; dropping it ends its
    /// subscription. A stack left empty collapses; the last tree pane leaves
    /// the canvas empty.
    ///
    /// # Errors
    /// [`TreeError::UnknownPane`] for a pane not in the layout.
    pub fn close_pane(&mut self, id: PaneId) -> Result<()> {
        if self.popup == Some(id) {
            self.popup = None;
        } else {
            let tree = self.tree.as_ref().ok_or(TreeError::UnknownPane(id))?;
            let next = tree::take(tree, id)?;
            self.install(next);
        }
        self.panes.remove(&id);
        Ok(())
    }

    /// `popup {kind}`: a popup of `kind` is answered; else a pane of `kind` in
    /// the tree (the focused one first) is focused and answered; with no
    /// popup, `make` builds one. Never closes a pane.
    ///
    /// # Errors
    /// [`PaneLayoutError::PopupOpen`] while a pane of another kind is the popup.
    pub fn popup_pane(
        &mut self,
        kind: &PaneKindRecord,
        make: impl FnOnce() -> (PaneId, Box<dyn Pane>),
    ) -> Result<PaneId> {
        if let Some(id) = self
            .popup
            .filter(|&id| self.pane_kind(id).as_ref() == Some(kind))
        {
            return Ok(id);
        }
        let placed = self.tree.as_ref().and_then(|tree| {
            std::iter::once(tree.focused)
                .chain(tree.panes())
                .find(|&id| self.pane_kind(id).as_ref() == Some(kind))
        });
        if let Some(id) = placed {
            self.set_active_pane(id)?;
            return Ok(id);
        }
        self.open_popup(make)
    }

    /// The popup `make` builds, whatever the tree holds.
    ///
    /// # Errors
    /// [`PaneLayoutError::PopupOpen`] while there is one; nothing is built.
    pub fn open_popup(&mut self, make: impl FnOnce() -> (PaneId, Box<dyn Pane>)) -> Result<PaneId> {
        if self.popup.is_some() {
            return Err(PaneLayoutError::PopupOpen);
        }
        let (id, pane) = make();
        self.insert_pane_with(id, |_| pane);
        self.popup = Some(id);
        Ok(id)
    }

    // ── Pixels ─────────────────────────────────────────────────────────

    /// The tree pane drawn under a window-space point, physical pixels (an
    /// inactive tab is under its stack's active one). `None` before the
    /// first `on_window_resized`.
    #[must_use]
    pub fn pane_id_at_position(&self, px: f32, py: f32) -> Option<PaneId> {
        let tree = self.tree.as_ref()?;
        tree.panes().into_iter().find(|&id| {
            tree.stack(id).is_some_and(|(_, active)| active == id)
                && self
                    .cached_layout_rects
                    .get(&id)
                    .is_some_and(|r| r.contains(px, py))
        })
    }

    /// Cached full-window bounds (physical pixels), or `None` before the
    /// first `on_window_resized`.
    #[must_use]
    pub fn window_bounds(&self) -> Option<Rect> {
        self.cached_window_bounds
    }

    /// Size every tree pane to its share of `new_bounds`; answers the panes a
    /// changed rectangle dirtied. A no-op on unchanged bounds, so a caller may
    /// run it every pass.
    pub fn on_window_resized(&mut self, new_bounds: Rect) -> HashMap<PaneId, DirtyReasons> {
        if self.cached_window_bounds == Some(new_bounds) {
            return HashMap::new();
        }
        self.cached_window_bounds = Some(new_bounds);
        self.recompute_and_dispatch_resizes()
    }

    fn install(&mut self, tree: Option<Tree>) -> HashMap<PaneId, DirtyReasons> {
        self.tree = tree;
        self.recompute_and_dispatch_resizes()
    }

    /// Recompute each tree pane's pixel rectangle and send
    /// `PaneEvent::Resize` to each whose rectangle changed and that
    /// subscribes to it.
    fn recompute_and_dispatch_resizes(&mut self) -> HashMap<PaneId, DirtyReasons> {
        let mut dirty = HashMap::new();
        let Some(bounds) = self.cached_window_bounds else {
            return dirty;
        };
        let new_rects: HashMap<PaneId, Rect> = self.tree.as_ref().map_or_else(HashMap::new, |t| {
            tree::rects(t)
                .panes
                .into_iter()
                .map(|(id, r)| (id, pixels(bounds, r)))
                .collect()
        });
        for (pane_id, rect) in &new_rects {
            if self.cached_layout_rects.get(pane_id) == Some(rect) {
                continue;
            }
            if let Some(pane) = self.panes.get_mut(pane_id) {
                let event = PaneEvent::Resize(*rect);
                if pane.subscribes_to(&event) {
                    let reasons = pane.handle_event(&event);
                    if !reasons.is_empty() {
                        dirty.insert(*pane_id, reasons);
                    }
                }
            }
        }
        self.cached_layout_rects = new_rects;
        dirty
    }
}

/// A canvas rectangle as a share of `bounds`.
fn pixels(bounds: Rect, r: tree::Rect) -> Rect {
    let x = bounds.width / f32::from(tree::LINES);
    let y = bounds.height / f32::from(tree::LINES);
    Rect::new(
        bounds.x + f32::from(r.x) * x,
        bounds.y + f32::from(r.y) * y,
        f32::from(r.w) * x,
        f32::from(r.h) * y,
    )
}
