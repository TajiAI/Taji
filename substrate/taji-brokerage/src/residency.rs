//! The residency compile -- where each leg of an [`ExitPlan`] actually rests.
//!
//! Pure: no I/O, no async, no wall clock, no venue identity. [`compile`] takes
//! a plan, ONE venue's [`ProtectionCapability`] for ONE asset class, and a
//! narrow context, and returns the exact venue-resident / taji-supervised split
//! plus the number a reader actually asks for -- how many shares keep a stop if
//! this app dies ([`ResidencySplit::crash`]).
//!
//! # An Order-anchored plan is one composite
//!
//! [`entry_order`] is the compile's entry-side counterpart: a plan drawn over an
//! ORDER is one `Order` whose exits are its seated tranches, each with its own
//! take and stop. The venue holds it natively or the adapter fans it out under
//! one ack; placing it is the caller's.
//!
//! # The two steps, and which one is here
//!
//! Residency compiles ACCOUNT FIRST, then capability. Step 1 -- seating
//! the rail into the accounts the book records -- is the caller's, because an
//! order can only rest at the venue holding those shares and this module is
//! handed one venue at a time. What is here is step 2, decided per account and
//! only inside it.
//!
//! # Sessions gate executability, never seating
//!
//! A regular-session-only stop still RESTS at the venue around the clock
//! (measured: a standalone stop and stop-limit rested and were
//! canceled live at ~00:14 ET) -- it is dormant outside its session set and
//! fires at the next regular open. So the split is computed once and the crash
//! column is computed per session, with two numbers: `live` and `at_open`. They
//! are never summed into one "protected" figure.

use rust_decimal::Decimal;

use crate::InstrumentClass;
use crate::capabilities::{
    DirectionScope, EquitySession, NativeBracket, ProtectionCapability, ProtectiveScope,
    RestingProtective, SessionSet, StructureScope,
};
use crate::intent::{Exec, OcaMode, OrderKind, Side, Stop, Tif, Tranche as Exit, Unsupported};
use crate::order::{ExitPlan, Leg, PlanAnchor, Tranche};

// ---- the tier derivation ---------------------------------------------------

/// Why a whole (venue, class) is supervised. `Unverified` is epistemic --
/// nobody established the fact, or access failed; `VerifiedNo` is a measured
/// refusal, and the two must never render alike.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SupervisedCause {
    Unverified,
    MalformedDeclaration,
    VerifiedNo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Tier {
    NativePair,
    RestingOnly,
    SupervisedOnly { cause: SupervisedCause },
}

/// What a surface may say. Coarser than [`Tier`] on purpose: a reader is owed
/// the distinction between "supervised because the venue refuses" and
/// "supervised because nobody asked", and owed nothing about WHICH way a
/// declaration was malformed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum TierRendering {
    NativePair,
    RestingOnly,
    Supervised,
    Unverified,
}

impl Tier {
    pub fn rendering(&self) -> TierRendering {
        match self {
            Tier::NativePair => TierRendering::NativePair,
            Tier::RestingOnly => TierRendering::RestingOnly,
            Tier::SupervisedOnly {
                cause: SupervisedCause::VerifiedNo,
            } => TierRendering::Supervised,
            Tier::SupervisedOnly {
                cause: SupervisedCause::Unverified | SupervisedCause::MalformedDeclaration,
            } => TierRendering::Unverified,
        }
    }
}

/// Does the venue hold a pair construct at all. The two words differ only in
/// WHICH anchor can seat one, which [`seat_native_pairs`] reads; the tier rows
/// are the same for both.
pub fn holds_a_pair(declared: NativeBracket) -> bool {
    matches!(
        declared,
        NativeBracket::BracketNative | NativeBracket::PairOnPosition
    )
}

