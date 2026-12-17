//! Residency gates: the tier derivation and the golden splits, the declaration
//! companion at integration level, and the honesty row.
//!
//! Every declaration below is the venue table, verbatim. They are VENUE
//! facts, so the goldens assert real seating against them rather than against a
//! synthetic input.
//!
//! # The five residency probes
//!
//! They sit at the bottom of the golden section. This module compiles only step 2
//! of residency (one venue at a time -- step 1, seating the rail into accounts, is
//! the caller's). So:
//!
//! 1. "A tranche never spans two accounts" is an account-partition fact. What is
//!    probed here is the per-leg form of it: a tranche is either seated or
//!    supervised, never both.
//! 2. A real bracket's stop leg covers the PARENT's quantity, so a pair protects
//!    its own tranche's shares and the rest supervise; crediting a whole
//!    account's shares to the venue once it holds any native pair would
//!    over-report the crash column.
//! 3. The pair follows the nearest live target: cancel the nearest target and
//!    the pair moves to the next one, seating no shares the plan no longer holds.

use rust_decimal::Decimal;
use taji_brokerage::intent::{Exec, Instrument, OrderKind, OrderWord, Tif};
use taji_brokerage::residency::{EntryOrder, SeatLegs, compile, entry_order, tier};
use taji_brokerage::{
    AccountResidencyRow, DirectionScope, EntryWindowEt, EquitySession, ExitPlan, InstrumentClass,
    Leg, NativeBracket, PlanAnchor, PositionStructure, ProtectionCapability, ProtectiveScope,
    ResidencyCtx, ResidencySplit, RestingProtective, SessionSet, Side, StructureScope,
    SupervisedCause, SupervisedRender, SupervisionCause, Tier, TierRendering, Tranche, Tri,
    UnworkableCause, Workability,
};

// ---- the venue declarations ------------------------------------------------

const RO: SessionSet = SessionSet::regular_only();

fn robinhood_equity() -> ProtectionCapability {
    ProtectionCapability {
        native_bracket: NativeBracket::None,
        bracket_depth: None,
        oco: false,
        resting_protective: RestingProtective::Scoped(ProtectiveScope {
            direction: DirectionScope::Any,
            structure: StructureScope::Any,
            sessions: RO,
            entry_window: None,
        }),
        duplicate_protective_ok: Tri::No,
    }
}

/// 9:45-16:00 ET, sell-to-close, single-leg.
fn robinhood_option() -> ProtectionCapability {
    ProtectionCapability {
        native_bracket: NativeBracket::None,
        bracket_depth: None,
        oco: false,
        resting_protective: RestingProtective::Scoped(ProtectiveScope {
            direction: DirectionScope::SellToCloseOnly,
            structure: StructureScope::SingleLegOnly,
            sessions: RO,
            entry_window: Some(EntryWindowEt {
                open_min: 585,
                close_min: 960,
            }),
        }),
        duplicate_protective_ok: Tri::Unverified,
    }
}

fn alpaca_equity() -> ProtectionCapability {
    ProtectionCapability {
        native_bracket: NativeBracket::BracketNative,
        bracket_depth: Some(1),
        oco: true,
        resting_protective: RestingProtective::Scoped(ProtectiveScope {
            direction: DirectionScope::Any,
            structure: StructureScope::Any,
            sessions: RO,
            entry_window: None,
        }),
        duplicate_protective_ok: Tri::No,
    }
}

fn alpaca_option() -> ProtectionCapability {
    ProtectionCapability {
        native_bracket: NativeBracket::None,
        bracket_depth: None,
        oco: false,
        resting_protective: RestingProtective::Scoped(ProtectiveScope {
            direction: DirectionScope::Any,
            structure: StructureScope::SingleLegOnly,
            sessions: RO,
            entry_window: None,
        }),
        duplicate_protective_ok: Tri::Unverified,
    }
}

/// Equity and option alike; the session set is a labeled FLOOR (the vendor text
/// is unqualified but the session dimension is unestablished).
fn tradestation() -> ProtectionCapability {
    ProtectionCapability {
        native_bracket: NativeBracket::BracketNative,
        bracket_depth: Some(1),
        oco: true,
        resting_protective: RestingProtective::Scoped(ProtectiveScope {
            direction: DirectionScope::Any,
            structure: StructureScope::Any,
            sessions: RO,
            entry_window: None,
        }),
        duplicate_protective_ok: Tri::Unverified,
    }
}

/// A `PairOnPosition` declaration: an OCO over a HELD position, and no pair
/// attached to an entry.
fn pair_on_position_equity() -> ProtectionCapability {
    ProtectionCapability {
        native_bracket: NativeBracket::PairOnPosition,
        bracket_depth: Some(1),
        oco: true,
        resting_protective: RestingProtective::Unverified,
        duplicate_protective_ok: Tri::Unverified,
    }
}

// ---- plans and contexts ----------------------------------------------------

fn d(n: i64) -> Decimal {
    Decimal::new(n, 0)
}

fn cents(n: i64) -> Decimal {
    Decimal::new(n, 2)
}

/// A long, 600 shares over three tranches: two targets and the runner, each
/// with its own stop. The outermost (worst-case) stop line is the runner's.
fn long_plan() -> ExitPlan {
    ExitPlan::from_tranches(
        PlanAnchor::Position { qty: d(600) },
        Side::Buy,
        d(1),
        vec![
            Tranche::take("tp1", d(200), cents(21400), cents(20900)),
            Tranche::take("tp2", d(200), cents(21800), cents(21000)),
            Tranche::runner("run", d(200), cents(20800)),
        ],
    )
    .expect("a conserving three-tranche plan")
}

/// A short, 200 shares: targets number DOWNWARD from the anchor.
fn short_plan() -> ExitPlan {
    ExitPlan::from_tranches(
        PlanAnchor::Position { qty: d(200) },
        Side::Sell,
        d(1),
        vec![
            Tranche::take("tp1", d(100), cents(20000), cents(21000)),
            Tranche::runner("run", d(100), cents(21200)),
        ],
    )
    .expect("a conserving short plan")
}

