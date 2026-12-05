//! `ExitPlan` -- the exit plan as a MODEL. One position (or one working order)
//! in one account, partitioned into tranches, edited only through the six
//! operations below.
//!
//! Its six operations are its behavioural contract; the tests below are its
//! invariant probes.
//!
//! Pure: no I/O, no async, no venue identity, no persistence. Every edit is
//! `(ExitPlan, args) -> ExitPlan`; there is no other mutation path, so the UI,
//! the spoken-desk compiler and the test harness all reach the same six.
//!
//! # The six operations
//!
//! | Op | Here | Conservation |
//! |---|---|---|
//! | `spawn` | [`ExitPlan::spawn_target`] (⊕TP), [`ExitPlan::place_stop`] (⊕SL) | splits one tranche into two; sum preserved |
//! | `resplit` | [`ExitPlan::resplit`] | exactly two neighbours trade shares |
//! | `reprice` | [`ExitPlan::reprice`] | quantities untouched |
//! | `cancel` | [`ExitPlan::cancel_target`] (✕TP), [`ExitPlan::cancel_stop`] (✕SL) | shares absorbed by the runner |
//! | `absorb` | [`ExitPlan::absorb`] | the receiving half of cancel and of a re-size |
//! | `fire` | [`ExitPlan::fire`] | re-scales to what is HELD, never to what was requested |
//!
//! # What is deliberately absent
//!
//! Rules are clients of a watch/rule substrate, which
//! does not exist in this repo: [`RuleRef`] is carried on a tranche and never
//! interpreted, and [`ExitPlan::fire`] takes the price a fired rule asks for
//! rather than resolving one. Residency, the FSM and the
//! surface live in other modules, and the plan is never journaled here.
//!
//! **The two rules are interpreted, and not here.**
//! [`crate::rules`] is a CLOSED client of this module: two constructors, one
//! action kind (a stop price), no condition language, no user authoring.
//! [`RuleRef`] remains opaque and uninterpreted HERE -- the binding
//! `RuleRef -> Rule` lives in the caller's `RuleBook` -- and there is no watch/rule
//! substrate.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use rust_decimal::{Decimal, RoundingStrategy};

use crate::intent::Side;
use crate::supervisor::On;

/// An unresolved reference to a rule attached to a tranche. Opaque BY DESIGN:
/// resolution, triggers and actions belong to the watch/rule substrate, and a
/// second rule engine here is exactly what the design forbids.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RuleRef(pub String);

/// Which leg of a tranche a [`ExitPlan::reprice`] writes. The three inputs of
/// every edit -- a dragged line, a typed number, `↑`/`↓` -- are one write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leg {
    Take,
    Stop,
}

/// ONE object, two anchors, which is why the surface has one scene for
/// it. Anchored to an order the legs are `at fill`; anchored to a position they
/// are exits over shares held now.
///
/// The tenant NEVER flips. An `Order`-anchored plan is placed as one composite
/// whose exits are its seated tranches, and a composite's exits belong to its
/// entry for its whole life -- so the exits ride the entry after the fill
/// exactly as they did before it, and there is no moment at which the plan
/// becomes `Position`-anchored. `qty` on `Order` is the WHOLE entry request;
/// the binding (`fsm::PlanBinding::entry`) names the composite and which
/// tranche each of its exits is.
///
/// `Position` therefore means exactly one thing: exits over shares already held,
/// seated as an OCO or a standalone protective.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PlanAnchor {
    Position { qty: Decimal },
    Order { qty: Decimal },
}

impl PlanAnchor {
    /// The quantity invariant 1 measures the tranches against.
    pub fn qty(&self) -> Decimal {
        match *self {
            PlanAnchor::Position { qty } | PlanAnchor::Order { qty } => qty,
        }
    }

    fn set_qty(&mut self, qty: Decimal) {
        match self {
            PlanAnchor::Position { qty: q } | PlanAnchor::Order { qty: q } => *q = qty,
        }
    }
}

/// One tranche of the partition. `take: None` IS what makes a tranche the
/// runner -- the kind is read off the take, never stored beside it.
#[derive(Debug, Clone, PartialEq)]
pub struct Tranche {
    pub id: String,
    pub qty: Decimal,
    /// `None` = the runner: the tranche with no take at all.
    pub take: Option<Decimal>,
    /// Required. Coverage is `!stop_off`, not `stop.is_some()`.
    pub stop: Decimal,
    /// "no stop has been DRAWN over these shares" -- the state a bare draft
    /// starts in and the state [`ExitPlan::cancel_stop`] returns it to. It says
    /// nothing about what the broker's book already holds.
    pub stop_off: bool,
    pub filled: bool,
    pub cancelled: bool,
    /// Carried, never interpreted here.
    pub rules: Vec<RuleRef>,
    /// Judged on another symbol's stream; `stop` is in its points.
    pub on: Option<On>,
}

impl Tranche {
    pub fn take(id: impl Into<String>, qty: Decimal, take: Decimal, stop: Decimal) -> Self {
        Self {
            id: id.into(),
            qty,
            take: Some(take),
            stop,
            stop_off: false,
            filled: false,
            cancelled: false,
            rules: Vec::new(),
            on: None,
        }
    }

    pub fn runner(id: impl Into<String>, qty: Decimal, stop: Decimal) -> Self {
        Self {
            id: id.into(),
            qty,
            take: None,
            stop,
            stop_off: false,
            filled: false,
            cancelled: false,
            rules: Vec::new(),
            on: None,
        }
    }

    pub fn on(self, on: On) -> Self {
        Self {
            on: Some(on),
            ..self
        }
    }

    pub fn is_runner(&self) -> bool {
        self.take.is_none()
    }

    /// Holds shares that can still move: not filled, not zeroed by a cancel.
    fn is_open(&self) -> bool {
        self.qty > Decimal::ZERO && !self.filled
    }

    /// Still claims a price: what the labels number and what a fill lands on.
    fn is_live_target(&self) -> bool {
        self.take.is_some() && !self.cancelled
    }
}

/// A label is DERIVED from price order every time it is read. Dragging TP2
/// through TP1 swaps the two names because the name was only ever the ordering,
/// which is why there is no renumbering routine to get wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrancheLabel {
    /// 1-based, nearest-first from the anchor.
    Take(usize),
    Runner,
}