/// The ordered match: evaluated top-down, first match wins, final row
/// unconditional -- so it is total by construction rather than by a test.
///
/// `BracketNative` with a usable depth but `oco: false` deliberately falls
/// THROUGH to the resting/supervised rows: without cancel-on-fill at the venue,
/// a filled target leaves the stop working, and the fill-to-cancel race is
/// exactly what a native pair is supposed to remove.
pub fn tier(cap: &ProtectionCapability) -> Tier {
    // 1. a real native pair: the construct, a depth to seat into, and
    //    cancel-on-fill at the venue.
    if holds_a_pair(cap.native_bracket) && cap.oco && cap.bracket_depth >= Some(1) {
        return Tier::NativePair;
    }
    // 2. a pair construct with no usable depth is a MALFORMED declaration --
    //    representable on purpose, and it reads `Unverified`, never `No`.
    if holds_a_pair(cap.native_bracket) && cap.bracket_depth < Some(1) {
        return Tier::SupervisedOnly {
            cause: SupervisedCause::MalformedDeclaration,
        };
    }
    // 3. the venue holds a standalone protective, unconditionally or in scope.
    let rests = match cap.resting_protective {
        RestingProtective::Yes | RestingProtective::Scoped(_) => true,
        RestingProtective::No | RestingProtective::Unverified => false,
    };
    if rests {
        return Tier::RestingOnly;
    }
    // 4. unconditional.
    let unestablished = cap.native_bracket == NativeBracket::Unverified
        || cap.resting_protective == RestingProtective::Unverified;
    Tier::SupervisedOnly {
        cause: if unestablished {
            SupervisedCause::Unverified
        } else {
            SupervisedCause::VerifiedNo
        },
    }
}

// ---- the compile's inputs --------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PositionStructure {
    SingleLeg,
    MultiLeg,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResidencyCtx {
    pub class: InstrumentClass,
    /// Equities are always `SingleLeg`; the axis exists for option structures.
    pub structure: PositionStructure,
    /// ET minutes since midnight at the placement moment. `None` = no clock
    /// supplied; every `entry_window` predicate resolves NOT satisfied (the
    /// safe direction: supervise). Keeps the compile pure and clockless.
    pub placement_et_min: Option<u16>,
}

// ---- the compile's output --------------------------------------------------

/// One venue-held group over one tranche's shares: a bracket/OCO pair (a live
/// target and its stop), or, for an Order-anchored tranche with no live target,
/// an OTO holding its stop alone; over a held position, a lone take or a lone
/// stop.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct NativePairSeat {
    pub tranche_id: String,
    /// The tranche's shares -- what the crash column counts when `legs` holds
    /// a stop.
    pub qty: Decimal,
    /// ALWAYS [`SessionSet::regular_only`]. See [`compile`].
    pub sessions: SessionSet,
    pub legs: SeatLegs,
}

/// Which legs a seat's venue order holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SeatLegs {
    Pair,
    Take,
    Stop,
}

/// The single standalone protective a RESTING-ONLY venue holds for the whole
/// position: the outermost stop line over every covered open share.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ResidentStop {
    pub price: Decimal,
    pub qty: Decimal,
    pub tranches: Vec<String>,
    pub sessions: SessionSet,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SupervisedLeg {
    pub tranche_id: String,
    pub leg: Leg,
    pub qty: Decimal,
    pub cause: SupervisionCause,
}

/// Why one leg is worked by taji rather than resting at the venue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SupervisionCause {
    /// The whole (venue, class) is supervised.
    Tier(SupervisedCause),
    /// This tranche took no native seat -- the venue's depth did not reach it,
    /// it carries no drawn stop, or it is a Position-anchored stop with no
    /// target where the row rests no standalone stop for this plan.
    DepthExhausted,
    /// An Order-anchored tranche at a
    /// [`crate::capabilities::NativeBracket::PairOnPosition`] venue, which
    /// attaches no pair to an entry: it seats over the shares once the entry
    /// is done, as the Position compile would seat it, and is held until then.
    SeatOnFill,
    /// Targets never rest on a RESTING-ONLY venue: the one thing that rests is
    /// the stop.
    RestingOnlyTarget,
    /// Covered by the resident stop; the tighter per-tranche stop is worked
    /// locally. These shares are crash-protected -- at the outer price.
    StopDifferential,
    /// The resident stop's tranche, handed back by a caller that places no
    /// standalone stop ([`ResidencySplit::supervise_resident_stop`]).
    ResidentUnplaced,
    ScopeDirection,
    ScopeStructure,
    EntryWindowClosed,
    /// The stop is judged on another symbol's stream; no venue can hold it.
    JudgedOnAnother,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ResidencySplit {
    pub tier: Tier,
    /// Nearest-first; empty unless the tier is `NativePair`. An Order-anchored
    /// runner with a drawn stop seats here as an OTO.
    pub native_pairs: Vec<NativePairSeat>,
    /// `Some` only under `RestingOnly`.
    pub resident_stop: Option<ResidentStop>,
    /// Every non-resident live leg, with its cause.
    pub supervised: Vec<SupervisedLeg>,
}