/// Four tranches, three of them live targets -- enough rail for depth 2 and 3.
fn deep_plan() -> ExitPlan {
    ExitPlan::from_tranches(
        PlanAnchor::Position { qty: d(600) },
        Side::Buy,
        d(1),
        vec![
            Tranche::take("tp1", d(150), cents(21400), cents(20900)),
            Tranche::take("tp2", d(150), cents(21800), cents(20900)),
            Tranche::take("tp3", d(150), cents(22200), cents(20900)),
            Tranche::runner("run", d(150), cents(20900)),
        ],
    )
    .expect("a conserving four-tranche plan")
}

fn equity_ctx() -> ResidencyCtx {
    ResidencyCtx {
        class: InstrumentClass::Equity,
        structure: PositionStructure::SingleLeg,
        placement_et_min: Some(600),
    }
}

fn option_ctx(structure: PositionStructure, placement_et_min: Option<u16>) -> ResidencyCtx {
    ResidencyCtx {
        class: InstrumentClass::Option,
        structure,
        placement_et_min,
    }
}

fn causes(split: &ResidencySplit) -> Vec<(&str, Leg, SupervisionCause)> {
    split
        .supervised
        .iter()
        .map(|l| (l.tranche_id.as_str(), l.leg, l.cause))
        .collect()
}

// ===========================================================================
// Goldens, totality, forbidden state
// ===========================================================================

/// Every declaration the four axes can express lands in exactly one tier. The
/// ordered match's unconditional final row makes this true by construction; the
/// sweep is what keeps it true as the axes grow.
#[test]
fn tier_totality_sweep_every_combination_lands_exactly_one_tier() {
    let brackets = [
        NativeBracket::BracketNative,
        NativeBracket::PairOnPosition,
        NativeBracket::None,
        NativeBracket::NotApplicable,
        NativeBracket::Unverified,
    ];
    let depths = [None, Some(0), Some(1), Some(3)];
    let restings = [
        RestingProtective::Yes,
        RestingProtective::No,
        RestingProtective::Unverified,
        RestingProtective::Scoped(ProtectiveScope {
            direction: DirectionScope::Any,
            structure: StructureScope::Any,
            sessions: SessionSet::all(),
            entry_window: None,
        }),
        RestingProtective::Scoped(ProtectiveScope {
            direction: DirectionScope::SellToCloseOnly,
            structure: StructureScope::SingleLegOnly,
            sessions: RO,
            entry_window: Some(EntryWindowEt {
                open_min: 585,
                close_min: 960,
            }),
        }),
    ];

    let mut seen = 0usize;
    for native_bracket in brackets {
        for oco in [false, true] {
            for bracket_depth in depths {
                for resting_protective in restings {
                    let cap = ProtectionCapability {
                        native_bracket,
                        bracket_depth,
                        oco,
                        resting_protective,
                        duplicate_protective_ok: Tri::Unverified,
                    };
                    let t = tier(&cap);
                    // Exactly one tier, and its rendering is total too.
                    let matches = usize::from(t == Tier::NativePair)
                        + usize::from(t == Tier::RestingOnly)
                        + usize::from(matches!(t, Tier::SupervisedOnly { .. }));
                    assert_eq!(matches, 1, "{cap:?} landed in {matches} tiers");
                    let _ = t.rendering();
                    seen += 1;
                }
            }
        }
    }
    assert_eq!(
        seen, 200,
        "the declared axes span 5 x 2 x 4 x 5 combinations"
    );
}

/// A NATIVE-PAIR venue at depth 1: the nearest live target and its stop go to
/// the venue as one construct, over THAT tranche's shares. Everything deeper --
/// including the runner, which has no target to pair with -- supervises.
#[test]
fn golden_alpaca_equity_native_pair_depth_one() {
    let cap = alpaca_equity();
    assert_eq!(tier(&cap), Tier::NativePair);
    let split = compile(&long_plan(), &cap, &equity_ctx());

    assert_eq!(split.native_pairs.len(), 1);
    assert_eq!(split.native_pairs[0].tranche_id, "tp1");
    assert_eq!(split.native_pairs[0].qty, d(200));
    assert_eq!(split.native_pairs[0].sessions, RO);
    assert!(split.resident_stop.is_none());
    assert_eq!(
        causes(&split),
        vec![
            ("tp2", Leg::Take, SupervisionCause::DepthExhausted),
            ("tp2", Leg::Stop, SupervisionCause::DepthExhausted),
            ("run", Leg::Stop, SupervisionCause::DepthExhausted),
        ]
    );

    assert_eq!(split.crash(EquitySession::Regular).live, d(200));
    assert_eq!(split.crash(EquitySession::Regular).at_open, d(0));
    assert_eq!(split.supervised_qty(), d(400));
}

/// A RESTING-ONLY venue holds ONE protective for the position, and it is the
/// stop: the full covered open quantity at the OUTERMOST stop line. Every
/// target and every tighter per-tranche stop is worked locally.
#[test]
fn golden_robinhood_equity_resting_only_outermost_stop_full_covered_qty() {
    let cap = robinhood_equity();
    assert_eq!(tier(&cap), Tier::RestingOnly);
    let split = compile(&long_plan(), &cap, &equity_ctx());

    let stop = split.resident_stop.as_ref().expect("one resident stop");
    assert_eq!(stop.qty, d(600), "every covered open share");
    assert_eq!(
        stop.price,
        cents(20800),
        "the worst-case line, not the tightest"
    );
    assert_eq!(stop.tranches, vec!["tp1", "tp2", "run"]);
    assert_eq!(stop.sessions, RO);
    assert!(split.native_pairs.is_empty());
    assert_eq!(
        causes(&split),
        vec![
            ("tp1", Leg::Take, SupervisionCause::RestingOnlyTarget),
            ("tp1", Leg::Stop, SupervisionCause::StopDifferential),
            ("tp2", Leg::Take, SupervisionCause::RestingOnlyTarget),
            ("tp2", Leg::Stop, SupervisionCause::StopDifferential),
        ],
        "the runner sits AT the resident line, so it has no differential"
    );

    assert_eq!(split.crash(EquitySession::Regular).live, d(600));
    // The differential shares already rest under the resident stop, so they are
    // not double-counted as supervised.
    assert_eq!(split.supervised_qty(), d(0));
}

