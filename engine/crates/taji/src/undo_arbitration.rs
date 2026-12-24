//! Cross-stack Cmd+Z arbitration.
//!
//! A pane has three undo scopes: the symbol's annotation set (per-Session,
//! per-symbol), the pane engine's chart-objects stack (indicators, legend
//! toggles) and its view's edits, the pane stack and the settings ([`PaneEdits`]). Their clocks are
//! uncoordinated; the process-global [`EditSeq`] is the total order that
//! decides which scope a Cmd+Z hits. Wired in `App::handle_undo_redo`; the
//! wire's `desk/<id>/undo` asks the same [`target`] whether one would act.
//!
//! Redo is linear: a pane's [`PaneEdits`] keeps the stamps its undos took, and
//! a redo replays only the last of them, while no scope has recorded an edit
//! since (the newest undoable stamp across the scopes is where the last step
//! left it). A new edit in any scope so ends the redo of every other.

use std::collections::HashMap;

use taji_chart_objects::{EditSeq, IndicatorRegistry, UndoAct};
use taji_pane_layout::{ChartSettings, Desk, ViewPane};
use taji_types::DeskId;

/// Each chart pane's view edits, by Desk and pane.
pub type Edits = HashMap<(DeskId, u32), PaneEdits>;

/// What the next undo or redo on a Desk acts on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// The Desk's last-interacted pane, a chart pane.
    pub pane: u32,
    pub symbol: taji_brokerage::Subject,
    pub scope: UndoScope,
    /// The step's stamp.
    pub seq: EditSeq,
}

/// The scope the next undo (or, with `redo`, redo) on `desk`'s last-interacted
/// pane hits; `None` when that pane is no chart pane or no scope has a candidate.
#[must_use]
pub fn target(desk: &Desk, edits: &Edits, redo: bool) -> Option<Target> {
    let grid = desk.layout.as_grid()?;
    let pane = grid.active_pane()?;
    let chart = grid.chart_pane(pane)?;
    let symbol = chart.binding().symbol.clone();
    let [mut annotations, mut objects, mut panes] = peeks(desk, edits, pane, redo)?;
    if redo {
        let next = edits
            .get(&(desk.id, pane))
            .filter(|e| e.top == live_top(desk, edits, pane))
            .and_then(|e| e.undone.last().copied());
        for seq in [&mut annotations, &mut objects, &mut panes] {
            *seq = seq.filter(|seq| Some(*seq) == next);
        }
    }
    let scope = arbitrate_undo_scope(redo, annotations, objects, panes)?;
    let seq = match scope {
        UndoScope::Annotations => annotations,
        UndoScope::PaneObjects => objects,
        UndoScope::Panes => panes,
    }?;
    Some(Target {
        pane,
        symbol,
        scope,
        seq,
    })
}

/// The stamps the next undo (or, with `redo`, redo) of `pane` would take in
/// each scope: annotations, pane objects, pane stack.
fn peeks(desk: &Desk, edits: &Edits, pane: u32, redo: bool) -> Option<[Option<EditSeq>; 3]> {
    let chart = desk.layout.as_grid()?.chart_pane(pane)?;
    let annotations = desk
        .annotations
        .get(&chart.binding().symbol)
        .and_then(|set| set.state.undo_stack.peek(redo).map(|e| e.seq));
    // The pane-objects stack is pane-scoped, not symbol-scoped: an indicator
    // recorded under the pane's previous symbol is still undoable here.
    let (undo_top, redo_next) = chart.chart_objects_undo_peek();
    let objects = if redo { redo_next } else { undo_top };
    let panes = edits.get(&(desk.id, pane)).and_then(|e| e.peek(redo));
    Some([annotations, objects, panes])
}

/// The newest stamp an undo of `pane` could take: it moves when an edit is
/// recorded in any scope.
fn live_top(desk: &Desk, edits: &Edits, pane: u32) -> Option<EditSeq> {
    peeks(desk, edits, pane, false)?.into_iter().flatten().max()
}

/// `(undo, redo)`: whether the next `chart/undo` and `chart/redo` would act.
#[must_use]
pub fn availability(desk: &Desk, edits: &Edits) -> (bool, bool) {
    (
        target(desk, edits, false).is_some(),
        target(desk, edits, true).is_some(),
    )
}