/// One rendered stop line and the tranches merged under it (the `×N` badge).
#[derive(Debug, Clone, PartialEq)]
pub struct StopLine {
    pub price: Decimal,
    pub tranches: Vec<String>,
}

/// The invariants, computed rather than promised: a function of the plan, run after every
/// op rather than asserted in a test suite.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlanInvariants {
    /// Every tranche, filled ones included -- a filled tranche's shares left
    /// the position through the plan, not around it.
    pub total_qty: Decimal,
    pub anchor_qty: Decimal,
    /// Invariant 1: tranches sum to the position.
    pub conserved: bool,
    pub open_qty: Decimal,
    pub covered_qty: Decimal,
    pub uncovered_qty: Decimal,
    /// Invariant 2: every share is under a stop.
    pub all_covered: bool,
    pub target_qty: Decimal,
    /// Invariant 3: target quantity ≤ position quantity.
    pub target_within_position: bool,
    /// Every live, unfilled target's shares -- non-positive ones INCLUDED,
    /// unlike `target_qty`, which reads only the open set and so cannot see a
    /// tranche that went negative.
    pub live_target_qty: Decimal,
    /// Invariant 3b: a bracket's legs never exceed the original order amount.
    ///
    /// Measured against the ANCHOR, never against `open_qty`. The anchor is the
    /// position (or the original order) and is set outside these operations, so
    /// it is the one quantity here that does not move with a bug in one of
    /// them; `open_qty` does, which is how invariant 3 can compare an
    /// over-promise against itself and pass.
    pub targets_within_anchor: bool,
    /// Invariant 4: no tranche holds a negative quantity.
    pub non_negative: bool,
    pub stops: usize,
    pub open_tranches: usize,
}