/// Shares that keep a stop if this app dies, for one session. The two numbers
/// are NEVER summed into one "protected" figure: `live` is the only one a
/// surface may call "protected now".
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CrashShares {
    pub live: Decimal,
    pub at_open: Decimal,
}

// ---- the compile -----------------------------------------------------------

/// Compile one plan against ONE venue's capability for ONE asset class.
///
/// Native-pair seats always take [`SessionSet::regular_only`], read from no
/// declaration: the standalone `sessions` axis measures the venue's protective
/// TYPES, and a native pair's session rule is a property of the ORDER CLASS.
pub fn compile(plan: &ExitPlan, cap: &ProtectionCapability, ctx: &ResidencyCtx) -> ResidencySplit {
    let tier = tier(cap);
    match tier {
        Tier::NativePair => seat_native_pairs(plan, cap, ctx, tier),
        Tier::RestingOnly => seat_resting(plan, cap, ctx, tier),
        Tier::SupervisedOnly { cause } => {
            supervise_whole_plan(plan, tier, SupervisionCause::Tier(cause))
        }
    }
}

/// Seat the pairs, branching on the plan's TENANT.
///
/// A Position-anchored plan asks the venue to hold N protective seats over ONE
/// held position, and `bracket_depth` is exactly the ceiling on that: a
/// tranche seats as its pair, its lone take, or its lone stop where the row
/// rests a standalone stop for this plan, each one seat. An
/// Order-anchored plan asks nothing of the kind: each stopped tranche is placed
/// as its OWN group -- a bracket with a live target, an OTO without one -- so
/// there is no per-position ceiling to exhaust. The depth counter is therefore
/// read for `Position` only -- `Tier::NativePair` still requires
/// `bracket_depth >= Some(1)`, so an Order-anchored plan never seats at a venue
/// that declares no bracket at all.
///
/// A [`NativeBracket::PairOnPosition`] venue attaches no pair to an entry, so an
/// Order-anchored plan seats NOTHING there -- depth 0 -- and
/// [`entry_order`] yields a plain entry. What the Position compile would seat
/// over the same rail, up to the venue's depth, is supervised
/// [`SupervisionCause::SeatOnFill`]: it seats once the entry is done.
fn seat_native_pairs(
    plan: &ExitPlan,
    cap: &ProtectionCapability,
    ctx: &ResidencyCtx,
    tier: Tier,
) -> ResidencySplit {
    let on_fill = matches!(plan.anchor, PlanAnchor::Order { .. })
        && cap.native_bracket == NativeBracket::PairOnPosition;
    let depth = match plan.anchor {
        PlanAnchor::Position { .. } => usize::from(cap.bracket_depth.unwrap_or(0)),
        PlanAnchor::Order { .. } if on_fill => 0,
        PlanAnchor::Order { .. } => usize::MAX,
    };
    let mut fill_depth = if on_fill {
        usize::from(cap.bracket_depth.unwrap_or(0))
    } else {
        0
    };
    let stop_rests = match cap.resting_protective {
        RestingProtective::Yes => true,
        RestingProtective::Scoped(s) => admits(&s, plan, ctx).is_ok(),
        RestingProtective::No | RestingProtective::Unverified => false,
    };
    let mut native_pairs: Vec<NativePairSeat> = Vec::new();
    let mut supervised = Vec::new();
    for t in open_rail(plan) {
        if t.on.is_some() {
            supervise_tranche(t, SupervisionCause::JudgedOnAnother, &mut supervised);
            continue;
        }
        // What a tranche seats as over a held position.
        let held_legs = match (is_live_target(t), !t.stop_off) {
            (true, true) => Some(SeatLegs::Pair),
            (true, false) => Some(SeatLegs::Take),
            (false, true) => stop_rests.then_some(SeatLegs::Stop),
            (false, false) => None,
        };
        let legs = match (plan.anchor, is_live_target(t), !t.stop_off) {
            (PlanAnchor::Position { .. }, ..) => held_legs,
            (_, true, true) => Some(SeatLegs::Pair),
            // An Order-anchored runner's stop rides its entry as an OTO.
            (PlanAnchor::Order { .. }, false, true) => Some(SeatLegs::Stop),
            (PlanAnchor::Order { .. }, true, false) | (_, false, false) => None,
        };
        if let Some(legs) = legs
            && native_pairs.len() < depth
        {
            native_pairs.push(NativePairSeat {
                tranche_id: t.id.clone(),
                qty: t.qty,
                sessions: SessionSet::regular_only(),
                legs,
            });
            continue;
        }
        if held_legs.is_some() && fill_depth > 0 {
            fill_depth -= 1;
            supervise_tranche(t, SupervisionCause::SeatOnFill, &mut supervised);
            continue;
        }
        supervise_tranche(t, SupervisionCause::DepthExhausted, &mut supervised);
    }
    ResidencySplit {
        tier,
        native_pairs,
        resident_stop: None,
        supervised,
    }
}