/// What a Desk's undo answer is about: the pane, and the stamps the next undo
/// and the next redo would act on. Two equal ones offer the same Cmd+Z.
pub type Identity = (u32, Option<EditSeq>, Option<EditSeq>);

/// `desk`'s [`Identity`]; `None` when neither undo nor redo would act.
#[must_use]
pub fn identity(desk: &Desk, edits: &Edits) -> Option<Identity> {
    let undo = target(desk, edits, false);
    let redo = target(desk, edits, true);
    let pane = undo.as_ref().or(redo.as_ref())?.pane;
    Some((pane, undo.map(|t| t.seq), redo.map(|t| t.seq)))
}

/// The Desk whose undo answer a `changed` frame at `path` may move: one on its
/// chart nodes or its layout, which holds the focus.
#[must_use]
pub fn moves_undo(path: &str) -> Option<&str> {
    let (desk, node) = path.strip_prefix("desk/")?.split_once('/')?;
    (node == "layout" || node == "chart" || node.starts_with("chart/")).then_some(desk)
}

/// One undo or redo on `desk`: the target it hit and the change in words.
/// `registry` restores an undone indicator removal. `None` when nothing acts
/// and when the step's inverse does not apply: the entry is spent either way,
/// but no change is claimed.
pub fn step(
    desk: &mut Desk,
    edits: &mut Edits,
    registry: Option<&dyn IndicatorRegistry>,
    redo: bool,
) -> Option<(Target, Option<UndoAct>)> {
    let target = target(desk, edits, redo)?;
    let top_before = live_top(desk, edits, target.pane);
    let mut applied = true;
    let act = match target.scope {
        UndoScope::Panes => {
            let (set, act) = edits.get_mut(&(desk.id, target.pane))?.step(redo)?;
            let view = desk.pane_views.entry(target.pane).or_default();
            match set {
                Viewed::Panes(panes) => view.panes = panes,
                Viewed::Settings(settings) => view.settings = *settings,
            }
            Some(act)
        }
        UndoScope::Annotations => {
            let set = desk.annotations.get_mut(&target.symbol)?;
            let act = set
                .state
                .undo_stack
                .peek(redo)
                .map(taji_chart_objects::UndoLogEntry::act);
            // Only indicator inverses need a registry, and indicators never
            // land on the annotation stack.
            let done = if redo {
                set.state.redo(None)
            } else {
                set.state.undo(None)
            };
            if let Err(e) = done {
                log::warn!("chart undo on {}'s drawings failed: {e}", target.symbol);
                applied = false;
            }
            act
        }
        UndoScope::PaneObjects => {
            let chart = desk.layout.as_grid()?.chart_pane(target.pane)?;
            let act = chart.chart_objects_undo_act(redo);
            let done = if redo {
                chart.redo_chart_objects(registry)
            } else {
                chart.undo_chart_objects(registry)
            };
            if let Err(e) = done {
                log::warn!("chart undo on pane {}'s objects failed: {e}", target.pane);
                applied = false;
            }
            act
        }
    };
    let top = live_top(desk, edits, target.pane);
    let pane = edits.entry((desk.id, target.pane)).or_default();
    if redo {
        pane.undone.pop();
    } else {
        // An edit recorded since the last step ended every redo before it.
        if pane.top != top_before {
            pane.undone.clear();
        }
        pane.undone.push(target.seq);
    }
    pane.top = top;
    applied.then_some((target, act))
}

/// Which scope the next undo/redo targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UndoScope {
    /// The symbol's `AnnotationSet` stack (drawn annotations).
    Annotations,
    /// The pane engine's chart-objects stack (indicators, visibility).
    PaneObjects,
    /// The chart's view edits: its pane stack (`view.panes`) and settings (`view.settings`).
    Panes,
}

/// Arbitrate one undo/redo across the scopes' candidate stamps.
///
/// - **Undo** targets the MOST RECENT mutation across the scopes — the
///   HIGHER [`EditSeq`] wins (LIFO across the union of the stacks).
/// - **Redo** replays forward in chronological order — the LOWER next-redo
///   [`EditSeq`] wins, so interleaved undos replay back in the exact order
///   they were originally applied.
/// - `None` = no scope has a candidate (no-op).
#[must_use]
pub fn arbitrate_undo_scope(
    redo: bool,
    annotations: Option<EditSeq>,
    pane_objects: Option<EditSeq>,
    panes: Option<EditSeq>,
) -> Option<UndoScope> {
    [
        (annotations, UndoScope::Annotations),
        (pane_objects, UndoScope::PaneObjects),
        (panes, UndoScope::Panes),
    ]
    .into_iter()
    .filter_map(|(seq, scope)| seq.map(|seq| (seq, scope)))
    .reduce(|a, b| if (b.0 > a.0) != redo { b } else { a })
    .map(|(_, scope)| scope)
}