/// The one way a plan can fail to exist. Invariant 1 is an invariant of
/// CONSTRUCTION, so it is checked here and nowhere later.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum PlanError {
    #[error("tranches sum to {total} but the anchor holds {anchor}")]
    NotConserving { total: Decimal, anchor: Decimal },
    #[error("a plan has exactly one runner (a tranche with no target); found {found}")]
    RunnerCount { found: usize },
    #[error("lot must be positive; got {lot}")]
    NonPositiveLot { lot: Decimal },
    #[error("duplicate tranche id {0}")]
    DuplicateId(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExitPlan {
    pub anchor: PlanAnchor,
    /// The side of the POSITION (or of the entry order), never of the exits:
    /// it is what "nearest first" is measured from, so a short's targets number
    /// downward on the same comparator a long's number upward.
    pub side: Side,
    /// The instrument's lot floor. Every tranche quantity is a multiple of it.
    /// The rail's round-lot magnet is UI and is passed to [`ExitPlan::resplit`]
    /// per drag; the lot is the model's floor and is always the clamp.
    pub lot: Decimal,
    /// An ordered partition of the position.
    pub tranches: Vec<Tranche>,
}

impl ExitPlan {
    /// The only constructor, and the only fallible entry point in this module.
    pub fn from_tranches(
        anchor: PlanAnchor,
        side: Side,
        lot: Decimal,
        tranches: Vec<Tranche>,
    ) -> Result<Self, PlanError> {
        if lot <= Decimal::ZERO {
            return Err(PlanError::NonPositiveLot { lot });
        }
        let runners = tranches.iter().filter(|t| t.is_runner()).count();
        if runners != 1 {
            return Err(PlanError::RunnerCount { found: runners });
        }
        for (i, t) in tranches.iter().enumerate() {
            if tranches[..i].iter().any(|o| o.id == t.id) {
                return Err(PlanError::DuplicateId(t.id.clone()));
            }
        }
        let total: Decimal = tranches.iter().map(|t| t.qty).sum();
        if total != anchor.qty() {
            return Err(PlanError::NotConserving {
                total,
                anchor: anchor.qty(),
            });
        }
        Ok(Self {
            anchor,
            side,
            lot,
            tranches,
        })
    }

    // ---- derived reads -----------------------------------------------------

    pub fn invariants(&self) -> PlanInvariants {
        let total: Decimal = self.tranches.iter().map(|t| t.qty).sum();
        let open: Vec<&Tranche> = self.tranches.iter().filter(|t| t.is_open()).collect();
        let open_qty: Decimal = open.iter().map(|t| t.qty).sum();
        let covered_qty: Decimal = open.iter().filter(|t| !t.stop_off).map(|t| t.qty).sum();
        let target_qty: Decimal = open
            .iter()
            .filter(|t| t.is_live_target())
            .map(|t| t.qty)
            .sum();
        let live_target_qty: Decimal = self
            .tranches
            .iter()
            .filter(|t| t.is_live_target() && !t.filled)
            .map(|t| t.qty)
            .sum();
        PlanInvariants {
            total_qty: total,
            anchor_qty: self.anchor.qty(),
            conserved: total == self.anchor.qty(),
            open_qty,
            covered_qty,
            uncovered_qty: open_qty - covered_qty,
            all_covered: covered_qty == open_qty,
            target_qty,
            target_within_position: target_qty <= open_qty,
            live_target_qty,
            targets_within_anchor: live_target_qty <= self.anchor.qty(),
            non_negative: self.tranches.iter().all(|t| t.qty >= Decimal::ZERO),
            stops: open.iter().filter(|t| !t.stop_off).count(),
            open_tranches: open.len(),
        }
    }

    /// Bottom to top of the rail: the tranches still holding shares, ordered
    /// nearest-first from the anchor, the runner last.
    pub fn rail(&self) -> Vec<&Tranche> {
        let mut out: Vec<&Tranche> = self
            .tranches
            .iter()
            .filter(|t| t.qty > Decimal::ZERO)
            .collect();
        out.sort_by(|a, b| self.order(a, b));
        out
    }

    /// Derived from price order, never stored.
    pub fn labels(&self) -> BTreeMap<&str, TrancheLabel> {
        let mut targets: Vec<&Tranche> = self
            .tranches
            .iter()
            .filter(|t| t.is_live_target())
            .collect();
        targets.sort_by(|a, b| self.order(a, b));
        let mut out: BTreeMap<&str, TrancheLabel> = self
            .tranches
            .iter()
            .map(|t| (t.id.as_str(), TrancheLabel::Runner))
            .collect();
        for (i, t) in targets.iter().enumerate() {
            out.insert(t.id.as_str(), TrancheLabel::Take(i + 1));
        }
        out
    }

    /// Live stop prices, nearest-first from the anchor, with the tranches
    /// merged under each one.
    pub fn stop_lines(&self) -> Vec<StopLine> {
        let mut on: Vec<&Tranche> = self
            .tranches
            .iter()
            .filter(|t| t.is_open() && !t.stop_off)
            .collect();
        on.sort_by(|a, b| self.order(a, b));
        let mut lines: Vec<StopLine> = Vec::new();
        for t in on {
            match lines.iter_mut().find(|l| l.price == t.stop) {
                Some(line) => line.tranches.push(t.id.clone()),
                None => lines.push(StopLine {
                    price: t.stop,
                    tranches: vec![t.id.clone()],
                }),
            }
        }
        lines.sort_by(|a, b| {
            if self.is_short() {
                b.price.cmp(&a.price)
            } else {
                a.price.cmp(&b.price)
            }
        });
        lines
    }

    /// Risk to the plan's own stops against `basis`. The basis is a parameter
    /// because a draft written over a position a fill can re-blend and a plan
    /// written over a basis fixed at write time are the same arithmetic in two
    /// frames, and neither may borrow the other's number silently.
    pub fn risk(&self, basis: Decimal) -> Decimal {
        round2(
            self.tranches
                .iter()
                .filter(|t| t.is_open() && !t.stop_off)
                .map(|t| (basis - t.stop) * t.qty)
                .sum(),
        )
    }

    // ---- the six operations ------------------------------------------------

    /// `spawn`, ⊕TP: a target chip dragged to a price. Re-splits the shares
    /// that already exist EQUALLY across the live targets at the lot, so a
    /// position that does not divide evenly still splits -- the odd unit rides
    /// the farthest target rather than the split being unexpressible. It never
    /// invents a share. `id` names the slot, so re-spawning one replaces it --
    /// unless that slot has FILLED, which is refused: a filled tranche's shares
    /// executed and stay in the total, so replacing it would delete them from
    /// the plan and break conservation. The refusal is the same one
    /// [`ExitPlan::cancel_target`] and [`ExitPlan::reprice`] make, and for the
    /// same reason -- those are the other two operations that name one tranche
    /// by id, and none of the three may edit history.
    ///
    /// A pool that cannot fund one lot per target does NOT over-promise. Every
    /// target is floored at a lot, and the reservation each one makes for the
    /// targets behind it then exceeds what is left, so without a clamp the
    /// near targets take a NEGATIVE quantity and the far ones take a full lot
    /// each -- an exit plan promising more shares than the position holds, sent
    /// to a venue that would sell them. The clamp is at zero: the near targets
    /// get nothing and the farthest takes the whole remainder (50 shares over
    /// three targets at a lot of 100 splits `0, 0, 50`). A zero-qty tranche is
    /// already a supported state here -- [`ExitPlan::place_stop`] covers one
    /// against shares donated later -- so this is a thin split, not a
    /// degenerate plan. Whether the SURFACE should refuse a drag it cannot fund
    /// rather than draw an empty leg is the surface's question, not the model's.
    pub fn spawn_target(mut self, id: impl Into<String>, price: Decimal) -> Self {
        let id = id.into();
        if self.tranches.iter().any(|t| t.id == id && t.filled) {
            return self;
        }
        let pool: Decimal = self
            .tranches
            .iter()
            .filter(|t| !t.filled)
            .map(|t| t.qty)
            .sum();
        // A target over shares you do not hold is not an object.
        if pool <= Decimal::ZERO {
            return self;
        }
        // A leg spawned onto an unprotected position is unprotected too: it
        // inherits the runner's stop AND whether one has been drawn at all.
        let (stop, stop_off, on) = {
            let runner = self.runner();
            (runner.stop, runner.stop_off, runner.on.clone())
        };
        self.tranches.retain(|t| t.id != id);
        let mut spawned = Tranche::take(id, Decimal::ZERO, price, stop);
        spawned.stop_off = stop_off;
        spawned.on = on;
        self.tranches.push(spawned);

        let mut targets: Vec<&Tranche> = self
            .tranches
            .iter()
            .filter(|t| t.is_live_target() && !t.filled)
            .collect();
        targets.sort_by(|a, b| self.order(a, b));
        let ids: Vec<String> = targets.iter().map(|t| t.id.clone()).collect();

        let n = ids.len();
        let each = self
            .lot
            .max((pool / Decimal::from(n) / self.lot).floor() * self.lot);
        let mut left = pool;
        for (i, tid) in ids.iter().enumerate() {
            let q = if i == n - 1 {
                left
            } else {
                each.min(left - self.lot * Decimal::from(n - 1 - i))
                    .max(Decimal::ZERO)
            };
            self.tranche_mut(tid).qty = q;
            left -= q;
        }
        self.runner_mut().qty = left;
        self.checked()
    }

    /// `spawn`, ⊕SL, and the inverse of [`ExitPlan::cancel_stop`]: place (or
    /// re-place) one protective stop under every open tranche. A zero-qty
    /// tranche takes it too -- it may be donated shares later, and they arrive
    /// covered.
    pub fn place_stop(mut self, price: Decimal) -> Self {
        for t in &mut self.tranches {
            if t.filled {
                continue;
            }
            t.stop_off = false;
            t.stop = price;
            // `price` is in the position's points.
            t.on = None;
        }
        self.checked()
    }

    /// `resplit`: a rail boundary dragged. Exactly two neighbours trade shares.
    /// `cumulative` is the share count the boundary was dragged to, measured
    /// from the bottom of the rail; `snap` is the caller's magnet, which is a
    /// convenience -- the clamp is ALWAYS the lot, so a magnetised drag near an
    /// edge still lands on a quantity, never on zero.
    ///
    /// A pair holding less than two lots between them has no lawful split --
    /// the clamp's own window `[lot, pair - lot]` is empty -- so the drag is
    /// refused rather than solved. Without the refusal `min(pair - lot)` wins
    /// and writes `pair - lot`, which for a sub-lot pair is a NEGATIVE quantity
    /// on one tranche and more shares than the position holds on the other.
    /// Reachable on lot-multiple seeds by public operations alone: an
    /// [`ExitPlan::absorb`] that partially reduces one tranche, a resplit that
    /// moves the remainder inward, and a second absorb leaves two adjacent
    /// sub-lot neighbours. Refusing is what this operation already does when
    /// the boundary is off the end of the rail or a neighbour has filled.
    pub fn resplit(mut self, boundary: usize, cumulative: Decimal, snap: Decimal) -> Self {
        let rail = self.rail();
        if boundary + 1 >= rail.len() {
            return self;
        }
        let (a, b) = (rail[boundary], rail[boundary + 1]);
        if a.filled || b.filled {
            return self;
        }
        let below: Decimal = rail[..boundary].iter().map(|t| t.qty).sum();
        let pair = a.qty + b.qty;
        if pair < self.lot + self.lot {
            return self;
        }
        let (a_id, b_id) = (a.id.clone(), b.id.clone());

        let snap = snap.max(self.lot);
        let aq = (js_round((cumulative - below) / snap) * snap)
            .max(self.lot)
            .min(pair - self.lot);
        self.tranche_mut(&a_id).qty = aq;
        self.tranche_mut(&b_id).qty = pair - aq;
        self.checked()
    }

    /// `reprice`: a line dragged, a number typed, or `↑`/`↓` -- three inputs,
    /// one write of the price as given; its grid is the caller's. Quantities
    /// are untouched.
    pub fn reprice(mut self, id: &str, leg: Leg, price: Decimal) -> Self {
        let Some(t) = self.tranches.iter_mut().find(|t| t.id == id) else {
            return self;
        };
        if t.filled {
            return self;
        }
        match leg {
            Leg::Stop => {
                if t.stop_off {
                    return self;
                }
                t.stop = price;
            }
            Leg::Take => {
                if !t.is_live_target() {
                    return self;
                }
                t.take = Some(price);
            }
        }
        self.checked()
    }

    /// `cancel`, ✕TP: a target removed. Its shares are absorbed by the runner,
    /// visibly -- never deleted.
    pub fn cancel_target(mut self, id: &str) -> Self {
        let Some(t) = self.tranches.iter_mut().find(|t| t.id == id) else {
            return self;
        };
        if !t.is_live_target() || t.filled || t.qty == Decimal::ZERO {
            return self;
        }
        let donated = t.qty;
        t.qty = Decimal::ZERO;
        t.cancelled = true;
        t.stop_off = false;
        self.runner_mut().qty += donated;
        self.checked()
    }

    /// `cancel`, ✕SL: the one edit on this surface that uncovers shares. The
    /// model performs it and states the quantity left bare in
    /// [`PlanInvariants::uncovered_qty`]; arguing back is the surface's job.
    pub fn cancel_stop(mut self, id: &str) -> Self {
        let Some(t) = self.tranches.iter_mut().find(|t| t.id == id) else {
            return self;
        };
        if t.stop_off || !t.is_open() {
            return self;
        }
        t.stop_off = true;
        self.checked()
    }

    /// `absorb`: the receiving half of a cancel, and of the position or the
    /// order re-sizing under the plan. Added shares join the runner, arriving
    /// under whatever stop it already carries; removed shares come off the
    /// runner first, then off the farthest target inward. The anchor moves by
    /// exactly what the tranches absorbed, so the plan can only ever sum to the
    /// position.
    pub fn absorb(mut self, delta: Decimal) -> Self {
        if delta > Decimal::ZERO {
            self.runner_mut().qty += delta;
            let qty = self.anchor.qty() + delta;
            self.anchor.set_qty(qty);
            return self.checked();
        }
        let mut left = -delta;
        let mut ids: Vec<String> = self
            .rail()
            .into_iter()
            .filter(|t| !t.filled)
            .map(|t| t.id.clone())
            .collect();
        ids.reverse();
        for id in ids {
            let t = self.tranche_mut(&id);
            let q = left.min(t.qty);
            t.qty -= q;
            left -= q;
        }
        let qty = self.anchor.qty() + delta + left;
        self.anchor.set_qty(qty);
        self.checked()
    }

    /// `fire`: a rule fires, or a leg fills. The nearest live target is marked
    /// filled and the plan re-scales to what is HELD, never to what was
    /// requested -- the filled tranche keeps its shares in the total and leaves
    /// the open set.
    ///
    /// `move_stops_to` is the price the rule that fired asks for (breakeven at
    /// TP1, a trail after TP2). It is a parameter rather than a resolution:
    /// The rules are clients of the watch/rule substrate, which is not here.
    /// A stop that is off stays off -- firing never re-covers shares a human
    /// deliberately uncovered.
    ///
    /// **The price is still a parameter, and the write is
    /// tighten-only.** The stop-move branch delegates to
    /// [`ExitPlan::tighten_stops`], so a fire can no longer loosen a stop a
    /// human had already dragged past the price the rule asks for. Nothing else
    /// about the operation moves.
    pub fn fire(mut self, move_stops_to: Option<Decimal>) -> Self {
        let mut candidates: Vec<&Tranche> = self
            .tranches
            .iter()
            .filter(|t| t.is_open() && t.is_live_target())
            .collect();
        candidates.sort_by(|a, b| self.order(a, b));
        let Some(filled_id) = candidates.first().map(|t| t.id.clone()) else {
            return self;
        };
        self.tranche_mut(&filled_id).filled = true;
        match move_stops_to {
            // The tranche just marked filled is no longer open, so it is out of
            // `tighten_stops`'s reach for the same reason it was excluded here.
            Some(px) => self.tighten_stops(px),
            None => self.checked(),
        }
    }

    /// Move every open, covered stop to `px` -- but ONLY where that TIGHTENS.
    ///
    /// The guard lives in the operation rather than at the call site, because a
    /// call-site check is bypassable by the next caller and untestable on its
    /// own. The loosening direction is value-dependent and cannot be typed
    /// away, so this is where it is refused: a rule fire can move protection in
    /// exactly one direction. A stop that is `stop_off` stays off (the same
    /// guarantee [`ExitPlan::fire`] carries), a filled or cancelled tranche is
    /// untouched, and the price is written as given.
    pub fn tighten_stops(mut self, px: Decimal) -> Self {
        let side = self.side;
        for t in &mut self.tranches {
            // `px` is in the position's points; an `on` stop is in another symbol's.
            if t.is_open() && !t.stop_off && t.on.is_none() && tighter(side, px, t.stop) {
                t.stop = px;
            }
        }
        self.checked()
    }

    // ---- internals ---------------------------------------------------------

    fn is_short(&self) -> bool {
        self.side == Side::Sell
    }

    /// Nearest-first from the anchor -- ascending target for a long, descending
    /// for a short -- with the runner always last, because it is the tranche
    /// with no target at all. One comparator, read off the plan's own
    /// direction, so a bracket over a SELL numbers TP1 nearest exactly as a
    /// long does rather than inheriting a long's geometry.
    fn order(&self, a: &Tranche, b: &Tranche) -> Ordering {
        match (a.take, b.take) {
            (None, None) => a.id.cmp(&b.id),
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(x), Some(y)) => {
                let by_price = if self.is_short() {
                    y.cmp(&x)
                } else {
                    x.cmp(&y)
                };
                by_price.then_with(|| a.id.cmp(&b.id))
            }
        }
    }

    /// Total by construction: `from_tranches` admits exactly one runner and no
    /// operation can remove it (a cancel is refused on a tranche with no
    /// target).
    fn runner(&self) -> &Tranche {
        self.tranches
            .iter()
            .find(|t| t.is_runner())
            .expect("a plan has exactly one runner")
    }

    fn runner_mut(&mut self) -> &mut Tranche {
        self.tranches
            .iter_mut()
            .find(|t| t.is_runner())
            .expect("a plan has exactly one runner")
    }

    fn tranche_mut(&mut self, id: &str) -> &mut Tranche {
        self.tranches
            .iter_mut()
            .find(|t| t.id == id)
            .expect("tranche id read off this plan")
    }

    /// The single exit point of every operation: the invariants are computed
    /// after every edit rather than at test time. Invariants 1, 3, 3b and 4 are
    /// mechanical -- a violation is a bug in the operation above, not a
    /// condition a caller can handle -- so they assert here. Invariant 2 is the
    /// one a human is allowed to break on purpose, and is reported rather than
    /// enforced.
    fn checked(self) -> Self {
        let inv = self.invariants();
        debug_assert!(
            inv.conserved,
            "conservation broken: tranches sum to {} against an anchor of {}",
            inv.total_qty, inv.anchor_qty
        );
        debug_assert!(
            inv.target_within_position,
            "targets promise {} against a position of {}",
            inv.target_qty, inv.open_qty
        );
        debug_assert!(
            inv.non_negative,
            "a tranche holds a negative quantity: {:?}",
            self.tranches
                .iter()
                .map(|t| (t.id.as_str(), t.qty))
                .collect::<Vec<_>>()
        );
        debug_assert!(
            inv.targets_within_anchor,
            "targets promise {} against an anchor of {}",
            inv.live_target_qty, inv.anchor_qty
        );
        self
    }
}