/// Both option cells are RESTING-ONLY again now that the carrier exists: a
/// conditional `Yes` no longer has to be declared `Unverified`. Each axis
/// refuses on its own, by name.
#[test]
fn golden_option_scoped_cells_rest_when_admitted() {
    let rh = robinhood_option();
    assert_eq!(tier(&rh), Tier::RestingOnly);
    assert_eq!(tier(&alpaca_option()), Tier::RestingOnly);

    // A long, single-leg, inside the 9:45-16:00 entry window: admitted.
    let seated = compile(
        &long_plan(),
        &rh,
        &option_ctx(PositionStructure::SingleLeg, Some(600)),
    );
    assert_eq!(
        seated
            .resident_stop
            .as_ref()
            .expect("an admitted scope rests")
            .qty,
        d(600)
    );

    // A short: its exits are buys to close, which `SellToCloseOnly` refuses.
    let short = compile(
        &short_plan(),
        &rh,
        &option_ctx(PositionStructure::SingleLeg, Some(600)),
    );
    assert!(short.resident_stop.is_none());
    assert!(
        short
            .supervised
            .iter()
            .all(|l| l.cause == SupervisionCause::ScopeDirection),
        "{:?}",
        causes(&short)
    );

    // A multi-leg structure.
    let multi = compile(
        &long_plan(),
        &rh,
        &option_ctx(PositionStructure::MultiLeg, Some(600)),
    );
    assert!(multi.resident_stop.is_none());
    assert!(
        multi
            .supervised
            .iter()
            .all(|l| l.cause == SupervisionCause::ScopeStructure),
        "{:?}",
        causes(&multi)
    );

    // No clock supplied: every entry-window predicate resolves NOT satisfied.
    // The safe direction is to supervise, not to assume the window is open.
    let clockless = compile(
        &long_plan(),
        &rh,
        &option_ctx(PositionStructure::SingleLeg, None),
    );
    assert!(clockless.resident_stop.is_none());
    assert!(
        clockless
            .supervised
            .iter()
            .all(|l| l.cause == SupervisionCause::EntryWindowClosed),
        "{:?}",
        causes(&clockless)
    );

    // ... and a placement after 16:00 ET refuses on the same axis.
    let after_hours = compile(
        &long_plan(),
        &rh,
        &option_ctx(PositionStructure::SingleLeg, Some(961)),
    );
    assert!(after_hours.resident_stop.is_none());

    // Alpaca's option cell has no window at all, so the same clockless context
    // seats: the axes are independent.
    let alpaca = compile(
        &long_plan(),
        &alpaca_option(),
        &option_ctx(PositionStructure::SingleLeg, None),
    );
    assert!(alpaca.resident_stop.is_some());
}

/// A venue that declares nothing reads `Unverified` everywhere, and renders
/// `Unverified` -- never `No`, never `Supervised`.
#[test]
fn golden_undeclared_venue_supervised_rendered_unverified() {
    let cap = ProtectionCapability::default();
    let t = tier(&cap);
    assert_eq!(
        t,
        Tier::SupervisedOnly {
            cause: SupervisedCause::Unverified
        }
    );
    assert_eq!(t.rendering(), TierRendering::Unverified);

    let split = compile(&long_plan(), &cap, &equity_ctx());
    assert!(split.native_pairs.is_empty());
    assert!(split.resident_stop.is_none());
    assert!(
        split
            .supervised
            .iter()
            .all(|l| l.cause == SupervisionCause::Tier(SupervisedCause::Unverified))
    );
    for s in [
        EquitySession::Regular,
        EquitySession::Extended,
        EquitySession::H24,
    ] {
        assert_eq!(split.crash(s).live, d(0), "{s:?}");
        assert_eq!(split.crash(s).at_open, d(0), "{s:?}");
    }
}

/// TradeStation declares the same construct at depth 1; the depth is what the
/// seating walk reads, so a synthetic depth 2 and 3 seat exactly that many.
#[test]
fn depth_n_seats_exactly_n_pairs() {
    let base = tradestation();
    assert_eq!(tier(&base), Tier::NativePair);
    assert_eq!(
        compile(&deep_plan(), &base, &equity_ctx())
            .native_pairs
            .len(),
        1
    );

    for (depth, expected) in [(2u8, vec!["tp1", "tp2"]), (3, vec!["tp1", "tp2", "tp3"])] {
        let cap = ProtectionCapability {
            bracket_depth: Some(depth),
            ..base
        };
        let split = compile(&deep_plan(), &cap, &equity_ctx());
        let seated: Vec<&str> = split
            .native_pairs
            .iter()
            .map(|s| s.tranche_id.as_str())
            .collect();
        assert_eq!(seated, expected, "depth {depth}");
    }

    // A depth deeper than the rail seats what there is, and invents nothing:
    // the three pairs and the runner's lone stop.
    let cap = ProtectionCapability {
        bracket_depth: Some(9),
        ..base
    };
    assert_eq!(
        compile(&deep_plan(), &cap, &equity_ctx())
            .native_pairs
            .len(),
        4
    );
}

/// The 14:00-vs-20:30 answer, as data. A regular-only scope covers every share
/// in the regular session and NONE outside it -- the shares are lodged and will
/// arm at the next open, which is exactly `at_open` and never `live`.
#[test]
fn crash_column_is_session_qualified() {
    let split = compile(&long_plan(), &robinhood_equity(), &equity_ctx());
    let covered = d(600);

    assert_eq!(split.crash(EquitySession::Regular).live, covered);
    assert_eq!(split.crash(EquitySession::Regular).at_open, d(0));

    for s in [EquitySession::Extended, EquitySession::H24] {
        assert_eq!(split.crash(s).live, d(0), "{s:?}");
        assert_eq!(split.crash(s).at_open, covered, "{s:?}");
    }
}