/// What a view edit sets back: the pane stack or the settings.
#[derive(Debug, Clone, PartialEq)]
pub enum Viewed {
    Panes(Vec<ViewPane>),
    Settings(Box<ChartSettings>),
}

/// One view change: the stack or the settings before and after.
#[derive(Debug, Clone)]
struct PaneEdit {
    seq: EditSeq,
    before: Viewed,
    after: Viewed,
}

/// One chart pane's view undo and redo stacks.
#[derive(Debug, Default)]
pub struct PaneEdits {
    undo: Vec<PaneEdit>,
    redo: Vec<PaneEdit>,
    /// The stamps the pane's undos took across every scope, the next redo's last.
    undone: Vec<EditSeq>,
    /// [`live_top`] as the last step left it.
    top: Option<EditSeq>,
}

impl PaneEdits {
    pub fn record(&mut self, before: Viewed, after: Viewed) {
        if before == after {
            return;
        }
        if self.undo.len() == taji_chart_objects::UNDO_STACK_CAPACITY {
            self.undo.remove(0);
        }
        self.undo.push(PaneEdit {
            seq: EditSeq::mint(),
            before,
            after,
        });
        self.redo.clear();
        self.undone.clear();
    }

    #[must_use]
    pub fn peek(&self, redo: bool) -> Option<EditSeq> {
        let stack = if redo { &self.redo } else { &self.undo };
        stack.last().map(|e| e.seq)
    }

    /// Steps once: what to set and the change in words.
    pub fn step(&mut self, redo: bool) -> Option<(Viewed, UndoAct)> {
        let (from, to) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        let edit = from.pop()?;
        let set = if redo { &edit.after } else { &edit.before }.clone();
        let act = act(&edit.before, &edit.after);
        to.push(edit);
        Some((set, act))
    }
}