/// Is `px` a TIGHTER stop than `than` for a position on `side`?
///
/// THE one definition of risk-reducing direction, for this crate and for its
/// consumers: a long's protection tightens upward, a short's downward.
/// [`ExitPlan::tighten_stops`], [`crate::rules`]'s ratchet,
/// [`crate::amend::adjudicate`] and stadium's replace guard all read it, so no
/// two of them can disagree about which direction reduces risk. `pub` for that
/// reason and no other -- a second definition anywhere is the defect.
pub fn tighter(side: Side, px: Decimal, than: Decimal) -> bool {
    match side {
        Side::Buy => px > than,
        Side::Sell => px < than,
    }
}

/// Dollars to the cent.
fn round2(px: Decimal) -> Decimal {
    px.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
}

/// `Math.round`: half UP, not half away from zero, so a drag boundary that
/// lands on `.5` rounds up.
fn js_round(x: Decimal) -> Decimal {
    (x + Decimal::new(5, 1)).floor()
}

#[cfg(test)]
mod tests {
    //! The plan's invariant probes. Each runs a REAL operation on a fresh plan
    //! and reads what came out; the plan model is the only subject.

    use std::str::FromStr;

    use super::*;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).expect("decimal literal")
    }

    fn q(n: i64) -> Decimal {
        Decimal::from(n)
    }

    const LOT: i64 = 1;
    const MAGNET: i64 = 50;

    // The book's AMD position at 13:55, and the stop it already has on record.
    fn position_qty() -> Decimal {
        q(600)
    }
    fn basis() -> Decimal {
        d("100.00")
    }
    fn breakeven() -> Decimal {
        d("100.00")
    }
    fn book_stop() -> Decimal {
        d("99.62")
    }

    /// Three tranches: the tape high, the measured move, the runner.
    fn plan_init() -> ExitPlan {
        ExitPlan::from_tranches(
            PlanAnchor::Position {
                qty: position_qty(),
            },
            Side::Buy,
            q(LOT),
            vec![
                Tranche::take("a", q(200), d("100.92"), book_stop()),
                Tranche::take("b", q(200), d("101.91"), book_stop()),
                Tranche::runner("c", q(200), book_stop()),
            ],
        )
        .expect("the three-tranche plan conserves")
    }

    /// A bare position, one tranche holding
    /// everything, with no stop drawn IN THE DRAFT yet.
    fn mode_plan_init() -> ExitPlan {
        let mut runner = Tranche::runner("run", position_qty(), book_stop());
        runner.stop_off = true;
        ExitPlan::from_tranches(
            PlanAnchor::Position {
                qty: position_qty(),
            },
            Side::Buy,
            q(LOT),
            vec![runner],
        )
        .expect("a bare draft conserves")
    }

    /// The bracket over the staged 200-share order,
    /// clipped into the 800 max position under a 600-share position.
    fn br_init(side: Side) -> ExitPlan {
        let mut runner = Tranche::runner("brun", q(200), d("100.62"));
        runner.stop_off = true;
        ExitPlan::from_tranches(
            PlanAnchor::Order { qty: q(200) },
            side,
            q(LOT),
            vec![runner],
        )
        .expect("a bare bracket conserves")
    }

    fn rail_qtys(p: &ExitPlan) -> Vec<Decimal> {
        p.rail().iter().map(|t| t.qty).collect()
    }

    fn qty_of(p: &ExitPlan, id: &str) -> Decimal {
        p.tranches.iter().find(|t| t.id == id).expect("tranche").qty
    }

    /// `n` targets dragged onto a bare draft.
    fn split_demo(n: usize) -> Vec<Decimal> {
        let mut p = mode_plan_init();
        for i in 0..n {
            p = p.spawn_target(format!("d{i}"), d("100.97") + d("0.30") * Decimal::from(i));
        }
        let mut out = rail_qtys(&p);
        out.reverse();
        out
    }

    // ---- the position plan -------------------------------------------------

    #[test]
    fn initial_plan_conserves_600_shares() {
        let inv = plan_init().invariants();
        assert!(inv.conserved);
        assert_eq!(inv.total_qty, q(600));
    }

    #[test]
    fn initial_plan_covers_every_share() {
        let inv = plan_init().invariants();
        assert!(inv.all_covered);
        assert_eq!(inv.covered_qty, q(600));
        assert_eq!(inv.open_qty, q(600));
    }

    #[test]
    fn initial_target_qty_is_within_the_position() {
        let inv = plan_init().invariants();
        assert!(inv.target_within_position);
        assert_eq!(inv.target_qty, q(400));
    }

    #[test]
    fn initial_stops_all_sit_at_the_books_price() {
        assert!(plan_init().tranches.iter().all(|t| t.stop == book_stop()));
    }

    #[test]
    fn rail_resplit_200_200_200_to_300_150_150_still_sums_to_600() {
        let p = plan_init()
            .resplit(0, q(300), q(MAGNET))
            .resplit(1, q(450), q(MAGNET));
        assert_eq!(rail_qtys(&p), vec![q(300), q(150), q(150)]);
        assert!(p.invariants().conserved);
    }

    #[test]
    fn resplit_keeps_every_share_covered() {
        let p = plan_init()
            .resplit(0, q(300), q(MAGNET))
            .resplit(1, q(450), q(MAGNET));
        let inv = p.invariants();
        assert_eq!(rail_qtys(&p), vec![q(300), q(150), q(150)]);
        assert!(inv.all_covered);
        assert_eq!(inv.covered_qty, q(600));
    }

    #[test]
    fn the_round_lot_magnet_pulls_a_317_share_drag_onto_50s() {
        let p = plan_init().resplit(0, q(317), q(MAGNET));
        assert_eq!(rail_qtys(&p), vec![q(300), q(100), q(200)]);
        assert!(p.invariants().conserved);
    }

    #[test]
    fn released_the_same_drag_lands_on_317_because_the_floor_is_the_lot() {
        let p = plan_init().resplit(0, q(317), q(LOT));
        assert_eq!(rail_qtys(&p), vec![q(317), q(83), q(200)]);
        let inv = p.invariants();
        assert!(inv.conserved);
        assert!(inv.all_covered);
    }

    #[test]
    fn cancelling_tp2_reabsorbs_200_into_the_runner() {
        let p = plan_init().cancel_target("b");
        let inv = p.invariants();
        assert!(inv.conserved);
        assert_eq!(qty_of(&p, "c"), q(400));
        assert_eq!(qty_of(&p, "b"), Decimal::ZERO);
        assert_eq!(inv.total_qty, q(600));
    }

    #[test]
    fn dragging_tp2_below_tp1_renumbers_by_price() {
        let p = plan_init().reprice("b", Leg::Take, d("100.37"));
        let labels = p.labels();
        assert_eq!(labels["b"], TrancheLabel::Take(1));
        assert_eq!(labels["a"], TrancheLabel::Take(2));
    }

    #[test]
    fn a_stop_above_the_basis_reads_as_profit_not_risk() {
        let before = plan_init().risk(basis());
        let p = plan_init().reprice("a", Leg::Stop, d("100.57"));
        assert!(p.tranches[0].stop > basis());
        assert_eq!(before, d("228"));
        assert_eq!(p.risk(basis()), d("38"));
        assert!(p.risk(basis()) < before);
    }

    /// The plan stores the price it is given: a 6E leg keeps its five
    /// decimals. Risk is dollars, so it goes to the cent.
    #[test]
    fn a_leg_keeps_its_price_and_risk_goes_to_the_cent() {
        let p = ExitPlan::from_tranches(
            PlanAnchor::Position { qty: q(3) },
            Side::Buy,
            q(LOT),
            vec![
                Tranche::take("a", q(3), d("1.09"), d("1.07")),
                Tranche::runner("r", q(0), d("1.07")),
            ],
        )
        .expect("one tranche conserves")
        .reprice("a", Leg::Stop, d("1.07345"))
        .reprice("a", Leg::Take, d("1.09115"));
        assert_eq!(
            (p.tranches[0].stop, p.tranches[0].take),
            (d("1.07345"), Some(d("1.09115")))
        );
        assert_eq!(
            p.clone().place_stop(d("1.07355")).tranches[0].stop,
            d("1.07355")
        );
        assert_eq!(p.risk(d("1.08343")), d("0.03"));
    }

    /// A take past 100,000 and a stop under a cent are stored as given.
    #[test]
    fn a_leg_is_stored_at_any_price_it_is_given() {
        let p = ExitPlan::from_tranches(
            PlanAnchor::Position { qty: q(1) },
            Side::Buy,
            q(LOT),
            vec![
                Tranche::take("a", q(1), d("720000"), d("690000")),
                Tranche::runner("r", q(0), d("690000")),
            ],
        )
        .expect("one tranche conserves")
        .reprice("a", Leg::Take, d("760000"))
        .reprice("a", Leg::Stop, d("0.00001"));
        assert_eq!(
            (p.tranches[0].take, p.tranches[0].stop),
            (Some(d("760000")), d("0.00001"))
        );
        assert_eq!(p.place_stop(d("0.000005")).tranches[0].stop, d("0.000005"));
    }

    #[test]
    fn a_tp1_fill_moves_exactly_two_stops_to_breakeven() {
        let p = plan_init().fire(Some(breakeven()));
        let moved: Vec<&str> = p
            .tranches
            .iter()
            .filter(|t| t.stop == breakeven() && !t.filled)
            .map(|t| t.id.as_str())
            .collect();
        assert_eq!(moved, vec!["b", "c"]);
        assert!(p.tranches[0].filled);
    }

    #[test]
    fn the_fired_plan_still_conserves_600() {
        let inv = plan_init().fire(Some(breakeven())).invariants();
        assert!(inv.conserved);
        assert_eq!(inv.total_qty, q(600));
        // Re-scaled to what is HELD: the filled 200 left the open set.
        assert_eq!(inv.open_qty, q(400));
    }

    // ---- the stop move is tighten-only, in the operation ---------------

    #[test]
    fn tighten_stops_writes_only_where_it_tightens_and_skips_off_and_filled() {
        // Four tranches, one per case the operation must get right: "a" filled,
        // "b" already dragged past the price the rule asks for, "c" uncovered,
        // "d" the only one that moves.
        let p = ExitPlan::from_tranches(
            PlanAnchor::Position {
                qty: position_qty(),
            },
            Side::Buy,
            q(LOT),
            vec![
                Tranche::take("a", q(150), d("100.92"), book_stop()),
                Tranche::take("b", q(150), d("101.37"), book_stop()),
                Tranche::take("d", q(150), d("101.91"), book_stop()),
                Tranche::runner("c", q(150), book_stop()),
            ],
        )
        .expect("the fixture conserves")
        .fire(None)
        .reprice("b", Leg::Stop, d("100.57"))
        .cancel_stop("c");
        let stop_of = |plan: &ExitPlan, id: &str| {
            let t = plan.tranches.iter().find(|t| t.id == id).expect("tranche");
            (t.stop, t.stop_off, t.filled)
        };
        assert_eq!(stop_of(&p, "a"), (book_stop(), false, true));

        let after = p.clone().tighten_stops(breakeven());
        assert_eq!(
            stop_of(&after, "a"),
            (book_stop(), false, true),
            "a filled tranche is not open, and 100.00 would have tightened it"
        );
        assert_eq!(
            stop_of(&after, "b"),
            (d("100.57"), false, false),
            "100.57 is already tighter than 100.00; the write is refused"
        );
        assert_eq!(
            stop_of(&after, "c"),
            (book_stop(), true, false),
            "an off stop stays off, and its carried price is not rewritten"
        );
        assert_eq!(
            stop_of(&after, "d"),
            (breakeven(), false, false),
            "99.62 -> 100.00 tightens a long"
        );
        assert!(after.invariants().conserved);
    }

    fn spx() -> On {
        On {
            symbol: crate::parse_item("index:SPX").expect("an item"),
            judge: crate::Judge::Tick,
            predicate: crate::supervisor::Predicate::Le,
        }
    }

    #[test]
    fn an_on_stop_rides_its_tranche_through_every_edit() {
        let mut p = plan_init();
        for t in &mut p.tranches {
            t.on = Some(spx());
        }
        let p = p
            .reprice("a", Leg::Stop, d("99.77"))
            .resplit(0, q(250), q(MAGNET))
            .cancel_target("b")
            .spawn_target("e", d("101.77"))
            .cancel_stop("c");
        assert!(
            p.tranches.iter().all(|t| t.on == Some(spx())),
            "{:?}",
            p.tranches
        );
    }

    #[test]
    fn a_fire_never_moves_an_on_stop_and_a_drawn_stop_clears_on() {
        let mut p = plan_init();
        p.tranches[2].on = Some(spx());
        let after = p.clone().tighten_stops(breakeven());
        assert_eq!(
            after.tranches[2].stop,
            book_stop(),
            "a rule's price is the position's; an on stop is in another symbol's points"
        );
        assert_eq!(after.tranches[0].stop, breakeven());
        let drawn = p.place_stop(d("99.77"));
        assert!(drawn.tranches.iter().all(|t| t.on.is_none()));
    }

    #[test]
    fn tighten_stops_mirrors_the_direction_on_a_short() {
        let p = br_init(Side::Sell)
            .spawn_target("b1", d("100.17"))
            .place_stop(d("100.97"));
        let tighter = p.clone().tighten_stops(d("100.67"));
        assert!(tighter.rail().iter().all(|t| t.stop == d("100.67")));
        let looser = p.clone().tighten_stops(d("101.37"));
        assert!(
            looser.rail().iter().all(|t| t.stop == d("100.97")),
            "a HIGHER stop is looser on a short and must not be written"
        );
    }

    #[test]
    fn a_fire_can_no_longer_loosen_a_stop_the_human_already_tightened() {
        let p = plan_init()
            .reprice("b", Leg::Stop, d("100.57"))
            .fire(Some(breakeven()));
        assert_eq!(
            qty_of(&p, "b"),
            q(200),
            "the manually tightened tranche is untouched in quantity"
        );
        let stop_of = |id: &str| p.tranches.iter().find(|t| t.id == id).unwrap().stop;
        assert_eq!(
            stop_of("b"),
            d("100.57"),
            "100.57 is already past breakeven; the fire must not drag it back down"
        );
        assert_eq!(
            stop_of("c"),
            breakeven(),
            "the untouched stop still moves up"
        );
    }

    #[test]
    fn cancelling_a_stop_is_the_only_way_to_uncover_shares() {
        let inv = plan_init().cancel_stop("c").invariants();
        assert!(!inv.all_covered);
        assert_eq!(inv.uncovered_qty, q(200));
        assert!(inv.conserved);
    }

    // ---- trading mode: the same engine, through the gestures ---------------

    #[test]
    fn mode_a_bare_position_is_one_tranche_holding_everything() {
        let inv = mode_plan_init().invariants();
        assert!(inv.conserved);
        assert_eq!(inv.open_tranches, 1);
        assert_eq!(inv.covered_qty, Decimal::ZERO);
        assert_eq!(inv.total_qty, q(600));
    }

    #[test]
    fn mode_one_two_three_four_drawn_targets_split_600_equally_at_the_lot() {
        assert_eq!(split_demo(1), vec![q(600)]);
        assert_eq!(split_demo(2), vec![q(300), q(300)]);
        assert_eq!(split_demo(3), vec![q(200), q(200), q(200)]);
        assert_eq!(split_demo(4), vec![q(150), q(150), q(150), q(150)]);
    }

    fn mode_two_legs() -> ExitPlan {
        mode_plan_init()
            .spawn_target("m1", d("101.37"))
            .spawn_target("m2", d("101.91"))
    }

    #[test]
    fn mode_two_spawned_legs_conserve_and_neither_is_covered_until_a_stop_is_drawn() {
        let inv = mode_two_legs().invariants();
        assert!(inv.conserved);
        assert_eq!(inv.open_tranches, 2);
        assert_eq!(inv.covered_qty, Decimal::ZERO);
        assert_eq!(inv.uncovered_qty, q(600));
    }

    #[test]
    fn mode_drawing_the_stop_covers_every_share_at_one_price() {
        let p = mode_two_legs().place_stop(book_stop());
        let inv = p.invariants();
        assert!(inv.all_covered);
        assert_eq!(inv.covered_qty, q(600));
        let lines = p.stop_lines();
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].tranches.len(), 2);
        assert_eq!(lines[0].price, book_stop());
    }

    #[test]
    fn mode_resplitting_spawned_legs_on_the_rail_still_sums_to_600() {
        let p = mode_two_legs()
            .place_stop(book_stop())
            .resplit(0, q(450), q(MAGNET));
        assert!(p.invariants().conserved);
        assert_eq!(qty_of(&p, "m1"), q(450));
        assert_eq!(qty_of(&p, "m2"), q(150));
    }

    #[test]
    fn mode_cancelling_a_spawned_leg_donates_its_shares_back_never_deletes_them() {
        let p = mode_two_legs().place_stop(book_stop()).cancel_target("m2");
        let inv = p.invariants();
        assert!(inv.conserved);
        assert!(inv.all_covered);
        assert_eq!(inv.total_qty, q(600));
        assert_eq!(qty_of(&p, "run"), q(300));
    }

    #[test]
    fn mode_gestures_on_a_live_draft_conserve_its_own_total_and_leave_nothing_uncovered() {
        let base = mode_plan_init();
        let total = base.invariants().total_qty;
        let p = base
            .clone()
            .spawn_target("m1", d("101.37"))
            .spawn_target("m2", d("101.91"))
            .place_stop(book_stop())
            .resplit(0, q(350), q(MAGNET))
            .cancel_target("m2");
        let inv = p.invariants();
        assert_eq!(inv.total_qty, total);
        assert!(inv.all_covered);
        assert_eq!(base.invariants().total_qty, total);
    }

    // ---- the bracket over an unfilled order: same engine, other tenant -----

    #[test]
    fn bracket_is_written_over_the_orders_quantity_not_the_positions() {
        let p = br_init(Side::Buy);
        let inv = p.invariants();
        assert_eq!(inv.total_qty, q(200));
        assert_eq!(inv.anchor_qty, q(200));
        assert_ne!(inv.total_qty, position_qty());
        assert!(inv.total_qty <= q(400));
        assert_eq!(inv.open_tranches, 1);
        assert!(inv.conserved);
    }

    fn br_full() -> ExitPlan {
        br_init(Side::Buy)
            .spawn_target("b1", d("101.17"))
            .spawn_target("b2", d("101.67"))
            .place_stop(d("100.37"))
    }

    #[test]
    fn bracket_two_legs_split_the_order_equally_and_one_stop_covers_all_of_it() {
        let p = br_full();
        let inv = p.invariants();
        assert_eq!(rail_qtys(&p), vec![q(100), q(100)]);
        assert_eq!(inv.total_qty, q(200));
        assert!(inv.all_covered);
        assert_eq!(inv.open_tranches, 2);
    }

    #[test]
    fn bracket_resizing_the_order_resplits_the_bracket_rather_than_orphaning_it() {
        let p = br_full().absorb(q(60));
        let inv = p.invariants();
        assert_eq!(inv.total_qty, q(260));
        assert!(inv.all_covered);
        assert!(inv.conserved);
    }

    #[test]
    fn bracket_over_a_sell_counts_nearest_first_down_from_the_entry() {
        let p = br_init(Side::Sell)
            .spawn_target("b1", d("100.17"))
            .spawn_target("b2", d("99.67"));
        let labels = p.labels();
        assert_eq!(labels["b1"], TrancheLabel::Take(1));
        assert_eq!(labels["b2"], TrancheLabel::Take(2));
        let rail = p.rail();
        assert!(rail[0].take > rail[1].take);
    }

    #[test]
    fn bracket_over_a_long_numbers_the_same_rule_upward_on_the_same_comparator() {
        let p = br_init(Side::Buy)
            .spawn_target("b1", d("101.17"))
            .spawn_target("b2", d("101.67"));
        assert_eq!(p.labels()["b1"], TrancheLabel::Take(1));
        assert_eq!(p.labels()["b2"], TrancheLabel::Take(2));
    }

    // ---- insert-anywhere renumbering ---------------------------------------

    #[test]
    fn a_target_inserted_between_two_live_ones_renumbers_by_price_not_by_arrival() {
        let before = mode_plan_init()
            .spawn_target("m1", d("101.07"))
            .spawn_target("m2", d("101.87"));
        assert_eq!(before.labels()["m1"], TrancheLabel::Take(1));
        assert_eq!(before.labels()["m2"], TrancheLabel::Take(2));

        let after = before.spawn_target("m3", d("101.47"));
        assert_eq!(after.labels()["m1"], TrancheLabel::Take(1));
        assert_eq!(after.labels()["m3"], TrancheLabel::Take(2));
        assert_eq!(after.labels()["m2"], TrancheLabel::Take(3));
    }

    #[test]
    fn and_the_insert_resplits_equally_rather_than_inventing_shares() {
        let p = mode_plan_init()
            .spawn_target("m1", d("101.07"))
            .spawn_target("m2", d("101.87"))
            .spawn_target("m3", d("101.47"));
        assert_eq!(p.invariants().total_qty, q(600));
        assert_eq!(rail_qtys(&p), vec![q(200), q(200), q(200)]);
    }

    #[test]
    fn the_bracket_renumbers_on_the_same_rule_one_comparator_both_tenants() {
        let p = br_init(Side::Buy)
            .spawn_target("b1", d("101.17"))
            .spawn_target("b2", d("101.87"))
            .spawn_target("b3", d("101.52"));
        assert_eq!(p.labels()["b1"], TrancheLabel::Take(1));
        assert_eq!(p.labels()["b3"], TrancheLabel::Take(2));
        assert_eq!(p.labels()["b2"], TrancheLabel::Take(3));
    }

    #[test]
    fn moving_the_order_translates_its_bracket_rigidly_the_offsets_are_invariant() {
        let entry = d("100.62");
        let delta = d("0.30");
        let p = br_init(Side::Buy)
            .spawn_target("b1", d("101.17"))
            .spawn_target("b2", d("101.87"))
            .place_stop(d("100.17"));
        let offsets = |plan: &ExitPlan, anchor: Decimal| -> Vec<Decimal> {
            let mut out: Vec<Decimal> = plan
                .rail()
                .iter()
                .filter_map(|t| t.take)
                .map(|v| v - anchor)
                .collect();
            out.push(plan.rail()[0].stop - anchor);
            out
        };
        let before = offsets(&p, entry);
        let moved = p
            .reprice("b1", Leg::Take, d("101.17") + delta)
            .reprice("b2", Leg::Take, d("101.87") + delta)
            .place_stop(d("100.17") + delta);
        assert_eq!(offsets(&moved, entry + delta), before);
    }
}