// ---- the entry side of an Order-anchored plan -----------------------------

/// The one order an Order-anchored plan's entry is, and which plan tranche each
/// of its exits is.
#[derive(Debug, Clone, PartialEq)]
pub struct EntryOrder {
    pub kind: OrderKind,
    /// The plan tranches the order buys, in rail order: exit `i`, where the
    /// compile seated them, is tranche `i`'s pair.
    pub tranches: Vec<String>,
}

/// The whole anchor at one `entry`, every open tranche one exit -- its live
/// target as the take, its stop -- in rail order, where the compile seated
/// them; no exits where it seated none (the venue attaches no pair to an entry,
/// or the tier is not a native pair).
///
/// `None` for a Position-anchored plan: those exits are drawn over shares
/// already held, and there is no entry.
///
/// # Errors
/// [`OrderKind::protected_entry`]'s, and a plan only part of which seated (a
/// stop turned off): the unseated shares would ride the composite with no exit.
pub fn entry_order(
    plan: &ExitPlan,
    split: &ResidencySplit,
    symbol: &str,
    entry: Exec,
    tif: Tif,
    session: Option<EquitySession>,
) -> Result<Option<EntryOrder>, Unsupported> {
    if let PlanAnchor::Position { .. } = plan.anchor {
        return Ok(None);
    }
    let rail = open_rail(plan);
    let seated: Vec<&&Tranche> = rail
        .iter()
        .filter(|t| {
            split
                .native_pairs
                .iter()
                .any(|seat| seat.tranche_id == t.id)
        })
        .collect();
    if !seated.is_empty() && seated.len() < rail.len() {
        return Err(Unsupported(
            "a tranche with its stop off rides no composite".into(),
        ));
    }
    let exits = seated
        .iter()
        .map(|t| Exit {
            qty: t.qty,
            take: t.take.filter(|_| is_live_target(t)),
            stop: Stop {
                price: t.stop,
                limit: None,
                adjust: None,
            },
            oca: OcaMode::default(),
        })
        .collect();
    Ok(Some(EntryOrder {
        kind: OrderKind::protected_entry(
            symbol,
            plan.side,
            rail.iter().map(|t| t.qty).sum(),
            entry,
            tif,
            session,
            exits,
        )?,
        tranches: rail.iter().map(|t| t.id.clone()).collect(),
    }))
}