/// The native-pair session floor. This venue makes the WIDEST possible
/// standalone claim -- an unconditional `Yes` -- and its pair seats still take
/// `regular_only`, because a bracket's session rule is a property of the ORDER
/// CLASS and no venue has ever measured one off-hours. Under the borrow this
/// test replaced, the assertion would have been the unsafe answer, `all()`.
#[test]
fn native_pair_seat_sessions_regular_only_floor() {
    let cap = ProtectionCapability {
        native_bracket: NativeBracket::BracketNative,
        bracket_depth: Some(1),
        oco: true,
        resting_protective: RestingProtective::Yes,
        duplicate_protective_ok: Tri::Unverified,
    };
    let split = compile(&long_plan(), &cap, &equity_ctx());

    assert_eq!(split.native_pairs.len(), 1);
    assert!(
        split.native_pairs.iter().all(|s| s.sessions == RO),
        "an unconditional standalone `Yes` may not stamp `all()` on a pair seat"
    );
    assert_eq!(split.crash(EquitySession::Extended).live, d(0));
    assert_eq!(split.crash(EquitySession::Extended).at_open, d(200));
}

/// `PairOnPosition`, the POSITION anchor: the pair over held shares seats
/// against the declared depth exactly as `BracketNative` does.
#[test]
fn a_pair_on_position_venue_seats_a_held_positions_first_tranche() {
    let split = compile(&long_plan(), &pair_on_position_equity(), &equity_ctx());
    assert_eq!(split.tier, Tier::NativePair);
    assert_eq!(seated(&split), vec![("tp1", d(200))]);
    assert_eq!(
        causes(&split),
        vec![
            ("tp2", Leg::Take, SupervisionCause::DepthExhausted),
            ("tp2", Leg::Stop, SupervisionCause::DepthExhausted),
            ("run", Leg::Stop, SupervisionCause::DepthExhausted),
        ],
        "{split:?}"
    );
}