/// A view change in words, as `chart/undo` answers it.
fn act(before: &Viewed, after: &Viewed) -> UndoAct {
    let (Viewed::Panes(before), Viewed::Panes(after)) = (before, after) else {
        return UndoAct::EditSettings;
    };
    let flag = |f: fn(&ViewPane) -> bool, s: &[ViewPane]| s.iter().position(f);
    if flag(|p| p.maximized, before) != flag(|p| p.maximized, after) {
        return if after.iter().any(|p| p.maximized) {
            UndoAct::MaximizePane
        } else {
            UndoAct::RestorePane
        };
    }
    if before.iter().filter(|p| p.collapsed).count() != after.iter().filter(|p| p.collapsed).count()
    {
        return if after.iter().filter(|p| p.collapsed).count()
            > before.iter().filter(|p| p.collapsed).count()
        {
            UndoAct::CollapsePane
        } else {
            UndoAct::RestorePane
        };
    }
    let order = |s: &[ViewPane]| {
        s.iter()
            .map(|p| (p.main, p.indicators.clone()))
            .collect::<Vec<_>>()
    };
    if order(before) != order(after) {
        let mut a = order(before);
        let mut b = order(after);
        a.sort();
        b.sort();
        return if a == b {
            UndoAct::MovePane
        } else {
            UndoAct::MoveIndicator
        };
    }
    if before.iter().map(|p| p.log).ne(after.iter().map(|p| p.log)) {
        return UndoAct::LogScale;
    }
    UndoAct::ResizePane
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_takes_the_newest_stamp_of_the_three_scopes_and_redo_the_oldest() {
        for (case, redo, annotations, pane_objects, panes, want) in [
            (
                "undo, an indicator added after the annotation",
                false,
                Some(5),
                Some(9),
                None,
                Some(UndoScope::PaneObjects),
            ),
            (
                "undo, an annotation drawn after the indicator",
                false,
                Some(12),
                Some(9),
                None,
                Some(UndoScope::Annotations),
            ),
            (
                "redo, the annotation first",
                true,
                Some(5),
                Some(9),
                None,
                Some(UndoScope::Annotations),
            ),
            (
                "redo, the indicator first",
                true,
                Some(12),
                Some(9),
                None,
                Some(UndoScope::PaneObjects),
            ),
            (
                "undo, annotations alone",
                false,
                Some(3),
                None,
                None,
                Some(UndoScope::Annotations),
            ),
            (
                "undo, pane objects alone",
                false,
                None,
                Some(3),
                None,
                Some(UndoScope::PaneObjects),
            ),
            (
                "redo, pane objects alone",
                true,
                None,
                Some(3),
                None,
                Some(UndoScope::PaneObjects),
            ),
            ("undo, no candidate", false, None, None, None, None),
            ("redo, no candidate", true, None, None, None, None),
            (
                "undo, the pane stack newest",
                false,
                Some(5),
                Some(9),
                Some(11),
                Some(UndoScope::Panes),
            ),
            (
                "redo, the pane stack oldest",
                true,
                Some(5),
                Some(9),
                Some(3),
                Some(UndoScope::Panes),
            ),
        ] {
            assert_eq!(
                arbitrate_undo_scope(
                    redo,
                    annotations.map(EditSeq),
                    pane_objects.map(EditSeq),
                    panes.map(EditSeq)
                ),
                want,
                "{case}"
            );
        }
    }

    #[test]
    fn chart_and_layout_frames_move_undo() {
        assert_eq!(moves_undo("desk/7/chart/2/objects"), Some("7"));
        assert_eq!(moves_undo("desk/7/chart"), Some("7"));
        assert_eq!(moves_undo("desk/7/layout"), Some("7"));
        assert_eq!(moves_undo("desk/7/undo"), None, "never frames itself");
        assert_eq!(moves_undo("desk/7/notes"), None);
        assert_eq!(moves_undo("trading/a/orders"), None);
    }

    fn pane(main: bool, id: &str, share: f64) -> ViewPane {
        ViewPane {
            main,
            indicators: if id.is_empty() {
                vec![]
            } else {
                vec![id.into()]
            },
            share,
            collapsed: false,
            maximized: false,
            log: false,
        }
    }

    #[test]
    fn a_view_edit_undoes_and_redoes_in_words() {
        let start = vec![
            pane(true, "", 2.0),
            pane(false, "rsi", 1.0),
            pane(false, "vol", 1.0),
        ];
        let moved = vec![
            pane(true, "", 2.0),
            pane(false, "vol", 1.0),
            pane(false, "rsi", 1.0),
        ];
        let mut resized = moved.clone();
        resized[1].share = 0.5;
        let mut edits = PaneEdits::default();
        let p = Viewed::Panes;
        edits.record(p(start.clone()), p(moved.clone()));
        edits.record(p(moved.clone()), p(resized.clone()));
        assert_eq!(
            edits.step(false),
            Some((p(moved.clone()), UndoAct::ResizePane))
        );
        assert_eq!(
            edits.step(false),
            Some((p(start.clone()), UndoAct::MovePane))
        );
        assert_eq!(edits.step(false), None);
        assert_eq!(edits.step(true), Some((p(moved), UndoAct::MovePane)));
        assert!(edits.peek(true).is_some());
        let mut max = start.clone();
        max[2].maximized = true;
        edits.record(p(start), p(max));
        assert!(edits.peek(true).is_none(), "a new edit clears redo");
        assert_eq!(
            edits.step(false).map(|(_, act)| act),
            Some(UndoAct::MaximizePane)
        );
        let plain = vec![pane(true, "", 2.0), pane(false, "rsi", 1.0)];
        let mut logged = plain.clone();
        logged[1].log = true;
        edits.record(p(plain), p(logged));
        assert_eq!(
            edits.step(false).map(|(_, act)| act),
            Some(UndoAct::LogScale)
        );

        let before = ChartSettings::default();
        let mut after = before.clone();
        after.grid_v = false;
        after.body = false;
        let mut edits = PaneEdits::default();
        edits.record(
            Viewed::Settings(Box::new(before.clone())),
            Viewed::Settings(Box::new(after)),
        );
        assert_eq!(
            edits.step(false),
            Some((Viewed::Settings(Box::new(before)), UndoAct::EditSettings)),
            "a settings change is one step back to the settings before it"
        );
        assert_eq!(edits.step(false), None, "and no second step");
    }
}