fn seat_resting(
    plan: &ExitPlan,
    cap: &ProtectionCapability,
    ctx: &ResidencyCtx,
    tier: Tier,
) -> ResidencySplit {
    let (scope, sessions) = match cap.resting_protective {
        // The `Yes` contract requires the session dimension affirmatively
        // established, so `Yes` IS every session.
        RestingProtective::Yes => (None, SessionSet::all()),
        RestingProtective::Scoped(s) => (Some(s), s.sessions),
        // `tier()`'s row 3 admits only `Yes`/`Scoped`; this arm exists so the
        // match carries no wildcard a new variant could hide behind.
        RestingProtective::No | RestingProtective::Unverified => {
            return supervise_whole_plan(
                plan,
                tier,
                SupervisionCause::Tier(SupervisedCause::VerifiedNo),
            );
        }
    };
    if let Some(scope) = scope
        && let Err(cause) = admits(&scope, plan, ctx)
    {
        // A `Scoped` that does not admit rests nothing at all: the venue's
        // support is real but not for THIS plan.
        return supervise_whole_plan(plan, tier, cause);
    }

    // At most ONE venue-resident protective, and it is the stop: the full
    // covered open quantity at the OUTERMOST stop line -- the crash floor that
    // covers every covered share at the worst case.
    let covered: Vec<&Tranche> = open_rail(plan)
        .into_iter()
        .filter(|t| !t.stop_off && t.on.is_none())
        .collect();
    let qty: Decimal = covered.iter().map(|t| t.qty).sum();
    let resident_stop = if qty > Decimal::ZERO {
        Some(ResidentStop {
            price: outermost_stop(plan.side, &covered),
            qty,
            tranches: covered.iter().map(|t| t.id.clone()).collect(),
            sessions,
        })
    } else {
        None
    };

    let mut supervised = Vec::new();
    for t in open_rail(plan) {
        if is_live_target(t) {
            supervised.push(leg(t, Leg::Take, SupervisionCause::RestingOnlyTarget));
        }
        if t.stop_off {
            continue;
        }
        if t.on.is_some() {
            supervised.push(leg(t, Leg::Stop, SupervisionCause::JudgedOnAnother));
            continue;
        }
        let differs = resident_stop.as_ref().is_some_and(|rs| rs.price != t.stop);
        if differs {
            supervised.push(leg(t, Leg::Stop, SupervisionCause::StopDifferential));
        }
    }
    ResidencySplit {
        tier,
        native_pairs: Vec::new(),
        resident_stop,
        supervised,
    }
}

fn supervise_whole_plan(plan: &ExitPlan, tier: Tier, cause: SupervisionCause) -> ResidencySplit {
    let mut supervised = Vec::new();
    for t in open_rail(plan) {
        supervise_tranche(t, cause, &mut supervised);
    }
    ResidencySplit {
        tier,
        native_pairs: Vec::new(),
        resident_stop: None,
        supervised,
    }
}

/// Scope resolution. Every match is exhaustive with NO wildcard arm -- that is
/// where a new condition variant fails to compile instead of silently widening
/// a `Yes`.
fn admits(
    scope: &ProtectiveScope,
    plan: &ExitPlan,
    ctx: &ResidencyCtx,
) -> Result<(), SupervisionCause> {
    match scope.direction {
        DirectionScope::Any => {}
        // A long's exits are sells that close; a short's exits are buys to
        // close, which this scope refuses.
        DirectionScope::SellToCloseOnly => match plan.side {
            Side::Buy => {}
            Side::Sell => return Err(SupervisionCause::ScopeDirection),
        },
    }
    match scope.structure {
        StructureScope::Any => {}
        StructureScope::SingleLegOnly => match ctx.structure {
            PositionStructure::SingleLeg => {}
            PositionStructure::MultiLeg => return Err(SupervisionCause::ScopeStructure),
        },
    }
    match scope.entry_window {
        None => {}
        Some(w) => match ctx.placement_et_min {
            Some(m) if w.open_min <= m && m < w.close_min => {}
            Some(_) | None => return Err(SupervisionCause::EntryWindowClosed),
        },
    }
    Ok(())
}

// ---- the crash column and the honesty row ----------------------------------

impl ResidencySplit {
    /// Shares that keep a stop if this app dies, for session `s`:
    /// `live` = under a resident stop executable in `s`; `at_open` = under a
    /// resident stop DORMANT in `s`, which fires at the next regular open.
    /// Supervised shares appear in NEITHER number, ever.
    pub fn crash(&self, s: EquitySession) -> CrashShares {
        let mut out = CrashShares {
            live: Decimal::ZERO,
            at_open: Decimal::ZERO,
        };
        let mut fold = |qty: Decimal, sessions: SessionSet| {
            if sessions.contains(s) {
                out.live += qty;
            } else {
                out.at_open += qty;
            }
        };
        for seat in &self.native_pairs {
            if seat.legs != SeatLegs::Take {
                fold(seat.qty, seat.sessions);
            }
        }
        if let Some(rs) = &self.resident_stop {
            fold(rs.qty, rs.sessions);
        }
        out
    }