/// The forbidden state, by enumeration rather than by assertion: over 1,024
/// plans reachable from two seeds by three of the six plan operations, a
/// RESTING-ONLY venue never rests a target, and never rests more than one
/// protective.
#[test]
fn forbidden_state_resting_only_never_rests_target_and_stop() {
    type Op = (&'static str, fn(ExitPlan) -> ExitPlan);
    let ops: [Op; 8] = [
        ("spawn_target", |p| p.spawn_target("tpx", cents(22600))),
        ("place_stop", |p| p.place_stop(cents(20700))),
        ("resplit", |p| p.resplit(0, d(250), d(50))),
        ("reprice", |p| p.reprice("tp1", Leg::Stop, cents(20600))),
        ("cancel_target", |p| p.cancel_target("tp2")),
        ("cancel_stop", |p| p.cancel_stop("run")),
        ("absorb", |p| p.absorb(d(-100))),
        ("fire", |p| p.fire(Some(cents(21100)))),
    ];
    let cap = robinhood_equity();
    let ctx = equity_ctx();

    let mut checked = 0usize;
    for seed in [long_plan(), deep_plan()] {
        for (an, a) in ops {
            for (bn, b) in ops {
                for (cn, c) in ops {
                    let mut plan = seed.clone();
                    for (name, op) in [(an, a), (bn, b), (cn, c)] {
                        plan = op(plan);
                        let split = compile(&plan, &cap, &ctx);
                        let trace = format!("{an}/{bn}/{cn} at {name}");

                        assert!(
                            split.native_pairs.is_empty(),
                            "a RESTING-ONLY venue rested a target pair: {trace}"
                        );
                        let residents = usize::from(split.resident_stop.is_some());
                        assert!(residents <= 1, "two resident protectives: {trace}");

                        let inv = plan.invariants();
                        match &split.resident_stop {
                            Some(rs) => assert_eq!(rs.qty, inv.covered_qty, "{trace}"),
                            None => assert_eq!(inv.covered_qty, d(0), "{trace}"),
                        }
                        checked += 1;
                    }
                }
            }
        }
    }
    assert_eq!(checked, 2 * 8 * 8 * 8 * 3);
}

// ---- the five residency probes ----------------------------------------------

/// Probe 1, in the form step 2 can hold it: a tranche is seated or
/// supervised, never split between the two.
#[test]
fn probe_a_tranche_is_seated_or_supervised_never_both() {
    for cap in [alpaca_equity(), robinhood_equity()] {
        let split = compile(&long_plan(), &cap, &equity_ctx());
        for seat in &split.native_pairs {
            assert!(
                !split
                    .supervised
                    .iter()
                    .any(|l| l.tranche_id == seat.tranche_id),
                "{} is both seated and supervised",
                seat.tranche_id
            );
        }
    }
}

/// Probe 2: the nearest live target holds the native pair.
#[test]
fn probe_nearest_live_target_holds_the_native_pair() {
    let split = compile(&long_plan(), &alpaca_equity(), &equity_ctx());
    let rail_first_target = long_plan()
        .rail()
        .into_iter()
        .find(|t| t.take.is_some())
        .expect("the rail's nearest target")
        .id
        .clone();
    assert_eq!(split.native_pairs[0].tranche_id, rail_first_target);
    assert_eq!(rail_first_target, "tp1");
}

/// Probe 3: no live target means no pair to compile, so at a NATIVE-PAIR
/// venue that rests no standalone stop the shares are supervised.
#[test]
fn probe_no_live_target_compiles_no_pair_so_shares_are_supervised() {
    let bare = ExitPlan::from_tranches(
        PlanAnchor::Position { qty: d(200) },
        Side::Buy,
        d(1),
        vec![Tranche::runner("run", d(200), cents(20800))],
    )
    .expect("a bare position is one runner");

    let split = compile(&bare, &pair_on_position_equity(), &equity_ctx());
    assert!(split.native_pairs.is_empty());
    assert!(split.resident_stop.is_none());
    assert_eq!(
        causes(&split),
        vec![("run", Leg::Stop, SupervisionCause::DepthExhausted)]
    );
    assert_eq!(split.supervised_qty(), d(200));
    assert_eq!(split.crash(EquitySession::Regular).live, d(0));
}

/// Probe 4: the compiled partition IS the book's -- venue-recorded plus
/// supervised accounts for every covered share, with none in both and none
/// lost.
#[test]
fn probe_the_compiled_partition_accounts_for_every_covered_share() {
    let plan = long_plan();
    let covered = plan.invariants().covered_qty;
    for cap in [
        alpaca_equity(),
        robinhood_equity(),
        ProtectionCapability::default(),
    ] {
        let split = compile(&plan, &cap, &equity_ctx());
        let crash = split.crash(EquitySession::Regular);
        assert_eq!(
            crash.live + crash.at_open + split.supervised_qty(),
            covered,
            "{cap:?}"
        );
    }
}

/// Probe 5: cancelling the tranche holding the pair moves the pair to the
/// next live target, and seats no shares the plan no longer holds there.
#[test]
fn probe_cancelling_the_paired_target_moves_the_pair_to_the_next_one() {
    let cap = alpaca_equity();
    let before = compile(&long_plan(), &cap, &equity_ctx());
    assert_eq!(before.native_pairs[0].tranche_id, "tp1");

    let cancelled = long_plan().cancel_target("tp1");
    let after = compile(&cancelled, &cap, &equity_ctx());
    assert_eq!(after.native_pairs.len(), 1);
    assert_eq!(after.native_pairs[0].tranche_id, "tp2");
    assert_eq!(after.native_pairs[0].qty, d(200));
    // tp1's shares went to the runner, which never takes a pair; tp2 keeps its
    // own 200, so the pair MOVED and the venue-resident share count did not.
    assert_eq!(
        after.crash(EquitySession::Regular).live,
        before.crash(EquitySession::Regular).live
    );
}

// ===========================================================================
// The honesty row
// ===========================================================================

/// Supervised shares are in NEITHER crash number, in any session, at any tier.
#[test]
fn supervised_shares_never_count_in_crash_column() {
    for cap in [
        alpaca_equity(),
        robinhood_equity(),
        ProtectionCapability::default(),
    ] {
        let split = compile(&long_plan(), &cap, &equity_ctx());
        let supervised = split.supervised_qty();
        for s in [
            EquitySession::Regular,
            EquitySession::Extended,
            EquitySession::H24,
        ] {
            let crash = split.crash(s);
            assert_eq!(
                crash.live + crash.at_open,
                d(600) - supervised,
                "{cap:?} {s:?}"
            );
        }
    }
}

/// `Supervised` and `Unverified` are different words on the surface because
/// they are different facts: a measured refusal is not an unasked question.
#[test]
fn unverified_cause_renders_unverified_not_supervised() {
    let unverified = Tier::SupervisedOnly {
        cause: SupervisedCause::Unverified,
    };
    let malformed = Tier::SupervisedOnly {
        cause: SupervisedCause::MalformedDeclaration,
    };
    let refused = Tier::SupervisedOnly {
        cause: SupervisedCause::VerifiedNo,
    };
    assert_eq!(unverified.rendering(), TierRendering::Unverified);
    assert_eq!(malformed.rendering(), TierRendering::Unverified);
    assert_eq!(refused.rendering(), TierRendering::Supervised);
    assert_ne!(unverified.rendering(), refused.rendering());

    // A malformed declaration -- `BracketNative` with no usable depth -- is
    // representable and reads `Unverified`, never `No`.
    let cap = ProtectionCapability {
        native_bracket: NativeBracket::BracketNative,
        bracket_depth: Some(0),
        oco: true,
        resting_protective: RestingProtective::No,
        duplicate_protective_ok: Tri::Unverified,
    };
    assert_eq!(tier(&cap), malformed);

    // A venue that answered `No` to both facts is a REFUSAL, and says so.
    let no = ProtectionCapability {
        native_bracket: NativeBracket::None,
        bracket_depth: None,
        oco: false,
        resting_protective: RestingProtective::No,
        duplicate_protective_ok: Tri::No,
    };
    assert_eq!(tier(&no), refused);
}

/// An unworkable supervisor renders `Unworked`, ALWAYS. There is no tier, no
/// cause and no share count that makes an unworked leg armed.
#[test]
fn unworkable_supervision_renders_unworked_never_armed() {
    let split = compile(&long_plan(), &alpaca_equity(), &equity_ctx());
    for cause in [
        UnworkableCause::DataStaleBeyondBound,
        UnworkableCause::VenueDisconnected,
    ] {
        let row = AccountResidencyRow::from_split(
            "acct-1",
            "venue-b",
            &split,
            Workability::Unworkable(cause),
        );
        assert_eq!(
            row.supervised_render(),
            SupervisedRender::Unworked,
            "{cause:?}"
        );
    }
    let workable =
        AccountResidencyRow::from_split("acct-1", "venue-b", &split, Workability::Workable);
    assert_eq!(workable.supervised_render(), SupervisedRender::Armed);
}

/// The crash column is COMPUTED, never typed: the row's fields are private and
/// `from_split` is its only constructor, so a row can only ever report what a
/// fresh compile of the same plan reports.
#[test]
fn crash_column_recompute_parity() {
    for cap in [alpaca_equity(), robinhood_equity(), alpaca_option()] {
        let split = compile(&long_plan(), &cap, &equity_ctx());
        let row =
            AccountResidencyRow::from_split("acct-1", "venue-b", &split, Workability::Workable);
        let fresh = compile(&long_plan(), &cap, &equity_ctx());

        for s in [
            EquitySession::Regular,
            EquitySession::Extended,
            EquitySession::H24,
        ] {
            assert_eq!(row.crash(s), fresh.crash(s), "{cap:?} {s:?}");
        }
        assert_eq!(row.resident_stop_qty(), fresh.resident_stop_qty());
        assert_eq!(row.supervised_qty(), fresh.supervised_qty());
        assert_eq!(row.tier_rendering(), tier(&cap).rendering());
        assert_eq!(
            row.native_pair_tranches(),
            fresh
                .native_pairs
                .iter()
                .map(|s| s.tranche_id.clone())
                .collect::<Vec<_>>()
        );
        assert_eq!(row.account(), "acct-1");
        assert_eq!(row.broker_id(), "venue-b");
    }
}

/// The split is data, and it travels: serde round-trips it byte-for-byte.
#[test]
fn residency_split_round_trips_through_json() {
    let split = compile(&long_plan(), &alpaca_equity(), &equity_ctx());
    let value = serde_json::to_value(&split).expect("serializable");
    let back: ResidencySplit = serde_json::from_value(value.clone()).expect("deserializable");
    assert_eq!(back, split);
    assert_eq!(serde_json::to_value(&back).expect("serializable"), value);
    assert_eq!(value["supervised"][0]["leg"], "Take");
}

// ===========================================================================
// SPLIT ENTRY -- the anchor decides the seating walk, and the entry side
// ===========================================================================
//
// Load-bearing here: that two brackets on one symbol fill and
// reserve shares INDEPENDENTLY is an ASSUMPTION, with a
// falsifier built beside it. Nothing below measures a venue; what it
// pins is that the compile and the entry side agree with each other.

/// The same three-tranche rail, drawn over an ORDER rather than a position.
fn order_plan() -> ExitPlan {
    ExitPlan::from_tranches(
        PlanAnchor::Order { qty: d(600) },
        Side::Buy,
        d(1),
        vec![
            Tranche::take("tp1", d(200), cents(21400), cents(20900)),
            Tranche::take("tp2", d(200), cents(21800), cents(21000)),
            Tranche::runner("run", d(200), cents(20800)),
        ],
    )
    .expect("a conserving three-tranche order-anchored plan")
}

fn seated(split: &ResidencySplit) -> Vec<(&str, Decimal)> {
    split
        .native_pairs
        .iter()
        .map(|s| (s.tranche_id.as_str(), s.qty))
        .collect()
}

/// (a) Alpaca equity declares depth 1. An ORDER-anchored plan ignores it: each
/// target tranche is placed as its OWN bracket and the runner as its own OTO,
/// each group holding one tranche's stop, so every stopped tranche seats.
#[test]
fn an_order_anchored_plan_seats_every_stopped_tranche_at_depth_one() {
    let split = compile(&order_plan(), &alpaca_equity(), &equity_ctx());
    assert_eq!(split.tier, Tier::NativePair);
    assert_eq!(
        seated(&split),
        vec![("tp1", d(200)), ("tp2", d(200)), ("run", d(200))]
    );
    assert_eq!(causes(&split), vec![], "nothing supervises: {split:?}");
    assert_eq!(
        split.crash(EquitySession::Regular),
        taji_brokerage::CrashShares {
            live: d(600),
            at_open: Decimal::ZERO,
        },
        "three seats, 200 shares each, the runner's among them"
    );
    assert_eq!(split.supervised_qty(), Decimal::ZERO);
}

/// `PairOnPosition`, the ORDER anchor: the venue attaches no pair to an entry,
/// so nothing seats and the entry is one plain limit over the whole anchor.
/// What the venue seats once the entry is done (its depth, nearest-first) waits
/// for the fill; the rest is held as over the position.
#[test]
fn a_pair_on_position_venue_seats_nothing_on_an_order_anchored_plan() {
    let plan = order_plan();
    let split = compile(&plan, &pair_on_position_equity(), &equity_ctx());
    assert_eq!(split.tier, Tier::NativePair);
    assert_eq!(seated(&split), vec![], "no entry carries a pair here");
    assert_eq!(
        causes(&split),
        vec![
            ("tp1", Leg::Take, SupervisionCause::SeatOnFill),
            ("tp1", Leg::Stop, SupervisionCause::SeatOnFill),
            ("tp2", Leg::Take, SupervisionCause::DepthExhausted),
            ("tp2", Leg::Stop, SupervisionCause::DepthExhausted),
            ("run", Leg::Stop, SupervisionCause::DepthExhausted),
        ]
    );
    assert_eq!(split.supervised_qty(), d(600));

    let order = equity_order(&plan, &split, Some(EquitySession::Regular));
    assert_eq!(order.kind.word(), OrderWord::Limit, "{order:?}");
    assert_eq!(order.kind.qty(), plan.anchor.qty());
    assert_eq!(
        order.tranches,
        plan.rail().iter().map(|t| t.id.clone()).collect::<Vec<_>>(),
        "the one entry buys every tranche"
    );
}

/// A venue whose pair rides the entry seats it there: nothing waits for a fill.
#[test]
fn a_bracket_native_venue_seats_on_the_entry_not_on_its_fill() {
    let split = compile(&order_plan(), &alpaca_equity(), &equity_ctx());
    assert_eq!(seated(&split).len(), 3, "{split:?}");
    assert!(
        !split
            .supervised
            .iter()
            .any(|l| l.cause == SupervisionCause::SeatOnFill),
        "{split:?}"
    );
}

/// A lone stop seats on the fill where the row rests one, and stays held where
/// it rests none.
#[test]
fn an_order_anchored_lone_stop_seats_on_fill_only_where_a_stop_rests() {
    let plan = ExitPlan::from_tranches(
        PlanAnchor::Order { qty: d(200) },
        Side::Buy,
        d(1),
        vec![Tranche::runner("run", d(200), cents(20800))],
    )
    .expect("a stop-only order-anchored plan");
    for (cap, cause) in [
        (pair_on_position_equity(), SupervisionCause::DepthExhausted),
        (
            pair_on_position_resting(RestingProtective::Yes),
            SupervisionCause::SeatOnFill,
        ),
    ] {
        let split = compile(&plan, &cap, &equity_ctx());
        assert_eq!(seated(&split), vec![]);
        assert_eq!(causes(&split), vec![("run", Leg::Stop, cause)], "{cap:?}");
    }
}

/// A runner with no stop drawn has nothing to rest, and its shares cannot ride
/// a composite with no exit: the entry refuses rather than split.
#[test]
fn an_order_anchored_runner_without_a_stop_refuses_the_composite() {
    let mut runner = Tranche::runner("run", d(200), cents(20800));
    runner.stop_off = true;
    let plan = ExitPlan::from_tranches(
        PlanAnchor::Order { qty: d(400) },
        Side::Buy,
        d(1),
        vec![
            Tranche::take("tp1", d(200), cents(21400), cents(20900)),
            runner,
        ],
    )
    .expect("a conserving order-anchored plan");
    let split = compile(&plan, &alpaca_equity(), &equity_ctx());
    assert_eq!(seated(&split), vec![("tp1", d(200))]);
    assert_eq!(causes(&split), vec![]);
    assert_eq!(
        split.crash(EquitySession::Regular),
        taji_brokerage::CrashShares {
            live: d(200),
            at_open: Decimal::ZERO,
        }
    );
    assert_eq!(split.supervised_qty(), Decimal::ZERO);

    let refused = entry_order(
        &plan,
        &split,
        "RKLB",
        Exec::Limit(cents(21000)),
        Tif::Day,
        Some(EquitySession::Regular),
    )
    .expect_err("a stopless runner rides no composite");
    assert_eq!(
        refused.to_string(),
        "a tranche with its stop off rides no composite"
    );
}

/// (b) The SAME rail over a position is unchanged: depth 1 is a per-position
/// ceiling and one pair is all it admits.
#[test]
fn the_same_rail_position_anchored_still_seats_exactly_one_pair() {
    let split = compile(&long_plan(), &alpaca_equity(), &equity_ctx());
    assert_eq!(seated(&split), vec![("tp1", d(200))]);
    assert_eq!(
        causes(&split),
        vec![
            ("tp2", Leg::Take, SupervisionCause::DepthExhausted),
            ("tp2", Leg::Stop, SupervisionCause::DepthExhausted),
            ("run", Leg::Stop, SupervisionCause::DepthExhausted),
        ]
    );
}

/// (c) The entry side: ONE order over the anchor, its exits nearest-first with
/// the runner last, each seated tranche's OWN take and stop, the runner's
/// stop-only.
#[test]
fn the_entry_order_conserves_and_mirrors_each_seats_pair() {
    let plan = order_plan();
    let split = compile(&plan, &alpaca_equity(), &equity_ctx());
    let limit = cents(21000);
    let order = equity_order(&plan, &split, Some(EquitySession::Regular));

    assert_eq!(
        order.tranches,
        vec!["tp1", "tp2", "run"],
        "nearest-first, the runner last -- the rail's own order"
    );
    let OrderKind::Order {
        instrument,
        side,
        qty,
        entry,
        exits,
        tif,
        session,
        ..
    } = &order.kind
    else {
        panic!("the entry is an order, not {order:?}");
    };
    assert_eq!(instrument.id(), "RKLB");
    assert_eq!(*side, Side::Buy);
    assert_eq!(*qty, plan.anchor.qty(), "the exits ARE the partition");
    assert_eq!(*entry, Some(Exec::Limit(limit)));
    assert_eq!(*tif, Tif::Day);
    assert!(session.is_regular());
    for (seat, exit) in split.native_pairs.iter().zip(exits) {
        let tranche = plan
            .tranches
            .iter()
            .find(|t| t.id == seat.tranche_id)
            .expect("the seat names a tranche");
        assert_eq!(exit.qty, seat.qty);
        assert_eq!(exit.take, tranche.take, "a take, or the runner's none");
        assert_eq!(exit.stop.price, tranche.stop);
        assert_eq!(exit.stop.limit, None);
    }
    assert_eq!(exits.len(), split.native_pairs.len());
    assert_eq!(order.kind.word(), OrderWord::MultiBracket);
    order.kind.validate().expect("a valid composite");
}

/// The session the entry was asked for is the composite's: one order cannot
/// send half the trade into a session the human did not choose.
#[test]
fn the_entry_order_carries_the_session() {
    let plan = order_plan();
    let split = compile(&plan, &alpaca_equity(), &equity_ctx());
    let order = equity_order(&plan, &split, Some(EquitySession::Extended));
    assert_eq!(order.kind.session(), EquitySession::Extended, "{order:?}");
}

/// A tranche the clamp emptied takes no exit and no seat, and conservation
/// still holds because it contributes nothing to either side.
#[test]
fn a_zero_qty_tranche_takes_no_exit() {
    let plan = ExitPlan::from_tranches(
        PlanAnchor::Order { qty: d(400) },
        Side::Buy,
        d(1),
        vec![
            Tranche::take("tp0", Decimal::ZERO, cents(21300), cents(20900)),
            Tranche::take("tp1", d(200), cents(21400), cents(20900)),
            Tranche::runner("run", d(200), cents(20800)),
        ],
    )
    .expect("a zero-qty tranche is a supported state");
    let split = compile(&plan, &alpaca_equity(), &equity_ctx());
    let order = equity_order(&plan, &split, Some(EquitySession::Regular));

    assert_eq!(seated(&split), vec![("tp1", d(200)), ("run", d(200))]);
    assert_eq!(order.tranches, vec!["tp1", "run"]);
    assert_eq!(order.kind.qty(), plan.anchor.qty());
    order
        .kind
        .validate()
        .expect("the exits partition the anchor");
}

/// A POSITION-anchored plan has no entry.
#[test]
fn a_position_anchored_plan_yields_no_entry() {
    let plan = long_plan();
    let split = compile(&plan, &alpaca_equity(), &equity_ctx());
    assert_eq!(
        entry_order(
            &plan,
            &split,
            "RKLB",
            Exec::Limit(cents(21000)),
            Tif::Day,
            Some(EquitySession::Regular),
        )
        .expect("an equity plan spells"),
        None
    );
}

/// The futures mirror: the same rail on a dated contract is one future
/// `Order` with each tranche's prices, the entry the plan's limit.
#[test]
fn a_futures_order_plan_is_one_future_composite() {
    let plan = order_plan();
    let split = compile(&plan, &alpaca_equity(), &equity_ctx());
    let limit = cents(21000);
    let order = entry_order(&plan, &split, "MNQZ26", Exec::Limit(limit), Tif::Day, None)
        .expect("a future plan spells")
        .expect("an order-anchored plan enters");
    assert_eq!(order.kind.word(), OrderWord::MultiBracket, "{order:?}");
    assert_eq!(
        order.kind.instrument(),
        &Instrument::Future {
            root: "MNQ".into(),
            year: 2026,
            month: 12
        }
    );
    assert_eq!(order.kind.entry(), Some(&Exec::Limit(limit)));
    assert_eq!(order.kind.qty(), d(600));
    let shape: Vec<_> = order
        .kind
        .tranches()
        .iter()
        .map(|t| (t.qty, t.take, t.stop.price))
        .collect();
    assert_eq!(
        shape,
        [
            (d(200), Some(cents(21400)), cents(20900)),
            (d(200), Some(cents(21800)), cents(21000)),
            (d(200), None, cents(20800)),
        ]
    );
}

/// Crypto has no protective kind: a seated tranche on a pair refuses in words
/// naming the class.
#[test]
fn a_crypto_order_plan_refuses_its_seats() {
    let plan = order_plan();
    let split = compile(&plan, &alpaca_equity(), &equity_ctx());
    let refused = entry_order(&plan, &split, "BTC/USD", Exec::Market, Tif::Gtc, None)
        .expect_err("crypto has no bracket");
    assert_eq!(refused.to_string(), "no protective kinds for crypto");
}

fn equity_order(
    plan: &ExitPlan,
    split: &ResidencySplit,
    session: Option<EquitySession>,
) -> EntryOrder {
    entry_order(
        plan,
        split,
        "RKLB",
        Exec::Limit(cents(21000)),
        Tif::Day,
        session,
    )
    .expect("an equity plan spells")
    .expect("an order-anchored plan enters")
}

/// Two target tranches and an empty runner: every open tranche has a target.
fn targets_only_plan() -> ExitPlan {
    ExitPlan::from_tranches(
        PlanAnchor::Order { qty: d(2) },
        Side::Buy,
        d(1),
        vec![
            Tranche::take("tp1", d(1), cents(21400), cents(20900)),
            Tranche::take("tp2", d(1), cents(21800), cents(21000)),
            Tranche::runner("run", d(0), cents(20800)),
        ],
    )
    .expect("a conserving targets-only order-anchored plan")
}

/// A plan whose every open tranche holds a target is ONE `Order` carrying each
/// tranche's absolute prices and qty, on any entry and any class: whether the
/// venue holds it is the adapter's.
#[test]
fn a_targets_only_plan_is_one_multibracket() {
    let plan = targets_only_plan();
    let split = compile(&plan, &alpaca_equity(), &equity_ctx());
    for (symbol, entry) in [
        ("MNQZ26", Exec::Limit(cents(21000))),
        ("MNQZ26", Exec::Market),
        ("RKLB", Exec::Limit(cents(21000))),
    ] {
        let order = entry_order(&plan, &split, symbol, entry.clone(), Tif::Day, None)
            .expect("a plan spells")
            .expect("an order-anchored plan enters");
        assert_eq!(order.kind.word(), OrderWord::MultiBracket, "{order:?}");
        assert_eq!(
            (
                order.kind.instrument().id(),
                order.kind.qty(),
                order.kind.entry()
            ),
            (symbol.to_string(), d(2), Some(&entry))
        );
        let shape: Vec<_> = order
            .kind
            .tranches()
            .iter()
            .map(|t| (t.qty, t.take, t.stop.price))
            .collect();
        assert_eq!(
            shape,
            vec![
                (d(1), Some(cents(21400)), cents(20900)),
                (d(1), Some(cents(21800)), cents(21000)),
            ]
        );
        assert_eq!(order.tranches, vec!["tp1", "tp2"]);
        order.kind.validate().expect("a valid multibracket");
    }
}

// ---- lone legs over a held position ---------------------------------------

fn seat_legs(split: &ResidencySplit) -> Vec<(&str, Decimal, SeatLegs)> {
    split
        .native_pairs
        .iter()
        .map(|s| (s.tranche_id.as_str(), s.qty, s.legs))
        .collect()
}

/// A pair-on-position row that also rests a standalone stop.
fn pair_on_position_resting(resting: RestingProtective) -> ProtectionCapability {
    ProtectionCapability {
        resting_protective: resting,
        ..pair_on_position_equity()
    }
}

/// A take with no stop under it seats alone, takes the one seat depth 1 has,
/// and keeps no share in the crash column: a limit is no stop.
#[test]
fn lone_take_seats_take_only_and_counts_no_crash() {
    let plan = ExitPlan::from_tranches(
        PlanAnchor::Position { qty: d(200) },
        Side::Buy,
        d(1),
        vec![
            Tranche::take("tp1", d(100), cents(21400), cents(20900)),
            Tranche::runner("run", d(100), cents(20800)),
        ],
    )
    .expect("a conserving plan")
    .cancel_stop("tp1");
    let split = compile(
        &plan,
        &pair_on_position_resting(RestingProtective::Yes),
        &equity_ctx(),
    );
    assert_eq!(seat_legs(&split), vec![("tp1", d(100), SeatLegs::Take)]);
    assert_eq!(
        causes(&split),
        vec![("run", Leg::Stop, SupervisionCause::DepthExhausted)],
        "the take spent the depth: {split:?}"
    );
    assert_eq!(
        split.crash(EquitySession::Regular),
        taji_brokerage::CrashShares {
            live: Decimal::ZERO,
            at_open: Decimal::ZERO,
        }
    );
}

/// A stop with no take seats alone only where the row rests a standalone stop
/// for this plan; elsewhere it is Taji's to hold.
#[test]
fn lone_stop_seats_where_resting_admits_else_supervised() {
    let stop_only = |side: Side, stop: i64| {
        ExitPlan::from_tranches(
            PlanAnchor::Position { qty: d(200) },
            side,
            d(1),
            vec![Tranche::runner("run", d(200), cents(stop))],
        )
        .expect("a one-tranche plan")
    };
    let scoped = |direction| {
        RestingProtective::Scoped(ProtectiveScope {
            direction,
            structure: StructureScope::Any,
            sessions: RO,
            entry_window: None,
        })
    };

    let rests = compile(
        &stop_only(Side::Buy, 20800),
        &pair_on_position_resting(scoped(DirectionScope::Any)),
        &equity_ctx(),
    );
    assert_eq!(seat_legs(&rests), vec![("run", d(200), SeatLegs::Stop)]);
    assert_eq!(causes(&rests), vec![]);
    assert_eq!(rests.crash(EquitySession::Regular).live, d(200));

    for (plan, cap) in [
        (stop_only(Side::Buy, 20800), pair_on_position_equity()),
        (
            stop_only(Side::Sell, 21200),
            pair_on_position_resting(scoped(DirectionScope::SellToCloseOnly)),
        ),
    ] {
        let split = compile(&plan, &cap, &equity_ctx());
        assert_eq!(seat_legs(&split), vec![], "{cap:?}");
        assert_eq!(
            causes(&split),
            vec![("run", Leg::Stop, SupervisionCause::DepthExhausted)]
        );
        assert_eq!(split.crash(EquitySession::Regular).live, Decimal::ZERO);
    }
}

#[test]
fn pair_seat_reads_pair() {
    let split = compile(&long_plan(), &alpaca_equity(), &equity_ctx());
    assert_eq!(seat_legs(&split), vec![("tp1", d(200), SeatLegs::Pair)]);
}
