//! A desk's answers: the panes an agent's reply opens, floating over the
//! desk and held outside every grid, so a named layout's copy, pick and shelve
//! never see one. The shown answer is the one focused last; the ninth ends the
//! least recently focused, both by the order of focus, which seconds alone
//! cannot tell within one; an answer ends [`LIFE_S`] after it was last focused
//! unless it is kept, which docks it as an ordinary pane.

use serde::{Deserialize, Serialize};
use taji_chart::PaneId;
use taji_types::DeskId;

use crate::desk::{Desk, Desks, mint};
use crate::error::PaneLayoutError;
use crate::pane_layout::KindPane;
use crate::persist::PaneKindRecord;
use crate::tree::{Position, TreeError};
pub use taji_chart_objects::agent_dto::{Lease, LeaseLayer};

/// The most answers a desk holds.
pub const HELD: usize = 8;

/// Seconds an answer lives after it was last focused.
pub const LIFE_S: i64 = 86_400;

/// One answer: a pane in no layout, under an id from the desks' counter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    pub pane_id: u32,
    pub kind: PaneKindRecord,
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub props: serde_json::Value,
    /// The agent thread that asked, where the wire knows it.
    pub chat: Option<String>,
    /// When it was opened, UTC seconds; the strip's order.
    pub at_utc: i64,
    /// When it was last focused, UTC seconds; the sweep reads it.
    pub last_focus_utc: i64,
    /// Its place in the desk's order of focus, greater later; the greatest is
    /// shown. A record from before it holds 0, ordered by `last_focus_utc`.
    #[serde(default)]
    pub focus_seq: u64,
    pub lease: Option<Lease>,
    /// How many times a draft was revised in it, its code being no value here;
    /// in memory alone, as a draft is.
    #[serde(skip)]
    pub redrawn: u32,
    /// As [`KindPane::unread`].
    #[serde(skip)]
    pub unread: Option<String>,
}

/// The answer of `answers` focused last.
#[must_use]
pub fn shown(answers: &[Answer]) -> Option<u32> {
    answers
        .iter()
        .max_by_key(|a| a.focused())
        .map(|a| a.pane_id)
}

impl Answer {
    /// Its place in the order of focus.
    fn focused(&self) -> (u64, i64) {
        (self.focus_seq, self.last_focus_utc)
    }
}

/// The next place in `answers`' order of focus.
fn next_focus(answers: &[Answer]) -> u64 {
    answers.iter().map(|a| a.focus_seq).max().unwrap_or(0) + 1
}

impl Desk {
    /// The answer focused last.
    #[must_use]
    pub fn shown(&self) -> Option<u32> {
        shown(&self.answers)
    }

    /// Stamp answer `pane` focused at `now`; `false` for an id that is no
    /// answer.
    pub fn answer_focus(&mut self, pane: u32, now: i64) -> bool {
        let seq = next_focus(&self.answers);
        let Some(answer) = self.answers.iter_mut().find(|a| a.pane_id == pane) else {
            return false;
        };
        answer.last_focus_utc = now;
        answer.focus_seq = seq;
        true
    }

    /// End answer `pane`.
    pub fn answer_end(&mut self, pane: u32) -> Option<Answer> {
        let at = self.answers.iter().position(|a| a.pane_id == pane)?;
        Some(self.answers.remove(at))
    }

    /// End every answer last focused [`LIFE_S`] or more before `now`.
    pub fn sweep(&mut self, now: i64) -> Vec<Answer> {
        self.answers
            .extract_if(.., |a| now - a.last_focus_utc >= LIFE_S)
            .collect()
    }
}

impl Desks {
    /// Open an answer on desk `desk` under a minted id, shown; with [`HELD`]
    /// held, the least recently focused ends first and is answered beside it.
    ///
    /// # Errors
    /// [`PaneLayoutError::NoActivePane`] for a desk not held.
    pub fn answer_add(
        &mut self,
        desk: DeskId,
        kind: PaneKindRecord,
        props: serde_json::Value,
        chat: Option<String>,
        lease: Option<Lease>,
        now: i64,
    ) -> Result<(u32, Option<Answer>), PaneLayoutError> {
        let (desk, next) = self.desk_and_counter(desk)?;
        let ended = (desk.answers.len() >= HELD)
            .then(|| (0..desk.answers.len()).min_by_key(|&i| desk.answers[i].focused()))
            .flatten()
            .map(|at| desk.answers.remove(at));
        let pane_id = mint(next);
        let focus_seq = next_focus(&desk.answers);
        desk.answers.push(Answer {
            pane_id,
            kind,
            props,
            chat,
            at_utc: now,
            last_focus_utc: now,
            focus_seq,
            lease,
            redrawn: 0,
            unread: None,
        });
        Ok((pane_id, ended))
    }