    /// Hand the resident stop to taji: each covered tranche's own stop becomes
    /// a supervised leg, its `StopDifferential` with it, and no share keeps a
    /// stop if this app dies.
    pub fn supervise_resident_stop(&mut self, plan: &ExitPlan) {
        let Some(rs) = self.resident_stop.take() else {
            return;
        };
        self.supervised
            .retain(|l| l.cause != SupervisionCause::StopDifferential);
        for t in open_rail(plan)
            .into_iter()
            .filter(|t| rs.tranches.contains(&t.id))
        {
            self.supervised
                .push(leg(t, Leg::Stop, SupervisionCause::ResidentUnplaced));
        }
    }

    pub fn resident_stop_qty(&self) -> Decimal {
        self.resident_stop
            .as_ref()
            .map_or(Decimal::ZERO, |rs| rs.qty)
    }

    /// Shares whose stop is worked by taji rather than resting at the venue.
    ///
    /// STOP legs only -- a supervised TARGET is work, not an unprotected share,
    /// and counting it would double-count a tranche. `StopDifferential` is
    /// excluded for the same reason: those shares already rest under the
    /// resident stop, and the differential is the tighter PRICE, not the
    /// coverage. So this and [`Self::crash`] partition the covered open
    /// quantity, with no share in both and none lost.
    pub fn supervised_qty(&self) -> Decimal {
        self.supervised
            .iter()
            .filter(|l| l.leg == Leg::Stop && l.cause != SupervisionCause::StopDifferential)
            .map(|l| l.qty)
            .sum()
    }
}

/// Can taji actually work the supervised half right now? It is taken as a
/// parameter; the caller owns the real inputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Workability {
    Workable,
    Unworkable(UnworkableCause),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum UnworkableCause {
    DataStaleBeyondBound,
    VenueDisconnected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SupervisedRender {
    Armed,
    Unworked,
}

/// One row of the account table (`trade.chart.residency.accounts`), DATA
/// ONLY -- the surface renders it.
///
/// Fields are PRIVATE and [`Self::from_split`] is the only constructor, which
/// is the mechanism rather than a convention: the crash column is COMPUTED,
/// never typed, so no caller can hand a surface a number the compile did not
/// derive.
#[derive(Debug, Clone, PartialEq)]
pub struct AccountResidencyRow {
    account: String,
    broker_id: String,
    split: ResidencySplit,
    native_pair_tranches: Vec<String>,
    workability: Workability,
}

impl AccountResidencyRow {
    pub fn from_split(
        account: &str,
        broker_id: &str,
        split: &ResidencySplit,
        workability: Workability,
    ) -> Self {
        Self {
            account: account.to_string(),
            broker_id: broker_id.to_string(),
            split: split.clone(),
            native_pair_tranches: split
                .native_pairs
                .iter()
                .map(|s| s.tranche_id.clone())
                .collect(),
            workability,
        }
    }

    /// Display value. Never branched on.
    pub fn account(&self) -> &str {
        &self.account
    }

    /// Display value. Never branched on.
    pub fn broker_id(&self) -> &str {
        &self.broker_id
    }

    pub fn crash(&self, s: EquitySession) -> CrashShares {
        self.split.crash(s)
    }

    /// Which tranche took the native pair.
    pub fn native_pair_tranches(&self) -> &[String] {
        &self.native_pair_tranches
    }

    pub fn resident_stop_qty(&self) -> Decimal {
        self.split.resident_stop_qty()
    }

    pub fn supervised_qty(&self) -> Decimal {
        self.split.supervised_qty()
    }

    /// An unworkable supervisor renders `Unworked`, ALWAYS: a supervised leg
    /// taji cannot work is not armed, and saying otherwise is the lie the
    /// honesty surface exists to refuse.
    pub fn supervised_render(&self) -> SupervisedRender {
        match self.workability {
            Workability::Workable => SupervisedRender::Armed,
            Workability::Unworkable(_) => SupervisedRender::Unworked,
        }
    }

    pub fn tier_rendering(&self) -> TierRendering {
        self.split.tier.rendering()
    }
}

// ---- internals -------------------------------------------------------------

/// The rail, restricted to tranches that still hold shares that can move.
fn open_rail(plan: &ExitPlan) -> Vec<&Tranche> {
    plan.rail()
        .into_iter()
        .filter(|t| t.qty > Decimal::ZERO && !t.filled)
        .collect()
}

/// Still claims a price: what a native pair's target leg would be.
fn is_live_target(t: &Tranche) -> bool {
    t.take.is_some() && !t.cancelled
}

fn leg(t: &Tranche, which: Leg, cause: SupervisionCause) -> SupervisedLeg {
    SupervisedLeg {
        tranche_id: t.id.clone(),
        leg: which,
        qty: t.qty,
        cause,
    }
}

fn supervise_tranche(t: &Tranche, cause: SupervisionCause, out: &mut Vec<SupervisedLeg>) {
    if is_live_target(t) {
        out.push(leg(t, Leg::Take, cause));
    }
    // A tranche with no stop DRAWN has no stop leg to work -- it is uncovered,
    // which is a different thing from supervised, and it must reach neither
    // crash number.
    if !t.stop_off {
        out.push(leg(t, Leg::Stop, cause));
    }
}

/// The worst-case stop line over the covered tranches: the lowest for a long,
/// the highest for a short.
fn outermost_stop(side: Side, covered: &[&Tranche]) -> Decimal {
    let stops = covered.iter().map(|t| t.stop);
    let outer = match side {
        Side::Buy => stops.min(),
        Side::Sell => stops.max(),
    };
    outer.expect("callers seat a resident stop only over a non-empty covered set")
}

// `Leg` is `order.rs`'s, and `order.rs` carries no serde derives on purpose --
// the plan is not journaled. The impls live HERE rather than there for the same
// reason `fsm.rs` implements `Ord` for `Leg` rather than deriving it upstream:
// this module's storage needs leave the plan model untouched. The wire shape is
// exactly what a derive would produce.
impl serde::Serialize for Leg {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(match self {
            Leg::Take => "Take",
            Leg::Stop => "Stop",
        })
    }
}

impl<'de> serde::Deserialize<'de> for Leg {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let name = <String as serde::Deserialize>::deserialize(d)?;
        match name.as_str() {
            "Take" => Ok(Leg::Take),
            "Stop" => Ok(Leg::Stop),
            other => Err(serde::de::Error::unknown_variant(other, &["Take", "Stop"])),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capabilities::Tri;
    use crate::supervisor::{Judge, On, Predicate};

    fn d(n: i64) -> Decimal {
        Decimal::new(n, 0)
    }

    fn spx() -> On {
        On {
            symbol: crate::parse_item("index:SPX").expect("an item"),
            judge: Judge::Tick,
            predicate: Predicate::Le,
        }
    }

    fn native_pair() -> ProtectionCapability {
        ProtectionCapability {
            native_bracket: NativeBracket::BracketNative,
            bracket_depth: Some(3),
            oco: true,
            resting_protective: RestingProtective::Yes,
            duplicate_protective_ok: Tri::No,
        }
    }

    fn resting_only() -> ProtectionCapability {
        ProtectionCapability {
            native_bracket: NativeBracket::None,
            bracket_depth: None,
            oco: false,
            resting_protective: RestingProtective::Yes,
            duplicate_protective_ok: Tri::No,
        }
    }

    fn ctx() -> ResidencyCtx {
        ResidencyCtx {
            class: InstrumentClass::Option,
            structure: PositionStructure::SingleLeg,
            placement_et_min: None,
        }
    }

    /// A long two-contract plan: `t1` a target over an `on` stop, `run` a
    /// runner over its own stop at 2.
    fn plan(anchor: PlanAnchor) -> ExitPlan {
        ExitPlan::from_tranches(
            anchor,
            Side::Buy,
            d(1),
            vec![
                Tranche::take("t1", d(1), d(9), d(5800)).on(spx()),
                Tranche::runner("run", d(1), d(2)),
            ],
        )
        .expect("the fixture conserves")
    }

    fn causes(split: &ResidencySplit) -> Vec<(&str, Leg, SupervisionCause)> {
        split
            .supervised
            .iter()
            .map(|l| (l.tranche_id.as_str(), l.leg, l.cause))
            .collect()
    }

    #[test]
    fn residency_never_seats_an_on_tranche_at_a_native_pair_venue() {
        let split = compile(
            &plan(PlanAnchor::Order { qty: d(2) }),
            &native_pair(),
            &ctx(),
        );
        assert_eq!(
            split
                .native_pairs
                .iter()
                .map(|s| s.tranche_id.as_str())
                .collect::<Vec<_>>(),
            vec!["run"],
            "depth 3 remains, and t1 still seats nowhere"
        );
        assert_eq!(
            causes(&split),
            vec![
                ("t1", Leg::Take, SupervisionCause::JudgedOnAnother),
                ("t1", Leg::Stop, SupervisionCause::JudgedOnAnother),
            ]
        );
    }

    /// A lone stop judged on another symbol never rests at the venue as this
    /// symbol's stop, where the row rests a standalone one.
    #[test]
    fn residency_never_seats_a_lone_on_stop_over_a_position() {
        let plan = ExitPlan::from_tranches(
            PlanAnchor::Position { qty: d(1) },
            Side::Buy,
            d(1),
            vec![Tranche::runner("run", d(1), d(5800)).on(spx())],
        )
        .expect("the fixture conserves");
        let split = compile(&plan, &native_pair(), &ctx());
        assert!(split.native_pairs.is_empty(), "{:?}", split.native_pairs);
        assert_eq!(
            causes(&split),
            vec![("run", Leg::Stop, SupervisionCause::JudgedOnAnother)]
        );
    }

    #[test]
    fn residency_resident_stop_ignores_an_on_tranche() {
        let split = compile(
            &plan(PlanAnchor::Position { qty: d(2) }),
            &resting_only(),
            &ctx(),
        );
        let rs = split.resident_stop.as_ref().expect("run's stop rests");
        assert_eq!(rs.price, d(2), "never the outermost of an SPX level");
        assert_eq!(rs.qty, d(1));
        assert_eq!(rs.tranches, vec!["run".to_string()]);
        assert_eq!(
            causes(&split),
            vec![
                ("t1", Leg::Take, SupervisionCause::RestingOnlyTarget),
                ("t1", Leg::Stop, SupervisionCause::JudgedOnAnother),
            ]
        );
    }

    /// Every covered tranche keeps its OWN stop once handed to taji, never
    /// the outermost line, and nothing is left counted as crash-protected.
    #[test]
    fn residency_a_supervised_resident_stop_is_each_tranches_own_stop() {
        let plan = ExitPlan::from_tranches(
            PlanAnchor::Position { qty: d(2) },
            Side::Buy,
            d(1),
            vec![
                Tranche::take("t1", d(1), d(9), d(3)),
                Tranche::runner("run", d(1), d(2)),
            ],
        )
        .expect("the fixture conserves");
        let mut split = compile(&plan, &resting_only(), &ctx());
        split.supervise_resident_stop(&plan);
        assert!(split.resident_stop.is_none());
        assert_eq!(
            causes(&split),
            vec![
                ("t1", Leg::Take, SupervisionCause::RestingOnlyTarget),
                ("t1", Leg::Stop, SupervisionCause::ResidentUnplaced),
                ("run", Leg::Stop, SupervisionCause::ResidentUnplaced),
            ]
        );
        assert_eq!(split.supervised_qty(), d(2));
        let crash = split.crash(EquitySession::Regular);
        assert_eq!((crash.live, crash.at_open), (d(0), d(0)));
    }

    #[test]
    fn residency_an_order_plan_whose_only_tranche_is_on_enters_plain() {
        let plan = ExitPlan::from_tranches(
            PlanAnchor::Order { qty: d(1) },
            Side::Buy,
            d(1),
            vec![Tranche::runner("run", d(1), d(5800)).on(spx())],
        )
        .expect("the fixture conserves");
        let split = compile(&plan, &native_pair(), &ctx());
        assert!(split.native_pairs.is_empty());
        assert_eq!(
            causes(&split),
            vec![("run", Leg::Stop, SupervisionCause::JudgedOnAnother)]
        );
        let entry = entry_order(&plan, &split, "AMD", Exec::Market, Tif::Day, None)
            .expect("a plain entry")
            .expect("an Order-anchored plan has an entry");
        let OrderKind::Order { exits, .. } = entry.kind else {
            panic!("one order: {:?}", entry.kind)
        };
        assert!(
            exits.is_empty(),
            "the entry carries no venue stop at an SPX level"
        );
    }
}