    /// Dock answer `pane` on desk `desk` as a [`KindPane`] under its own id,
    /// placed as [`Desk::add_pane`] places one; answers the answer, whose
    /// lease is the caller's to bind. Nothing changes on an error.
    ///
    /// # Errors
    /// [`PaneLayoutError::NoActivePane`] for a desk not held;
    /// [`TreeError::UnknownPane`] for an id that is no answer; see
    /// [`Desk::add_pane`].
    pub fn answer_keep(
        &mut self,
        desk: DeskId,
        pane: u32,
        anchor: Option<PaneId>,
        position: Position,
    ) -> Result<Answer, PaneLayoutError> {
        let (desk, next) = self.desk_and_counter(desk)?;
        let at = (desk.answers.iter().position(|a| a.pane_id == pane))
            .ok_or(TreeError::UnknownPane(pane))?;
        let (kind, props, unread) = (
            desk.answers[at].kind.clone(),
            desk.answers[at].props.clone(),
            desk.answers[at].unread.clone(),
        );
        desk.add_pane(
            pane,
            &kind.clone(),
            anchor,
            position,
            || mint(next),
            |id| {
                Box::new(KindPane {
                    id,
                    kind,
                    props,
                    unread,
                })
            },
        )?;
        Ok(desk.answers.remove(at))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use serde_json::json;
    use taji_chart::Pane;

    use super::*;
    use crate::pane_layout::PaneLayout;
    use crate::persist::{PaneRecord, ShelvedLayout, capture, capture_shelf};
    use crate::tree::Tree;

    const T0: i64 = 1_800_000_000;
    const CARD: fn() -> PaneKindRecord = || PaneKindRecord::Plugin("taji.card".into());

    /// One desk holding one notes pane, active.
    fn desks() -> (Desks, DeskId) {
        let mut desks = Desks::empty();
        let id = desks.mint_pane_id();
        let mut grid = PaneLayout::create();
        grid.insert_pane_with(id, |id| {
            Box::new(KindPane {
                id,
                kind: PaneKindRecord::Notes,
                props: serde_json::Value::Null,
                unread: None,
            })
        });
        grid.set_workspace_layout(Tree::single(id))
            .expect("one pane");
        let desk = desks
            .add_below_active(grid)
            .expect("a desk joins an empty stack");
        (desks, desk)
    }

    fn add(desks: &mut Desks, desk: DeskId, now: i64) -> u32 {
        desks
            .answer_add(desk, CARD(), json!({"study": "s1"}), None, None, now)
            .expect("the desk is held")
            .0
    }

    fn desk(desks: &Desks, id: DeskId) -> &Desk {
        desks.all().iter().find(|d| d.id == id).expect("held")
    }

    fn panes_of(records: &[PaneRecord]) -> HashMap<u32, Box<dyn Pane>> {
        records
            .iter()
            .map(|r| {
                let pane: Box<dyn Pane> = Box::new(KindPane {
                    id: r.pane_id,
                    kind: r.kind.clone(),
                    props: r.props.clone(),
                    unread: None,
                });
                (r.pane_id, pane)
            })
            .collect()
    }

    #[test]
    fn copy_pick_and_shelve_carry_no_answer() {
        let (mut desks, id) = desks();
        let answer = add(&mut desks, id, T0);
        let d = desks.get_mut(id).expect("held");
        let shelf = capture_shelf(d);
        assert!(!shelf.ids().contains(&answer));
        let mut minted = 100..;
        let copy = shelf.copied(|| minted.next().expect("endless"));
        assert!(!copy.ids().contains(&answer) && copy.panes.iter().all(|p| p.pane_id != answer));

        d.shelve();
        let slot = d.layouts[0].shelved.clone().expect("shelved");
        assert!(!ShelvedLayout::ids(&slot).contains(&answer));
        assert_eq!(
            d.answers.len(),
            1,
            "a shelve leaves the answers on the desk"
        );

        // A pick: the other layout is opened, then this one comes back.
        d.open_layout(None);
        d.shelve();
        d.unshelve(1, panes_of(&slot.panes), &mut |_| None)
            .expect("shelved")
            .expect("restores");
        assert_eq!(d.answers.len(), 1);
        assert_eq!(d.answers[0].pane_id, answer);
        let grid = d.layout.as_grid().expect("a grid");
        assert!(!grid.pane_ids().contains(&answer));
    }

    /// Within one second the order of focus still decides.
    #[test]
    fn the_ninth_ends_the_least_recently_focused() {
        // Each `refocused` is an answer, by index, and how many are held when it is focused.
        for (case, apart, refocused, ended, kept) in [
            ("seconds apart", 1, &[(HELD, 0)][..], 1, 0),
            ("in one second", 0, &[(2, 0), (HELD, 1)][..], 0, 1),
            (
                "in one second, the first refocused",
                0,
                &[(HELD, 0)][..],
                1,
                0,
            ),
        ] {
            let (mut desks, id) = desks();
            let mut ids: Vec<u32> = Vec::new();
            for k in 0..HELD as i64 {
                ids.push(add(&mut desks, id, T0 + k * apart));
                for &(_, at) in refocused.iter().filter(|(held, _)| *held == ids.len()) {
                    let d = desks.get_mut(id).expect("held");
                    assert!(d.answer_focus(ids[at], T0 + 100 * apart), "{case}");
                }
            }
            let ninth = add(&mut desks, id, T0 + 200 * apart);
            let held: Vec<u32> = desk(&desks, id).answers.iter().map(|a| a.pane_id).collect();
            assert_eq!(held.len(), HELD, "{case}");
            assert!(!held.contains(&ids[ended]), "{case}: {held:?}");
            assert!(held.contains(&ids[kept]), "{case}: {held:?}");
            assert_eq!(desk(&desks, id).shown(), Some(ninth), "{case}");
        }
    }

    /// Within one second the order of focus still decides.
    #[test]
    fn the_shown_answer_is_the_one_focused_last() {
        for (case, apart) in [("seconds apart", 1), ("in one second", 0)] {
            let (mut desks, id) = desks();
            let first = add(&mut desks, id, T0);
            let second = add(&mut desks, id, T0 + apart);
            assert_eq!(desk(&desks, id).shown(), Some(second), "{case}");
            let d = desks.get_mut(id).expect("held");
            assert!(d.answer_focus(first, T0 + 2 * apart), "{case}");
            assert!(!d.answer_focus(9_999, T0 + 3 * apart), "{case}");
            assert_eq!(d.shown(), Some(first), "{case}");
            assert_eq!(d.answer_end(first).map(|a| a.pane_id), Some(first));
            assert_eq!(d.shown(), Some(second), "{case}: the first ended");
        }
    }

    #[test]
    fn the_sweep_ends_an_answer_a_day_after_its_last_focus_and_not_before() {
        let (mut desks, id) = desks();
        let answer = add(&mut desks, id, T0);
        let d = desks.get_mut(id).expect("held");
        d.answer_focus(answer, T0 + 10);
        assert!(d.sweep(T0 + 10 + LIFE_S - 1).is_empty());
        assert_eq!(d.answers.len(), 1);
        let ended = d.sweep(T0 + 10 + LIFE_S);
        assert_eq!(
            ended.iter().map(|a| a.pane_id).collect::<Vec<_>>(),
            [answer]
        );
        assert!(d.answers.is_empty());
    }

    #[test]
    fn a_kept_answer_is_a_pane_and_survives_a_thirty_day_sweep() {
        let (mut desks, id) = desks();
        let answer = add(&mut desks, id, T0);
        let anchor = desk(&desks, id).layout.as_grid().expect("grid").pane_ids()[0];
        let kept = desks
            .answer_keep(id, answer, Some(anchor), Position::Right)
            .expect("docks");
        assert_eq!(kept.pane_id, answer);
        assert!(matches!(
            desks.answer_keep(id, answer, None, Position::Right),
            Err(PaneLayoutError::Tree(TreeError::UnknownPane(p))) if p == answer
        ));
        let d = desks.get_mut(id).expect("held");
        assert!(d.sweep(T0 + 30 * LIFE_S).is_empty());
        let (_, record) = capture(d);
        let docked = record
            .panes
            .iter()
            .find(|p| p.pane_id == answer)
            .expect("docked");
        assert_eq!(
            (&docked.kind, &docked.props),
            (&CARD(), &json!({"study": "s1"}))
        );
        assert!(record.answers.is_empty());
    }

    /// An answer whose props cannot be read docks as unread, and why is never
    /// written.
    #[test]
    fn a_kept_answer_stays_unread_and_no_record_says_why() {
        let (mut desks, id) = desks();
        let answer = add(&mut desks, id, T0);
        desks.get_mut(id).expect("held").answers[0].unread = Some("a newer part".into());
        let said = |desks: &Desks| {
            let record = serde_json::to_string(&capture(desk(desks, id)).1).expect("plain data");
            (record.contains("s1"), record.contains("a newer part"))
        };
        assert_eq!(said(&desks), (true, false));
        desks
            .answer_keep(id, answer, None, Position::Right)
            .expect("docks");
        assert_eq!(said(&desks), (true, false));
        let unread = desk(&desks, id).unread();
        assert_eq!(unread, [(answer, "a newer part".to_owned())].into());
    }

    #[test]
    fn ids_never_collide_after_restore() {
        let (mut desks, id) = desks();
        let answer = add(&mut desks, id, T0);
        let d = desk(&desks, id);
        let (meta, record) = capture(d);
        let restored = Desk::from_record(meta, &record, panes_of(&record.panes), &mut |_| None)
            .expect("restores");
        assert_eq!(restored.answers, record.answers);
        let mut desks = Desks::from_records(vec![restored], Some(id)).expect("one desk");
        assert!(desks.mint_pane_id() > answer);
    }
}
