//! The reconciler pure function, exercised black-box
//! through `stadium::reconcile::run`.
//!
//! Two divergence notes:
//!   1. `stadium::sim::tests_support::condor_intent` is `#[cfg(test)]`-gated
//!      inside `sim.rs`, so it is compiled out of the normal (non-test) rlib
//!      this external integration-test crate links against. `condor_intent`
//!      below is a same-shape local replica (parameterized on `qty` — the
//!      redelivered-execution goldens need qty=2 vs qty=1).
//!   2. Imports are explicit: `stadium`'s `[lints.clippy] wildcard_imports =
//!      "warn"` applies to every target in the package (including `tests/`),
//!      and `cargo clippy --all-targets -- -D warnings` promotes that warning
//!      to a hard error.

use proptest::prelude::*;
use rust_decimal::Decimal;
use stadium::clock::Clock;
use stadium::discrepancy::{
    Action, AdoptLedger, Discrepancy, DiscrepancyKind, DiscrepancyPolicy, PageSeverity, Resolution,
    Rule, Transition, apply, declared_policies, error_book, open_breaks, operator_resolution,
    to_events, transitions,
};
use stadium::event::{Event, EventId, EventKind, NewEvent, TerminalSource, TerminalState};
use stadium::halt::{HaltController, HaltScope, HaltTaxonomy};
use stadium::journal::Journal;
use stadium::journal::mem::MemJournal;
use stadium::lifecycle::{OrderLifecycle, OrderState};
use stadium::projection::Projections;
use stadium::reconcile::{
    OutOfScopePosition, PassFindings, ReconcileResult, adoptable_keys, listed_pass, reconcile_pass,
    run, unplaced,
};
use stadium::reconcile_ops::{ReconcileOps, ReconcileView};
use stadium::sim::SimBroker;
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use taji_brokerage::EquitySession;
use taji_brokerage::FillSource;
use taji_brokerage::error::BrokerageError;
use taji_brokerage::execution::{Execution, InstrumentPosition, LegState, OrderSnapshot};
use taji_brokerage::intent::{
    Exec, Instrument, NetPrice, OptionRight, OrderIntent, OrderKind, OrderSource,
    PositionIntentEffect, Side, Tif,
};

/// Every sighting by instrument: `(kind, expected, actual)`. Panics on `Reserved`.
fn sighted(f: &PassFindings) -> BTreeMap<String, (DiscrepancyKind, Decimal, Decimal)> {
    match f {
        PassFindings::Compared { sightings, .. } => sightings
            .iter()
            .map(|(d, _)| (d.instrument.clone(), (d.kind, d.expected, d.actual)))
            .collect(),
        PassFindings::Reserved { reason, .. } => {
            panic!("expected Compared, got Reserved: {reason}")
        }
    }
}

/// Compared, and nothing disagreed.
fn clean(f: &PassFindings) -> bool {
    matches!(f, PassFindings::Compared { sightings, .. } if sightings.is_empty())
}

fn reserved_reason(f: &PassFindings) -> &str {
    match f {
        PassFindings::Reserved { reason, .. } => reason,
        other => panic!("expected Reserved, got {other:?}"),
    }
}

/// A table like decision 9's: `quantity` on the three quantity kinds, halt on sign-flip and
/// unconfirmed, and `order_missing` as given.
fn policy(quantity: Rule, order_missing: Action) -> DiscrepancyPolicy {
    let halt = Rule {
        action: Action::Halt,
        page: PageSeverity::Critical,
    };
    DiscrepancyPolicy {
        sign_flipped: halt,
        position_missing: quantity,
        quantity_short: quantity,
        quantity_excess: quantity,
        order_missing: Rule {
            action: order_missing,
            page: PageSeverity::None,
        },
        unconfirmed_quantity: halt,
    }
}

/// Adopt every quantity kind, page Info; adopt a lost intent.
fn adopt_table() -> DiscrepancyPolicy {
    policy(
        Rule {
            action: Action::Adopt,
            page: PageSeverity::Info,
        },
        Action::Adopt,
    )
}

/// Halt every quantity kind; adopt a lost intent.
fn demo_table() -> DiscrepancyPolicy {
    policy(
        Rule {
            action: Action::Halt,
            page: PageSeverity::Critical,
        },
        Action::Adopt,
    )
}

fn declared(source: &str, policy: DiscrepancyPolicy) -> EventKind {
    EventKind::PolicyDeclared {
        source: source.into(),
        policy,
    }
}

/// One pass as `reconcile_pass` journals it, over a plain event vec: `run()`'s synthetic rows,
/// then the lifecycle rows its sightings imply under the declared policies, appended to `evs`,
/// at a venue listing every placed ref.
#[allow(clippy::too_many_arguments)]
fn journaled_pass(
    evs: &mut Vec<Event>,
    broker: &[OrderSnapshot],
    positions: &[InstrumentPosition],
    refs: &BTreeMap<uuid::Uuid, Option<String>>,
    venue_broker: &str,
    windows: &BTreeMap<jiff::civil::Date, stadium::settlement::SettlementWindow>,
    resolution: &BTreeMap<uuid::Uuid, BTreeMap<String, stadium::reconcile::LegRef>>,
    now: jiff::Timestamp,
) -> ReconcileResult {
    let res = run(
        "5RH00000",
        evs,
        broker,
        positions,
        refs,
        venue_broker,
        windows,
        resolution,
        now,
    );
    let mut rows = res.synthetic_events.clone();
    if let PassFindings::Compared { sightings, .. } = &res.findings {
        let t = transitions(
            "5RH00000",
            &open_breaks(evs).unwrap(),
            sightings,
            now,
            &declared_policies(evs),
            &BTreeMap::new(),
            positions,
            &BTreeMap::new(),
        );
        rows.extend(to_events(
            "5RH00000",
            now,
            &t,
            venue_broker,
            &unplaced(evs, refs, true),
        ));
    }
    for ne in rows {
        evs.push(Event {
            id: EventId(evs.len() as i64 + 1),
            stream_id: ne.stream_id,
            ts: ne.ts,
            committed_at: ne.ts,
            kind: ne.kind,
        });
    }
    res
}

/// Every `ReconcilerLostIntent` terminal on file: `(intent_id, order_id, broker)`.
fn lost_terminals(evs: &[Event]) -> Vec<(uuid::Uuid, String, String)> {
    evs.iter()
        .filter_map(|e| match &e.kind {
            EventKind::OrderTerminated {
                intent_id,
                order_id,
                terminal_source: TerminalSource::ReconcilerLostIntent,
                broker,
                ..
            } => Some((*intent_id, order_id.clone(), broker.clone())),
            _ => None,
        })
        .collect()
}

/// `iid`'s terminal on file: its state and words.
fn ended(evs: &[Event], iid: uuid::Uuid) -> Option<(TerminalState, Option<String>)> {
    evs.iter().find_map(|e| match &e.kind {
        EventKind::OrderTerminated {
            intent_id,
            state,
            why,
            ..
        } if *intent_id == iid => Some((*state, why.clone())),
        _ => None,
    })
}

/// The pass's `OrderMissing` sightings: `(instrument, structure)`.
fn order_missing(f: &PassFindings) -> Vec<(String, Vec<uuid::Uuid>)> {
    match f {
        PassFindings::Compared { sightings, .. } => sightings
            .iter()
            .filter(|(d, _)| d.kind == DiscrepancyKind::OrderMissing)
            .map(|(d, _)| (d.instrument.clone(), d.structure.clone()))
            .collect(),
        PassFindings::Reserved { reason, .. } => {
            panic!("expected Compared, got Reserved: {reason}")
        }
    }
}

fn ev(id: i64, kind: EventKind) -> Event {
    Event {
        id: EventId(id),
        stream_id: "5RH00000".into(),
        ts: "2026-07-06T14:30:00Z".parse().unwrap(),
        committed_at: "2026-07-06T14:30:00Z".parse().unwrap(),
        kind,
    }
}

/// Build the `expected_refs` map the way `reconcile_pass` does, but for
/// these black-box `run()` tests: every `IntentReceived` intent stakes the
/// default Sim convention (`intent_id.to_string()`). The guard-side ref here
/// IS the intent_id string because these goldens MODEL that convention; the
/// coid-divergent anti-self-round-trip proof lives in the coid-divergent tests
/// (string-literal refs never derived from intent_id).
fn expected_refs_from(events: &[Event]) -> BTreeMap<uuid::Uuid, Option<String>> {
    events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::IntentReceived { intent } => {
                Some((intent.intent_id, Some(intent.intent_id.to_string())))
            }
            _ => None,
        })
        .collect()
}

fn leg_pos(instrument_id: &str, qty: i64) -> InstrumentPosition {
    InstrumentPosition {
        instrument_id: instrument_id.into(),
        side_quantity: Decimal::new(qty, 0),
        avg_entry_price: None,
        current_price: None,
    }
}

/// One leg of a venue OrderSnapshot carrying NO execution -- the shape a futures
/// adapter reports for a terminal order that is not terminal-FILLED:
/// `snapshot_from_wormhole` derives `filled` from `validate_wormhole_fill_shape`,
/// which is `Some` only on a terminal FILLED, so a `cancelled` frame whose
/// `filledQuantity` is nonzero still comes back with an empty `executions` vec
/// (a futures adapter's `build_legs`). The venue holds the
/// contracts; the snapshot cannot name them.
fn leg_state_no_execs(instrument_id: &str, side: Side) -> LegState {
    LegState {
        instrument_id: instrument_id.into(),
        side,
        executions: vec![],
        role: None,
        order_id: None,
        state: None,
        tranche: None,
        price: None,
        filled: None,
        limit: None,
    }
}

/// One executed leg for a venue OrderSnapshot (race/fill-patch tests).
fn leg_state(instrument_id: &str, side: Side, exec_id: &str, qty: Decimal) -> LegState {
    LegState {
        instrument_id: instrument_id.into(),
        side,
        executions: vec![Execution {
            corrects: None,
            price: Decimal::new(50000, 2),
            quantity: qty,
            timestamp: "2026-07-06T14:31:00Z".into(),
            execution_id: Some(exec_id.into()),
            fee: None,
            fee_in_kind: None,
        }],
        role: None,
        order_id: None,
        state: None,
        tranche: None,
        price: None,
        filled: None,
        limit: None,
    }
}

/// Local replica of `stadium::sim::tests_support::condor_intent` (see module
/// doc divergence note #1): a 4-leg, ratio-1 XSP condor at the given combo
/// qty. Its strikes (480..483) name none of the `LEGS` fill ids, so the
/// pre-pass's declared-leg match never applies to it: only leg COUNT (4),
/// per-leg RATIO (1 each), and combo QTY matter to `OrderLifecycle::fold`.
fn condor_intent(qty: Decimal) -> OrderIntent {
    OrderIntent {
        hedge_ref: None,
        intent_id: taji_brokerage::ids::mint("intent"),
        account: "5RH00000".into(),
        source: OrderSource::Seat("demo".into()),
        ref_price: Decimal::new(500, 0),
        ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
        kind: OrderKind::Spread {
            legs: (0..4)
                .map(|k| taji_brokerage::intent::Leg {
                    instrument: Instrument::Option {
                        root: "XSP".into(),
                        expiry: jiff::civil::date(2026, 7, 6),
                        strike: Decimal::new(480 + k, 0),
                        right: if k < 2 {
                            OptionRight::Put
                        } else {
                            OptionRight::Call
                        },
                    },
                    side: if k % 2 == 0 { Side::Sell } else { Side::Buy },
                    ratio: 1,
                    effect: Some(PositionIntentEffect::Open),
                })
                .collect(),
            qty,
            net: NetPrice::Credit(Decimal::new(95, 2)),
            tif: Tif::Day,
            session: EquitySession::Regular,
            constraints: None,
            chase: None,
            exits: vec![],
        },
    }
}

fn fill(iid: uuid::Uuid, instrument_id: &str, execution_id: &str, qty: Decimal) -> EventKind {
    EventKind::LegFilled {
        intent_id: iid,
        broker: "third".into(),
        order_id: "o1".into(),
        instrument_id: instrument_id.into(),
        side: Side::Sell,
        price: Decimal::new(20, 2),
        quantity: qty,
        fee: None,
        fee_in_kind: None,
        execution_id: execution_id.into(),
        fill_source: FillSource::BrokerWire,
        role: None,
        tranche: None,
    }
}

fn acked(iid: uuid::Uuid, order_id: &str) -> EventKind {
    EventKind::OrderAcked {
        native_id: None,
        intent_id: iid,
        broker: "third".into(),
        order_id: order_id.into(),
    }
}

fn terminated(iid: uuid::Uuid, state: TerminalState) -> EventKind {
    EventKind::OrderTerminated {
        intent_id: iid,
        order_id: "o1".into(),
        state,
        terminal_source: TerminalSource::BrokerWire,
        broker: "third".into(),
        why: None,
    }
}

const LEGS: [&str; 4] = [
    "XSP260706P09023000",
    "XSP260706P09022000",
    "XSP260706C09016000",
    "XSP260706C09017000",
];

// ── The 4 core golden tests ────────────────────────────────────────────────

#[test]
fn all_legs_match_is_reconciled() {
    let iid = taji_brokerage::ids::mint("intent");
    let evs = vec![
        ev(1, acked(iid, "o1")),
        ev(2, fill(iid, "XSP260706P09023000", "e1", Decimal::ONE)),
        ev(3, terminated(iid, TerminalState::Filled)),
    ];
    let res = run(
        "5RH00000",
        &evs,
        &[],
        &[leg_pos("XSP260706P09023000", -1)],
        &expected_refs_from(&evs),
        "third",
        &BTreeMap::new(),
        &BTreeMap::new(),
        "2026-07-06T14:40:00Z".parse().unwrap(),
    );
    assert!(clean(&res.findings));
}

/// An order and a position that are not ours: the pass is CLEAN, the position
/// is carried as out-of-scope DATA, and neither is adopted.
///
/// The account is multi-actor by premise, so
/// somebody else's order and somebody else's position are the steady state, and
/// a verdict computed over them is a verdict about the account's other users.
/// What must hold, and is what this pins: nothing is adopted, nothing
/// halts, and the POSITION is still reported by id and quantity -- the order is
/// not reported at all, because an order of somebody else's has no consequence
/// this reconciler can act on.
#[test]
fn an_order_and_a_position_that_are_not_ours_are_out_of_scope_not_adopted() {
    // Broker lists an order stadium never placed; positions show a leg we do not own.
    let theirs = OrderSnapshot {
        native_id: None,
        order_id: "not-our-order-1".into(),
        ref_id: Some("not-ours".into()),
        state: "filled".into(),
        cancelable: false,
        legs: vec![],
        asked: None,
        why: None,
    };
    let res = run(
        "5RH00000",
        &[],
        &[theirs],
        &[leg_pos("XSP260706P09031000", 3)],
        &expected_refs_from(&[]),
        "third",
        &BTreeMap::new(),
        &BTreeMap::new(),
        "2026-07-06T14:40:00Z".parse().unwrap(),
    );
    assert_eq!(
        res.findings,
        PassFindings::Compared {
            sightings: vec![],
            balances: BTreeMap::new(),
            out_of_scope: vec![OutOfScopePosition {
                instrument_id: "XSP260706P09031000".to_string(),
                broker_qty: Decimal::new(3, 0),
                avg_entry_price: None,
                current_price: None,
                unconfirmed: false,
            }],
            patches_applied: 0,
        },
        "the position is reported as out of scope; the order is not a fact this pass computes"
    );
    assert!(
        res.synthetic_events.is_empty(),
        "nothing of somebody else's is ever adopted: {:?}",
        res.synthetic_events
    );
}

#[test]
fn leg_qty_mismatch_is_quantity_excess() {
    let iid = taji_brokerage::ids::mint("intent");
    let evs = vec![
        ev(1, acked(iid, "o1")),
        ev(2, fill(iid, "XSP260706P09023000", "e1", Decimal::ONE)),
        ev(3, terminated(iid, TerminalState::Filled)),
    ];
    // We think -1; broker says -3 for the same leg.
    let res = run(
        "5RH00000",
        &evs,
        &[],
        &[leg_pos("XSP260706P09023000", -3)],
        &expected_refs_from(&evs),
        "third",
        &BTreeMap::new(),
        &BTreeMap::new(),
        "2026-07-06T14:40:00Z".parse().unwrap(),
    );
    assert_eq!(
        sighted(&res.findings),
        BTreeMap::from([(
            "XSP260706P09023000".to_string(),
            (
                DiscrepancyKind::QuantityExcess,
                Decimal::new(-1, 0),
                Decimal::new(-3, 0)
            )
        )])
    );
}

#[test]
fn contradicted_lifecycle_is_irreconcilable() {
    // A locally-CONTRADICTED lifecycle
    // must halt at the pre-pass, BEFORE Phase D's local-vs-broker compare ever
    // runs. Full condor fills prove Filled by execution truth (lifecycle.rs);
    // a LATE Canceled claim then arrives for the same order -- a fully-executed
    // order cannot be canceled, so lifecycle.rs records
    // `Anomaly::ConflictingTerminalClaim` without suppressing the fill truth.
    let intent = condor_intent(Decimal::ONE); // qty=1, 4 legs, ratio=1 each
    let iid = intent.intent_id;
    let mut evs = vec![
        ev(
            1,
            EventKind::IntentReceived {
                intent: intent.clone(),
            },
        ),
        ev(2, acked(iid, "o1")),
    ];
    for (i, opt) in LEGS.iter().enumerate() {
        evs.push(ev(
            3 + i as i64,
            fill(iid, opt, &format!("e{i}"), Decimal::ONE),
        ));
    }
    evs.push(ev(7, terminated(iid, TerminalState::Canceled)));
    // No broker_orders/broker_positions passed -- proves the pre-pass fires
    // BEFORE Phase D would even have data to compare against.
    let res = run(
        "5RH00000",
        &evs,
        &[],
        &[],
        &expected_refs_from(&evs),
        "third",
        &BTreeMap::new(),
        &BTreeMap::new(),
        "2026-07-06T14:40:00Z".parse().unwrap(),
    );
    let reason = reserved_reason(&res.findings);
    assert!(
        reason.contains("ConflictingTerminalClaim"),
        "reason: {reason}"
    );
}

// ── Contract goldens (corrected pre-pass) ─────────

#[test]
fn partial_fill_then_cancel_is_irreconcilable() {
    // Only 2 of 4 legs fill, then Canceled -- a legitimate partial-fill-then-
    // cancel. D=2 != N=4 => not provably_atomic => fails closed.
    let intent = condor_intent(Decimal::ONE);
    let iid = intent.intent_id;
    let evs = vec![
        ev(1, EventKind::IntentReceived { intent }),
        ev(2, acked(iid, "o1")),
        ev(3, fill(iid, "XSP260706P09023000", "e0", Decimal::ONE)),
        ev(4, fill(iid, "XSP260706P09022000", "e1", Decimal::ONE)),
        ev(5, terminated(iid, TerminalState::Canceled)),
    ];
    let res = run(
        "5RH00000",
        &evs,
        &[],
        &[],
        &expected_refs_from(&evs),
        "third",
        &BTreeMap::new(),
        &BTreeMap::new(),
        "2026-07-06T14:40:00Z".parse().unwrap(),
    );
    let reason = reserved_reason(&res.findings);
    assert!(reason.contains("partial"), "reason: {reason}");
}

#[test]
fn filled_claim_with_zero_fills_is_irreconcilable() {
    let intent = condor_intent(Decimal::ONE);
    let iid = intent.intent_id;
    let evs = vec![
        ev(1, EventKind::IntentReceived { intent }),
        ev(2, acked(iid, "o1")),
        ev(3, terminated(iid, TerminalState::Filled)),
    ];
    let res = run(
        "5RH00000",
        &evs,
        &[],
        &[],
        &expected_refs_from(&evs),
        "third",
        &BTreeMap::new(),
        &BTreeMap::new(),
        "2026-07-06T14:40:00Z".parse().unwrap(),
    );
    let reason = reserved_reason(&res.findings);
    assert!(
        reason.contains("Filled terminal with zero leg fills"),
        "reason: {reason}"
    );
}

#[test]
fn clean_no_fill_cancel_is_not_irreconcilable() {
    let intent = condor_intent(Decimal::ONE);
    let iid = intent.intent_id;
    let evs = vec![
        ev(1, EventKind::IntentReceived { intent }),
        ev(2, acked(iid, "o1")),
        ev(3, terminated(iid, TerminalState::Canceled)),
    ];
    let res = run(
        "5RH00000",
        &evs,
        &[],
        &[],
        &expected_refs_from(&evs),
        "third",
        &BTreeMap::new(),
        &BTreeMap::new(),
        "2026-07-06T14:40:00Z".parse().unwrap(),
    );
    assert!(
        !matches!(res.findings, PassFindings::Reserved { .. }),
        "single ack + single clean cancel claim, no fills => no anomalies"
    );
}

#[test]
fn redelivered_execution_does_not_fake_atomic_completeness() {
    // Regression test: a 4-leg ratio-1 condor at qty=2. Leg 1 delivers
    // execution e1 (qty 1) TWICE (broker at-least-once re-delivery); legs
    // 2-4 each deliver a single execution at the true qty=2. An UNDEDUPED
    // guard would sum leg1 to 1+1=2 == Q and read D=4==N => false
    // provably_atomic => clean-continue. Deduped (first occurrence wins),
    // leg1 stays at 1 < Q=2 => not provably_atomic => fails closed on the
    // genuinely-incomplete combo.
    let intent = condor_intent(Decimal::TWO);
    let iid = intent.intent_id;
    let evs = vec![
        ev(1, EventKind::IntentReceived { intent }),
        ev(2, acked(iid, "o1")),
        ev(3, fill(iid, "XSP260706P09023000", "e1", Decimal::ONE)),
        ev(4, fill(iid, "XSP260706P09023000", "e1", Decimal::ONE)), // redelivered, same execution_id
        ev(5, fill(iid, "XSP260706P09022000", "e2", Decimal::TWO)),
        ev(6, fill(iid, "XSP260706C09016000", "e3", Decimal::TWO)),
        ev(7, fill(iid, "XSP260706C09017000", "e4", Decimal::TWO)),
        ev(8, terminated(iid, TerminalState::Canceled)),
    ];
    let res = run(
        "5RH00000",
        &evs,
        &[],
        &[],
        &expected_refs_from(&evs),
        "third",
        &BTreeMap::new(),
        &BTreeMap::new(),
        "2026-07-06T14:40:00Z".parse().unwrap(),
    );
    assert!(
        matches!(res.findings, PassFindings::Reserved { .. }),
        "an undeduped implementation reads this as clean; this is the re-delivery regression test"
    );
    let reason = reserved_reason(&res.findings);
    assert!(reason.contains("partial"), "reason: {reason}");
}

#[test]
fn redelivered_execution_does_not_false_halt_complete_fill() {
    // Mirror direction: qty=1 condor, all 4 legs genuinely complete,
    // but execution e1 (leg 1) is re-delivered. Dedup must treat the
    // re-delivery as a benign no-op (as the fold treats it), NOT double-
    // count leg1 to 2 > Q=1 (which would false-halt a clean complete fill).
    let intent = condor_intent(Decimal::ONE);
    let iid = intent.intent_id;
    let evs = vec![
        ev(1, EventKind::IntentReceived { intent }),
        ev(2, acked(iid, "o1")),
        ev(3, fill(iid, "XSP260706P09023000", "e1", Decimal::ONE)),
        ev(4, fill(iid, "XSP260706P09023000", "e1", Decimal::ONE)), // redelivered, same execution_id
        ev(5, fill(iid, "XSP260706P09022000", "e2", Decimal::ONE)),
        ev(6, fill(iid, "XSP260706C09016000", "e3", Decimal::ONE)),
        ev(7, fill(iid, "XSP260706C09017000", "e4", Decimal::ONE)),
        ev(8, terminated(iid, TerminalState::Filled)),
    ];
    let res = run(
        "5RH00000",
        &evs,
        &[],
        &[],
        &expected_refs_from(&evs),
        "third",
        &BTreeMap::new(),
        &BTreeMap::new(),
        "2026-07-06T14:40:00Z".parse().unwrap(),
    );
    assert!(
        !matches!(res.findings, PassFindings::Reserved { .. }),
        "dedup must make this provably_atomic and clean"
    );
}

/// A 5-lot vertical on `LEGS[0]` and `LEGS[1]`, its legs declared by those ids, cancelled after
/// `filled` on each leg.
fn cancelled_vertical(filled: [i64; 2]) -> (uuid::Uuid, Vec<Event>) {
    let mut intent = condor_intent(Decimal::new(5, 0));
    if let OrderKind::Spread { legs, .. } = &mut intent.kind {
        legs.truncate(2);
        for (leg, id) in legs.iter_mut().zip(LEGS) {
            leg.instrument = Instrument::of_symbol(id).unwrap();
        }
    }
    let iid = intent.intent_id;
    let evs = vec![
        ev(1, EventKind::IntentReceived { intent }),
        ev(2, acked(iid, "o1")),
        ev(3, fill(iid, LEGS[0], "e0", Decimal::new(filled[0], 0))),
        ev(4, fill(iid, LEGS[1], "e1", Decimal::new(filled[1], 0))),
        ev(5, terminated(iid, TerminalState::Canceled)),
    ];
    (iid, evs)
}

/// A proportional partial (2 of 5 on each declared leg, then cancelled) is classified from the
/// intent's own legs with no resolver, so every pass after it still compares and journals the
/// account's other fills.
#[test]
fn a_cancelled_proportional_partial_spread_leaves_later_passes_journaling() {
    let (_, mut evs) = cancelled_vertical([2, 2]);
    let x = taji_brokerage::ids::mint("intent");
    evs.push(ev(
        6,
        EventKind::IntentReceived {
            intent: equity_intent_qqq(x),
        },
    ));
    evs.push(ev(7, acked(x, "o-q")));
    let broker = vec![OrderSnapshot {
        native_id: None,
        order_id: "o-q".into(),
        ref_id: Some(x.to_string()),
        state: "filled".into(),
        cancelable: false,
        legs: vec![leg_state("QQQ", Side::Buy, "e-q", Decimal::ONE)],
        asked: None,
        why: None,
    }];
    let positions = [
        leg_pos(LEGS[0], -2),
        leg_pos(LEGS[1], -2),
        leg_pos("QQQ", 1),
    ];
    let refs = expected_refs_from(&evs);
    for (pass, now) in [c1_now(), c1_now() + jiff::SignedDuration::from_secs(5)]
        .into_iter()
        .enumerate()
    {
        let res = journaled_pass(
            &mut evs,
            &broker,
            &positions,
            &refs,
            "third",
            &BTreeMap::new(),
            &BTreeMap::new(),
            now,
        );
        assert!(clean(&res.findings), "pass {pass}: {:?}", res.findings);
    }
    let journaled = evs
        .iter()
        .filter(|e| matches!(&e.kind, EventKind::LegFilled { execution_id, .. } if execution_id == "e-q"))
        .count();
    assert_eq!(journaled, 1, "the other order's fill is journaled once");
}

/// Uneven fills on the declared legs are no proportional partial: the pass stays reserved.
#[test]
fn an_uneven_partial_on_the_declared_legs_stays_reserved() {
    let (iid, evs) = cancelled_vertical([2, 1]);
    let res = run(
        "5RH00000",
        &evs,
        &[],
        &[],
        &expected_refs_from(&evs),
        "third",
        &BTreeMap::new(),
        &BTreeMap::new(),
        c1_now(),
    );
    let reason = reserved_reason(&res.findings);
    assert!(
        reason.contains(&iid.to_string()) && reason.contains("not a proportional partial"),
        "reason: {reason}"
    );
}

#[test]
fn zero_fill_double_ack_is_irreconcilable() {
    // No leg knowledge needed to catch this: a double-submit
    // (ConflictingAck) is seeding-independent and must surface even though
    // no fills exist yet.
    let intent = condor_intent(Decimal::ONE);
    let iid = intent.intent_id;
    let evs = vec![
        ev(1, EventKind::IntentReceived { intent }),
        ev(2, acked(iid, "o1")),
        ev(3, acked(iid, "o2")), // distinct order_id => ConflictingAck
        ev(4, terminated(iid, TerminalState::Canceled)),
    ];
    let res = run(
        "5RH00000",
        &evs,
        &[],
        &[],
        &expected_refs_from(&evs),
        "third",
        &BTreeMap::new(),
        &BTreeMap::new(),
        "2026-07-06T14:40:00Z".parse().unwrap(),
    );
    let reason = reserved_reason(&res.findings);
    assert!(reason.contains("ConflictingAck"), "reason: {reason}");
}

#[test]
fn rejected_after_full_fill_is_irreconcilable() {
    // Full condor fill (provably_atomic), THEN a Rejected claim arrives. The
    // fold's :261-271 early return fires (exec_filled == true) and records
    // ConflictingTerminalClaim{kept: Filled, rejected: Rejected} -- NOT
    // RejectAfterFill (that anomaly only fires when exec_filled is false at
    // claim delivery).
    let intent = condor_intent(Decimal::ONE);
    let iid = intent.intent_id;
    let mut evs = vec![
        ev(1, EventKind::IntentReceived { intent }),
        ev(2, acked(iid, "o1")),
    ];
    for (i, opt) in LEGS.iter().enumerate() {
        evs.push(ev(
            3 + i as i64,
            fill(iid, opt, &format!("e{i}"), Decimal::ONE),
        ));
    }
    evs.push(ev(7, terminated(iid, TerminalState::Rejected)));
    let res = run(
        "5RH00000",
        &evs,
        &[],
        &[],
        &expected_refs_from(&evs),
        "third",
        &BTreeMap::new(),
        &BTreeMap::new(),
        "2026-07-06T14:40:00Z".parse().unwrap(),
    );
    let reason = reserved_reason(&res.findings);
    assert!(
        reason.contains("ConflictingTerminalClaim"),
        "reason: {reason} (must NOT be RejectAfterFill -- fold's exec_filled early return wins)"
    );
}

// ── crash-at-any-seq proptest (TOTAL + never-forges-wire-truth) ────

/// A full 6-event condor lifecycle (ack + 4 legfilled + terminal), the
/// terminal parameterized on `terminal_state` so the proptest can vary what
/// the broker's terminal claim actually was. Reuses `condor_intent` + the
/// file's own `acked`/`fill`/`terminated` helpers so the shape matches the
/// golden tests exactly (an `IntentReceived` DOES precede the ack here).
fn full_condor_lifecycle(terminal_state: TerminalState) -> Vec<Event> {
    let intent = condor_intent(Decimal::ONE);
    let iid = intent.intent_id;
    let mut v = vec![
        ev(1, EventKind::IntentReceived { intent }),
        ev(2, acked(iid, "o1")),
    ];
    for (i, opt) in LEGS.iter().enumerate() {
        v.push(ev(
            3 + i as i64,
            fill(iid, opt, &format!("e{i}"), Decimal::ONE),
        ));
    }
    v.push(ev(7, terminated(iid, terminal_state)));
    v
}

/// Broker-truth shapes for the crash-at-any-seq proptest, keyed by a small
/// index so it composes with `prop_oneof!`/range seats directly:
/// 0 = broker reports no positions at all; 1 = broker reports exactly the
/// intended short leg (`opt-p2`, qty -1); 2 = broker reports the SAME leg at
/// a mismatched quantity (-3), exercising the per-leg-mismatch path.
fn broker_positions_for(shape: u8) -> Vec<InstrumentPosition> {
    match shape {
        0 => vec![],
        1 => vec![leg_pos("XSP260706P09023000", -1)],
        _ => vec![leg_pos("XSP260706P09023000", -3)],
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 500, ..ProptestConfig::default() })]
    // Kill the pipeline at every prefix length (0..=7) of a full condor
    // lifecycle, CROSSED with every terminal state the broker's wire claim
    // might carry AND every broker-position shape the reconcile snapshot
    // might show -- so the 500 cases traverse real interleavings instead of
    // repeating the same 7 cuts against one fixed broker truth. Divergence
    // from a plain listing: `full_condor_lifecycle` here
    // includes the `IntentReceived` event a plain version omits, which
    // is what actually engages the pre-pass fold-guard (module doc) across
    // the varied terminal states -- without it, `terminal_state` would be
    // dead weight (Phase D never reads `OrderTerminated` at all).
    //
    // Two LOAD-BEARING invariants:
    //   (a) totality -- `run()` must never panic across any crash prefix x
    //       terminal-state x broker-shape combination. If it panicked, this
    //       test would fail at the panic site, before the asserts below run.
    //   (b) every synthetic terminal `run()` emits carries a NON-wire
    //       `terminal_source` -- the reconciler never forges wire truth.
    // The `tag()` match itself is structurally tautological (`tag()` can
    // only ever return one of its declared variants); kept as a
    // readability anchor, not as the load-bearing assertion.
    #[test]
    fn crash_at_any_seq_converges_or_classifies(
        cut in 0usize..=7,
        terminal_state in prop_oneof![
            Just(TerminalState::Filled),
            Just(TerminalState::Canceled),
            Just(TerminalState::Rejected),
            Just(TerminalState::Expired),
        ],
        broker_shape in 0u8..=2,
    ) {
        let full = full_condor_lifecycle(terminal_state);
        let prefix = &full[..cut.min(full.len())];
        let broker_positions = broker_positions_for(broker_shape);
        let res = run(
            "5RH00000",
            prefix,
            &[],
            &broker_positions,
            &expected_refs_from(prefix),
            "third",
            &BTreeMap::new(),
            &BTreeMap::new(),
            "2026-07-06T14:40:00Z".parse().unwrap(),
        );
        // Every synthetic terminal carries a NON-wire terminal_source.
        for ev in &res.synthetic_events {
            if let EventKind::OrderTerminated { terminal_source, .. } = &ev.kind {
                prop_assert_ne!(*terminal_source, TerminalSource::BrokerWire,
                    "reconciler never forges wire truth");
            }
        }
    }
}

// ── reconcile_pass driver smoke test (fetch -> run -> commit) ─────

#[tokio::test]
async fn reconcile_pass_commits_synthetic_events_from_the_pure_run() {
    // Journal seeded with a PENDING (never-acked) condor intent. `reconcile_pass`
    // must (1) fetch broker truth via `SimBroker` (an injected FOREIGN order +
    // its always-empty `option_positions` stub), (2) fold that through the pure
    // `run()`, and (3) COMMIT any synthetic events `run()` produced back to the
    // journal -- not just compute them in memory.
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let sim = Arc::new(SimBroker::new());

    let pending = condor_intent(Decimal::ONE);
    let pending_iid = pending.intent_id;
    let seed_ts: jiff::Timestamp = "2026-07-06T14:29:00Z".parse().unwrap();
    journal
        .append_money(&[
            NewEvent::new(
                account,
                seed_ts,
                EventKind::IntentReceived { intent: pending },
            ),
            NewEvent::new(account, seed_ts, declared("seat:demo", demo_table())),
        ])
        .await
        .unwrap();

    // A foreign order this account never placed (order-history noise);
    // `ref_id` deliberately does not match `pending_iid`, so Phase A cannot
    // adopt it and the pending intent instead falls through to the LOST path.
    sim.inject_foreign(OrderSnapshot {
        native_id: None,
        order_id: "foreign-1".into(),
        ref_id: Some("not-ours".into()),
        state: "filled".into(),
        cancelable: false,
        legs: vec![],
        asked: None,
        why: None,
    });

    let now: jiff::Timestamp = "2026-07-06T14:40:00Z".parse().unwrap();
    let ops: Arc<dyn ReconcileOps> = Arc::new(ReconcileView::new(sim.clone()));
    // reconcile_pass is a terminal WRITER and carries the writer-side
    // contradiction escalation, so the pass takes the node's halt controller.
    let halt = HaltController::new(
        journal.clone(),
        tempfile::tempdir().unwrap().keep(),
        Clock::Wall,
    );
    let outcome = listed_pass(account, &journal, &ops, None, "tok", now, &halt)
        .await
        .unwrap();

    // (a) Fetch + run wiring. The injected order belongs to somebody else and
    // the venue holds no position at all, so nothing is out of scope; the one
    // sighting is the pending intent no venue order answers (Phase A). The
    // wiring this test exists to prove -- fetch, fold, commit -- is asserted
    // by (b) below.
    assert_eq!(
        order_missing(&outcome.findings),
        vec![("XSP".to_string(), vec![pending_iid])],
        "{:?}",
        outcome.findings
    );
    assert_eq!(outcome.findings.out_of_scope(), Some(&[][..]));
    assert!(
        lost_terminals(&journal.events_since(account, None).await.unwrap()).is_empty(),
        "a first sighting writes no terminal"
    );

    // (b) Commit wiring: the next quiet pass confirms the break under the
    // owner's `Adopt`, and the LOST terminal it implies must have been
    // appended to the journal, not just returned in memory.
    listed_pass(
        account,
        &journal,
        &ops,
        None,
        "tok",
        now + jiff::SignedDuration::from_secs(5),
        &halt,
    )
    .await
    .unwrap();
    let committed = journal.events_since(account, None).await.unwrap();
    assert_eq!(
        lost_terminals(&committed),
        vec![(pending_iid, pending_iid.to_string(), "sim".to_string())],
        "reconcile_pass must commit what the pass implies, not just compute it: {committed:?}"
    );
    // The sim echoes the ref it stakes, so no listed order under it is the
    // venue saying none was placed: final, never `Unknown` holding the intent open.
    assert_eq!(
        ended(&committed, pending_iid),
        Some((
            TerminalState::Rejected,
            Some("not placed: sim has no such order".to_string())
        ))
    );
}

/// The sim behind an adapter that stakes its ref but has not shown its listing carries every
/// placed ref, ended orders included: `lists_every_placed_ref` keeps its default.
struct Unproven(ReconcileView);

impl ReconcileOps for Unproven {
    fn broker_id(&self) -> &'static str {
        self.0.broker_id()
    }

    fn expected_ref(&self, intent: &OrderIntent) -> Option<String> {
        self.0.expected_ref(intent)
    }

    fn order_status(
        &self,
        token: &str,
        order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        self.0.order_status(token, order_id)
    }

    fn orders_since(
        &self,
        token: &str,
        account: &str,
        since: jiff::Timestamp,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>> {
        self.0.orders_since(token, account, since)
    }

    fn positions(
        &self,
        token: &str,
        account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>>
    {
        self.0.positions(token, account)
    }
}

/// A venue not declared to list every placed ref says nothing of absence by
/// listing none under the staked one, so the pending intent's confirmed break ends `Unknown`,
/// never not placed; the same pass over the sim, which declares it, ends not placed.
#[tokio::test]
async fn an_unlisted_intent_is_not_placed_only_where_the_listing_carries_every_ref() {
    for (lists_every_ref, terminal) in [
        (false, (TerminalState::Unknown, None)),
        (
            true,
            (
                TerminalState::Rejected,
                Some("not placed: sim has no such order".to_string()),
            ),
        ),
    ] {
        let account = "5RH00000";
        let journal = Arc::new(MemJournal::new());
        let pending = condor_intent(Decimal::ONE);
        let iid = pending.intent_id;
        let seed_ts: jiff::Timestamp = "2026-07-06T14:29:00Z".parse().unwrap();
        journal
            .append_money(&[
                NewEvent::new(
                    account,
                    seed_ts,
                    EventKind::IntentReceived { intent: pending },
                ),
                NewEvent::new(account, seed_ts, declared("seat:demo", demo_table())),
            ])
            .await
            .unwrap();
        let sim = ReconcileView::new(Arc::new(SimBroker::new()));
        let ops: Arc<dyn ReconcileOps> = if lists_every_ref {
            Arc::new(sim)
        } else {
            Arc::new(Unproven(sim))
        };
        let halt = HaltController::new(
            journal.clone(),
            tempfile::tempdir().unwrap().keep(),
            Clock::Wall,
        );
        let now: jiff::Timestamp = "2026-07-06T14:40:00Z".parse().unwrap();
        for at in [now, now + jiff::SignedDuration::from_secs(5)] {
            listed_pass(account, &journal, &ops, None, "tok", at, &halt)
                .await
                .unwrap();
        }
        let committed = journal.events_since(account, None).await.unwrap();
        assert_eq!(
            lost_terminals(&committed),
            vec![(iid, iid.to_string(), "sim".to_string())]
        );
        assert_eq!(ended(&committed, iid), Some(terminal), "{lists_every_ref}");
    }
}

// ── reconcile classification over NON-EMPTY futures broker truth ─────────
// A future flows through the SAME Phase A/B-C/D/E as options with ZERO
// reconcile-logic change: the multi-leg pre-pass `else { continue }`s on
// non-`Spread` intents, so a single-leg future keys straight into
// Phase D/E by its contract `instrument_id`. `fill`/`leg_pos` are neutral
// (a Sell of N nets -N; broker truth is an `InstrumentPosition` on the same
// contract), so these reuse them with a futures contract id.

#[test]
fn future_held_and_matching_is_reconciled() {
    let iid = taji_brokerage::ids::mint("intent");
    let evs = vec![
        ev(1, acked(iid, "o1")),
        ev(2, fill(iid, "MNQZ26", "e1", Decimal::new(2, 0))), // Sell 2 -> -2
        ev(3, terminated(iid, TerminalState::Filled)),
    ];
    let res = run(
        "5RH00000",
        &evs,
        &[],
        &[leg_pos("MNQZ26", -2)], // broker holds the same -2
        &expected_refs_from(&evs),
        "third",
        &BTreeMap::new(),
        &BTreeMap::new(),
        "2026-07-06T14:40:00Z".parse().unwrap(),
    );
    assert!(clean(&res.findings));
}

#[test]
fn future_broker_flat_we_hold_is_position_missing() {
    let iid = taji_brokerage::ids::mint("intent");
    let evs = vec![
        ev(1, acked(iid, "o1")),
        ev(2, fill(iid, "MNQZ26", "e1", Decimal::new(2, 0))), // we hold -2
        ev(3, terminated(iid, TerminalState::Filled)),
    ];
    let res = run(
        "5RH00000",
        &evs,
        &[],
        &[], // broker flat on the contract
        &expected_refs_from(&evs),
        "third",
        &BTreeMap::new(),
        &BTreeMap::new(),
        "2026-07-06T14:40:00Z".parse().unwrap(),
    );
    assert_eq!(
        sighted(&res.findings),
        BTreeMap::from([(
            "MNQZ26".to_string(),
            (
                DiscrepancyKind::PositionMissing,
                Decimal::new(-2, 0),
                Decimal::ZERO
            )
        )])
    );
}

/// A futures contract we never traded is out of this seat's scope, reported by
/// id and quantity on a CLEAN pass. The property is that it is never
/// silently dropped and never halted on.
#[test]
fn future_broker_holds_unknown_contract_is_out_of_scope() {
    // No local fills; broker reports a futures contract we never traded.
    let res = run(
        "5RH00000",
        &[],
        &[],
        &[leg_pos("ESZ6", -1)],
        &expected_refs_from(&[]),
        "third",
        &BTreeMap::new(),
        &BTreeMap::new(),
        "2026-07-06T14:40:00Z".parse().unwrap(),
    );
    assert_eq!(
        res.findings,
        PassFindings::Compared {
            sightings: vec![],
            balances: BTreeMap::new(),
            out_of_scope: vec![OutOfScopePosition {
                instrument_id: "ESZ6".to_string(),
                broker_qty: Decimal::new(-1, 0),
                avg_entry_price: None,
                current_price: None,
                unconfirmed: false,
            }],
            patches_applied: 0,
        }
    );
}

#[test]
fn future_per_leg_qty_mismatch_is_quantity_excess() {
    let iid = taji_brokerage::ids::mint("intent");
    let evs = vec![
        ev(1, acked(iid, "o1")),
        ev(2, fill(iid, "MNQZ26", "e1", Decimal::new(2, 0))), // we hold -2
        ev(3, terminated(iid, TerminalState::Filled)),
    ];
    let res = run(
        "5RH00000",
        &evs,
        &[],
        &[leg_pos("MNQZ26", -3)], // broker shows -3 (mismatch)
        &expected_refs_from(&evs),
        "third",
        &BTreeMap::new(),
        &BTreeMap::new(),
        "2026-07-06T14:40:00Z".parse().unwrap(),
    );
    assert_eq!(
        sighted(&res.findings),
        BTreeMap::from([(
            "MNQZ26".to_string(),
            (
                DiscrepancyKind::QuantityExcess,
                Decimal::new(-2, 0),
                Decimal::new(-3, 0)
            )
        )])
    );
}

// ── adapter-declared expected_ref reconcile contract ─────────
//
// Anti-self-round-trip discipline: every ref below is a HARDCODED string
// literal (coid-shaped where it models a coid venue), NEVER derived from intent_id and
// NEVER imported from an adapter (stadium does not depend on it). These pin the
// forgery-guard PURPOSE, the coid adoption path, the oldest-adopts collision
// rule, the fail-closed map miss, and the None-ref semantics.

fn c1_now() -> jiff::Timestamp {
    "2026-07-06T14:40:00Z".parse().unwrap()
}

fn coid_snapshot(order_id: &str, coid: Option<&str>, state: &str) -> OrderSnapshot {
    OrderSnapshot {
        native_id: None,
        order_id: order_id.into(),
        ref_id: coid.map(Into::into),
        state: state.into(),
        cancelable: state == "confirmed",
        legs: vec![],
        asked: None,
        why: None,
    }
}

/// t2 -- forgery still halts (criterion 1): an acked order whose venue echo is a
/// DIFFERENT coid-shaped literal than the adapter staked -> forgery-guard Irreconcilable,
/// zero synthetics.
#[test]
fn coid_forgery_on_acked_order_halts() {
    let x = taji_brokerage::ids::mint("intent");
    let evs = vec![ev(1, acked(x, "venue-uuid-1"))];
    // Adapter staked the cls coid; the venue echoes a DIFFERENT (opg) coid.
    let expected_refs = BTreeMap::from([(x, Some("alpha-20260629-cls-DELL".to_string()))]);
    let broker = vec![coid_snapshot(
        "venue-uuid-1",
        Some("alpha-20260629-opg-DELL"),
        "filled",
    )];
    let res = run(
        "5RH00000",
        &evs,
        &broker,
        &[],
        &expected_refs,
        "third",
        &BTreeMap::new(),
        &BTreeMap::new(),
        c1_now(),
    );
    reserved_reason(&res.findings);
    assert!(
        res.synthetic_events.is_empty(),
        "a forged coid must synthesize nothing"
    );
    let reason = reserved_reason(&res.findings);
    assert!(
        reason.contains("forgery") && reason.contains("alpha-20260629-opg-DELL"),
        "reason must name the breach + the foreign coid: {reason}"
    );
}

/// t3 -- Phase A coid adoption: a pending (unacked) intent whose adapter stakes a
/// coid; the venue holds the order under that coid -> synthetic OrderAcked bound
/// to the broker order_id, NOT a LOST placeholder.
#[test]
fn phase_a_adopts_by_coid() {
    let intent = condor_intent(Decimal::ONE);
    let iid = intent.intent_id;
    let evs = vec![ev(1, EventKind::IntentReceived { intent })];
    let expected_refs = BTreeMap::from([(iid, Some("alpha-20260629-cls-DELL".to_string()))]);
    let broker = vec![coid_snapshot(
        "venue-uuid-7",
        Some("alpha-20260629-cls-DELL"),
        "confirmed",
    )];
    let res = run(
        "5RH00000",
        &evs,
        &broker,
        &[],
        &expected_refs,
        "third",
        &BTreeMap::new(),
        &BTreeMap::new(),
        c1_now(),
    );
    let adopted = res.synthetic_events.iter().find_map(|ne| match &ne.kind {
        EventKind::OrderAcked {
            intent_id,
            order_id,
            broker,
            ..
        } => Some((*intent_id, order_id.clone(), broker.clone())),
        _ => None,
    });
    assert_eq!(
        adopted,
        Some((iid, "venue-uuid-7".to_string(), "reconciler".to_string())),
        "Phase A adopts the coid-echoing venue order"
    );
    assert!(
        !res.synthetic_events.iter().any(|ne| matches!(
            &ne.kind,
            EventKind::OrderTerminated {
                terminal_source: TerminalSource::ReconcilerLostIntent,
                ..
            }
        )),
        "adopted, not LOST"
    );
}

/// t4 -- collision rule: two unacked intents sharing ONE coid `want` + ONE venue
/// order -> exactly one adoption (OLDEST by journal sequence), one LOST
/// terminal keyed on the younger intent's OWN intent_id once its `OrderMissing`
/// break confirms; never two OrderAcked for one order_id, on any pass.
#[test]
fn collision_oldest_adopts_younger_is_lost() {
    let older = condor_intent(Decimal::ONE);
    let younger = condor_intent(Decimal::ONE);
    let older_id = older.intent_id;
    let younger_id = younger.intent_id;
    // journal id 1 = oldest, id 2 = younger (local_events is id-ASC ordered).
    let mut evs = vec![
        ev(1, EventKind::IntentReceived { intent: older }),
        ev(2, EventKind::IntentReceived { intent: younger }),
        ev(3, declared("seat:demo", demo_table())),
    ];
    let want = "alpha-20260629-cls-DELL".to_string();
    let expected_refs = BTreeMap::from([
        (older_id, Some(want.clone())),
        (younger_id, Some(want.clone())),
    ]);
    let broker = vec![coid_snapshot(
        "venue-uuid-1",
        Some("alpha-20260629-cls-DELL"),
        "confirmed",
    )];
    let empty = BTreeMap::new();
    let pass = |evs: &mut Vec<Event>| {
        journaled_pass(
            evs,
            &broker,
            &[],
            &expected_refs,
            "third",
            &empty,
            &BTreeMap::new(),
            c1_now(),
        )
    };
    let acks = |evs: &[Event]| -> Vec<_> {
        evs.iter()
            .filter_map(|e| match &e.kind {
                EventKind::OrderAcked {
                    intent_id,
                    order_id,
                    ..
                } => Some((*intent_id, order_id.clone())),
                _ => None,
            })
            .collect()
    };

    // Pass 1: the oldest adopts; the younger is sighted, not terminated.
    let r1 = pass(&mut evs);
    assert_eq!(
        acks(&evs),
        vec![(older_id, "venue-uuid-1".to_string())],
        "only the OLDEST intent adopts the single venue order"
    );
    assert_eq!(
        order_missing(&r1.findings),
        vec![("XSP".to_string(), vec![younger_id])]
    );
    assert!(lost_terminals(&evs).is_empty());

    // Pass 2 sees pass 1's own ack move the account; pass 3 is quiet and confirms.
    pass(&mut evs);
    pass(&mut evs);
    assert_eq!(
        acks(&evs),
        vec![(older_id, "venue-uuid-1".to_string())],
        "the loser never adopts the order the winner holds, on any later pass"
    );
    assert_eq!(
        lost_terminals(&evs),
        vec![(younger_id, younger_id.to_string(), "third".to_string())],
        "the younger same-coid intent is LOST, keyed on its OWN intent_id (not the coid)"
    );
    assert_eq!(
        ended(&evs, younger_id),
        Some((
            TerminalState::Rejected,
            Some("not placed: third has no such order".to_string())
        )),
        "the venue holds one order per coid: the younger placed nothing"
    );
}

/// t5 -- fail-closed map miss: an acked order whose intent is ABSENT from
/// expected_refs (an OrderAcked with no IntentReceived anywhere in the account's
/// journal stream = corruption)
/// -> Irreconcilable (corruption reason), NOT a silent skip.
#[test]
fn acked_intent_missing_from_expected_refs_is_fail_closed() {
    let x = taji_brokerage::ids::mint("intent");
    let evs = vec![ev(1, acked(x, "venue-uuid-9"))];
    let broker = vec![coid_snapshot(
        "venue-uuid-9",
        Some("alpha-20260629-cls-DELL"),
        "filled",
    )];
    let expected_refs: BTreeMap<uuid::Uuid, Option<String>> = BTreeMap::new();
    let res = run(
        "5RH00000",
        &evs,
        &broker,
        &[],
        &expected_refs,
        "third",
        &BTreeMap::new(),
        &BTreeMap::new(),
        c1_now(),
    );
    reserved_reason(&res.findings);
    assert!(res.synthetic_events.is_empty());
    let reason = reserved_reason(&res.findings);
    assert!(
        reason.contains("missing from expected_refs"),
        "must be the corruption reason, not a silent skip: {reason}"
    );
}

/// t6 -- None semantics pinned (both directions): a `None` staked ref makes an
/// intent unadoptable (Phase A -> LOST) and un-forgeable (the forgery guard skips), and a `None`
/// broker echo is un-forgeable (the forgery guard skips) even when the adapter staked a coid.
#[test]
fn none_ref_semantics_skip_and_lost() {
    // (a) Phase A: adapter stakes None -> unadoptable -> LOST once confirmed, even with a
    // venue order.
    let intent = condor_intent(Decimal::ONE);
    let iid = intent.intent_id;
    let mut evs_a = vec![
        ev(1, EventKind::IntentReceived { intent }),
        ev(2, declared("seat:demo", demo_table())),
    ];
    let refs_a = BTreeMap::from([(iid, None)]);
    let broker_a = vec![coid_snapshot(
        "o",
        Some("alpha-20260629-cls-DELL"),
        "confirmed",
    )];
    for _ in 0..2 {
        journaled_pass(
            &mut evs_a,
            &broker_a,
            &[],
            &refs_a,
            "third",
            &BTreeMap::new(),
            &BTreeMap::new(),
            c1_now(),
        );
    }
    assert_eq!(
        lost_terminals(&evs_a),
        vec![(iid, iid.to_string(), "third".to_string())],
        "a None staked ref is unadoptable -> LOST"
    );
    assert!(
        !evs_a
            .iter()
            .any(|e| matches!(&e.kind, EventKind::OrderAcked { .. })),
        "None -> never adopts"
    );

    // (b) forgery guard: adapter stakes None -> not forgeable -> skip (even with a venue echo).
    let y = taji_brokerage::ids::mint("intent");
    let evs_b = vec![ev(1, acked(y, "o2"))];
    let refs_b = BTreeMap::from([(y, None)]);
    let broker_b = vec![coid_snapshot("o2", Some("anything"), "filled")];
    let res_b = run(
        "5RH00000",
        &evs_b,
        &broker_b,
        &[],
        &refs_b,
        "third",
        &BTreeMap::new(),
        &BTreeMap::new(),
        c1_now(),
    );
    assert!(
        !matches!(res_b.findings, PassFindings::Reserved { .. }),
        "a None staked ref is not forgeable -> D3 skips"
    );

    // (c) forgery guard: venue echoes None -> not forgeable -> skip (even when a coid was staked).
    let z = taji_brokerage::ids::mint("intent");
    let evs_c = vec![ev(1, acked(z, "o3"))];
    let refs_c = BTreeMap::from([(z, Some("alpha-20260629-cls-DELL".to_string()))]);
    let broker_c = vec![coid_snapshot("o3", None, "filled")];
    let res_c = run(
        "5RH00000",
        &evs_c,
        &broker_c,
        &[],
        &refs_c,
        "third",
        &BTreeMap::new(),
        &BTreeMap::new(),
        c1_now(),
    );
    assert!(
        !matches!(res_c.findings, PassFindings::Reserved { .. }),
        "a None broker echo is not forgeable -> D3 skips"
    );
}

// ── OrderTerminated structural dedupe through reconcile ────────

/// Reconcile-synthesized terminals carry the VENUE broker tag threaded
/// into the pure `run()` as data — Phase C corrections AND Phase A LOST
/// placeholders — so their dedupe keys collide with a wire writer's terminal
/// for the same venue fact (the whole point of the structural dedupe).
/// Synthesized acks/fills keep the `"reconciler"` namespace, untouched.
#[test]
fn synthesized_terminals_carry_the_venue_broker_tag() {
    // Phase C correction: acked order, venue shows cancelled, no local terminal.
    let x = taji_brokerage::ids::mint("intent");
    let evs = vec![ev(1, acked(x, "o-c"))];
    let expected_refs = BTreeMap::from([(x, Some(x.to_string()))]);
    let broker = vec![coid_snapshot("o-c", Some(&x.to_string()), "cancelled")];
    let res = run(
        "5RH00000",
        &evs,
        &broker,
        &[],
        &expected_refs,
        "third",
        &BTreeMap::new(),
        &BTreeMap::new(),
        c1_now(),
    );
    let corr = res
        .synthetic_events
        .iter()
        .find_map(|ne| match &ne.kind {
            EventKind::OrderTerminated {
                order_id,
                state,
                terminal_source,
                broker,
                ..
            } if order_id == "o-c" => Some((state, terminal_source, broker.clone())),
            _ => None,
        })
        .expect("Phase C must synthesize the missed terminal");
    assert_eq!(corr.0, &TerminalState::Canceled);
    assert_eq!(corr.1, &TerminalSource::ReconcilerCorrection);
    assert_eq!(
        corr.2, "third",
        "correction terminal names the VENUE, not 'reconciler'"
    );

    // Phase A LOST terminal: pending intent, empty venue, confirmed and adopted.
    let pending = condor_intent(Decimal::ONE);
    let pending_iid = pending.intent_id;
    let mut evs2 = vec![
        ev(1, EventKind::IntentReceived { intent: pending }),
        ev(2, declared("seat:demo", demo_table())),
    ];
    let refs2 = expected_refs_from(&evs2);
    for _ in 0..2 {
        journaled_pass(
            &mut evs2,
            &[],
            &[],
            &refs2,
            "third",
            &BTreeMap::new(),
            &BTreeMap::new(),
            c1_now(),
        );
    }
    assert_eq!(
        lost_terminals(&evs2),
        vec![(pending_iid, pending_iid.to_string(), "third".to_string())],
        "LOST terminal names the VENUE, not 'reconciler'"
    );
}

/// A `ReconcileOps` double that constructs THE race the structural dedupe exists for: its
/// `positions` (called by `reconcile_pass` strictly AFTER the journal read)
/// journals a BrokerWire terminal for the order — a wire writer landing its
/// terminal between the pass's read and the pass's commit — then reports the
/// venue snapshot that makes Phase C synthesize a correction for that same
/// order.
struct RacingOps {
    journal: Arc<MemJournal>,
    account: String,
    iid: uuid::Uuid,
    /// The state the racing WIRE terminal journals mid-pass.
    racing_state: TerminalState,
    /// The venue state string the snapshot reports (drives the correction).
    snapshot_state: String,
}

impl ReconcileOps for RacingOps {
    fn broker_id(&self) -> &'static str {
        "sim"
    }
    fn expected_ref(&self, intent: &OrderIntent) -> Option<String> {
        Some(intent.intent_id.to_string())
    }
    fn order_status(
        &self,
        _token: &str,
        _order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        Box::pin(async { Err(BrokerageError::Unsupported("unused in this test".into())) })
    }
    fn orders_since(
        &self,
        _token: &str,
        _account: &str,
        _since: jiff::Timestamp,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>> {
        Box::pin(async move {
            Ok(vec![OrderSnapshot {
                native_id: None,
                order_id: "o-race".into(),
                ref_id: Some(self.iid.to_string()),
                state: self.snapshot_state.clone(),
                cancelable: false,
                legs: vec![],
                asked: None,
                why: None,
            }])
        })
    }
    fn positions(
        &self,
        _token: &str,
        _account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>>
    {
        Box::pin(async move {
            // THE RACE WINDOW: reconcile_pass already read local events;
            // a wire terminal lands now, before the pass
            // commits its synthetics.
            self.journal
                .append_money(&[NewEvent::new(
                    self.account.as_str(),
                    "2026-07-06T14:31:00Z".parse().unwrap(),
                    EventKind::OrderTerminated {
                        intent_id: self.iid,
                        order_id: "o-race".into(),
                        state: self.racing_state,
                        terminal_source: TerminalSource::BrokerWire,
                        broker: "sim".into(),
                        why: None,
                    },
                )])
                .await
                .expect("racing wire-terminal append");
            Ok(vec![])
        })
    }
}

fn equity_intent_qqq(iid: uuid::Uuid) -> OrderIntent {
    OrderIntent {
        hedge_ref: None,
        intent_id: iid,
        account: "5RH00000".into(),
        source: OrderSource::Seat("alpha".into()),
        ref_price: Decimal::new(500, 0),
        ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
        kind: OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "QQQ".into(),
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Moc),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        },
    }
}

async fn seed_acked_equity(journal: &Arc<MemJournal>, account: &str, iid: uuid::Uuid) {
    let ts: jiff::Timestamp = "2026-07-06T14:30:00Z".parse().unwrap();
    journal
        .append_money(&[
            NewEvent::new(
                account,
                ts,
                EventKind::IntentReceived {
                    intent: equity_intent_qqq(iid),
                },
            ),
            NewEvent::new(
                account,
                ts,
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "sim".into(),
                    order_id: "o-race".into(),
                },
            ),
        ])
        .await
        .unwrap();
}

fn race_halt(journal: &Arc<MemJournal>) -> HaltController<MemJournal> {
    HaltController::new(
        journal.clone(),
        tempfile::tempdir().unwrap().keep(),
        Clock::Wall,
    )
}

/// Every halt latched over `journal`, as its `Halted` rows: scope, taxonomy, reason.
async fn halts(journal: &MemJournal) -> Vec<(HaltScope, HaltTaxonomy, String)> {
    (journal
        .events_since(stadium::halt::HALT_STREAM, None)
        .await
        .unwrap())
    .into_iter()
    .filter_map(|e| match e.kind {
        EventKind::Halted {
            scope,
            taxonomy,
            reason,
        } => Some((scope, taxonomy, reason)),
        _ => None,
    })
    .collect()
}

/// In the DEPLOYED shape: a Phase C
/// `Filled` correction racing a `Filled` wire terminal for the
/// same order DEDUPES SILENTLY — one terminal row, zero escalation.
#[tokio::test]
async fn phase_c_correction_racing_same_state_wire_terminal_dedupes_silently() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let iid = taji_brokerage::ids::mint("intent");
    seed_acked_equity(&journal, account, iid).await;
    let ops: Arc<dyn ReconcileOps> = Arc::new(RacingOps {
        journal: journal.clone(),
        account: account.into(),
        iid,
        racing_state: TerminalState::Filled,
        snapshot_state: "filled".into(),
    });
    let halt = race_halt(&journal);

    let now: jiff::Timestamp = "2026-07-06T14:40:00Z".parse().unwrap();
    listed_pass(account, &journal, &ops, None, "tok", now, &halt)
        .await
        .unwrap();

    assert!(
        !halt.is_halted(&HaltScope::Global),
        "same-state race is the benign absorbed race -- ZERO escalation"
    );
    assert!(halts(&journal).await.is_empty(), "zero halts");
    let evs = journal.events_since(account, None).await.unwrap();
    let terminals: Vec<_> = evs
        .iter()
        .filter(|e| matches!(e.kind, EventKind::OrderTerminated { .. }))
        .collect();
    assert_eq!(
        terminals.len(),
        1,
        "exactly ONE terminal row for the raced order"
    );
}

/// In the DEPLOYED shape: the correction and the wire
/// terminal DISAGREE on `TerminalState` (venue truth contradicted). The second
/// terminal is never journaled (first state stands) and `reconcile_pass` — the
/// writer — latches the GLOBAL `ProtocolContradiction` halt.
/// Fail-closed; the venue stays named in the reason text).
#[tokio::test]
async fn phase_c_correction_racing_conflicting_wire_terminal_halts_protocol_contradiction() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let iid = taji_brokerage::ids::mint("intent");
    seed_acked_equity(&journal, account, iid).await;
    let ops: Arc<dyn ReconcileOps> = Arc::new(RacingOps {
        journal: journal.clone(),
        account: account.into(),
        iid,
        racing_state: TerminalState::Canceled,
        snapshot_state: "filled".into(),
    });
    let halt = race_halt(&journal);

    let now: jiff::Timestamp = "2026-07-06T14:40:00Z".parse().unwrap();
    listed_pass(account, &journal, &ops, None, "tok", now, &halt)
        .await
        .unwrap();

    assert_eq!(
        halt.blocking(&HaltScope::Global),
        Some((HaltScope::Global, HaltTaxonomy::ProtocolContradiction)),
        "the WRITER latched the GLOBAL ProtocolContradiction halt (B1)"
    );
    let got = halts(&journal).await;
    assert_eq!(got.len(), 1, "exactly one halt: {got:?}");
    assert_eq!(
        (&got[0].0, got[0].1),
        (&HaltScope::Global, HaltTaxonomy::ProtocolContradiction)
    );
    assert!(
        got[0].2.contains("sim order o-race"),
        "the contradicted venue + order stay named in the reason text: {}",
        got[0].2
    );
    let evs = journal.events_since(account, None).await.unwrap();
    let states: Vec<_> = evs
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::OrderTerminated { state, .. } => Some(*state),
            _ => None,
        })
        .collect();
    assert_eq!(
        states,
        vec![TerminalState::Canceled],
        "ONE terminal row; the FIRST state stands; the contradicting Filled was never journaled"
    );
}

// ── LegFilled venue-broker stamp + cross-provenance fill dedupe ────────

/// Fill-patch-synthesized fills carry the VENUE broker
/// and `ReconcilerDiscovery` provenance — broker names the venue, provenance
/// is its own dimension.
#[test]
fn synthesized_fills_carry_venue_broker_and_discovery_provenance() {
    // Filled-while-down: acked order, no local fills/terminal; venue reports
    // filled with one executed leg.
    let x = taji_brokerage::ids::mint("intent");
    let intent = equity_intent_qqq(x);
    let evs = vec![
        ev(1, EventKind::IntentReceived { intent }),
        ev(2, acked(x, "o-d4")),
    ];
    let broker = vec![OrderSnapshot {
        native_id: None,
        order_id: "o-d4".into(),
        ref_id: Some(x.to_string()),
        state: "filled".into(),
        cancelable: false,
        legs: vec![leg_state("QQQ", Side::Buy, "e-d4", Decimal::ONE)],
        asked: None,
        why: None,
    }];
    let expected_refs = BTreeMap::from([(x, Some(x.to_string()))]);
    let res = run(
        "5RH00000",
        &evs,
        &broker,
        &[leg_pos("QQQ", 1)],
        &expected_refs,
        "third",
        &BTreeMap::new(),
        &BTreeMap::new(),
        c1_now(),
    );
    let (fill_broker, fill_source) = res
        .synthetic_events
        .iter()
        .find_map(|ne| match &ne.kind {
            EventKind::LegFilled {
                broker,
                fill_source,
                execution_id,
                ..
            } if execution_id == "e-d4" => Some((broker.clone(), *fill_source)),
            _ => None,
        })
        .expect("the fill patch must synthesize the missed fill");
    assert_eq!(
        fill_broker, "third",
        "synthesized fill names the VENUE, not 'reconciler'"
    );
    assert_eq!(
        fill_source,
        FillSource::ReconcilerDiscovery,
        "provenance lives in fill_source, its own dimension"
    );
}

/// The Phase D in-fold `(broker, execution_id)`
/// dedup COLLAPSES a wire fill and a reconciler-discovered fill for the
/// same execution — `expected` counts the execution ONCE, so the pass
/// is clean against a venue position of exactly one execution (a
/// "reconciler"-tagged twin under a DISTINCT key would double-count `expected`).
/// Hand-built history: such a pair can no longer be
/// journaled (the key collides), but replay folds must still collapse it.
#[test]
fn phase_d_expected_fold_collapses_wire_and_discovered_fill_for_one_execution() {
    let x = taji_brokerage::ids::mint("intent");
    let intent = equity_intent_qqq(x);
    let mk_fill = |fs| EventKind::LegFilled {
        intent_id: x,
        broker: "sim".into(),
        order_id: "o-c".into(),
        instrument_id: "QQQ".into(),
        side: Side::Buy,
        price: Decimal::new(50000, 2),
        quantity: Decimal::ONE,
        fee: None,
        fee_in_kind: None,
        execution_id: "e-1".into(),
        fill_source: fs,
        role: None,
        tranche: None,
    };
    let evs = vec![
        ev(1, EventKind::IntentReceived { intent }),
        ev(2, acked(x, "o-c")),
        ev(3, mk_fill(FillSource::BrokerWire)),
        ev(4, mk_fill(FillSource::ReconcilerDiscovery)),
        ev(
            5,
            EventKind::OrderTerminated {
                intent_id: x,
                order_id: "o-c".into(),
                state: TerminalState::Filled,
                terminal_source: TerminalSource::BrokerWire,
                broker: "sim".into(),
                why: None,
            },
        ),
    ];
    let expected_refs = BTreeMap::from([(x, Some(x.to_string()))]);
    // Venue truth: exactly ONE QQQ share. If Phase D double-counted the
    // duplicated execution, expected(QQQ) would be 2 vs broker 1 ->
    // a QuantityExcess sighting; the collapse yields a clean pass.
    let res = run(
        "5RH00000",
        &evs,
        &[],
        &[leg_pos("QQQ", 1)],
        &expected_refs,
        "sim",
        &BTreeMap::new(),
        &BTreeMap::new(),
        c1_now(),
    );
    assert!(
        clean(&res.findings),
        "same-key wire + discovered fill must count ONCE in Phase D expected: {:?}",
        res.findings
    );
}

/// A `ReconcileOps` double for the deployed-shape FILL race: a wire
/// writer journals its fill + Filled terminal INSIDE the `positions` read — after the pass's journal read, before its commit — and the venue
/// snapshot reports the same execution, so the fill patch synthesizes a discovery for an
/// execution the journal already holds.
struct FillRaceOps {
    journal: Arc<MemJournal>,
    account: String,
    iid: uuid::Uuid,
}

impl ReconcileOps for FillRaceOps {
    fn broker_id(&self) -> &'static str {
        "sim"
    }
    fn expected_ref(&self, intent: &OrderIntent) -> Option<String> {
        Some(intent.intent_id.to_string())
    }
    fn order_status(
        &self,
        _token: &str,
        _order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        Box::pin(async { Err(BrokerageError::Unsupported("unused in this test".into())) })
    }
    fn orders_since(
        &self,
        _token: &str,
        _account: &str,
        _since: jiff::Timestamp,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>> {
        Box::pin(async move {
            Ok(vec![OrderSnapshot {
                native_id: None,
                order_id: "o-frace".into(),
                ref_id: Some(self.iid.to_string()),
                state: "filled".into(),
                cancelable: false,
                legs: vec![leg_state("QQQ", Side::Buy, "e-frace", Decimal::ONE)],
                asked: None,
                why: None,
            }])
        })
    }
    fn positions(
        &self,
        _token: &str,
        _account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>>
    {
        Box::pin(async move {
            // THE RACE WINDOW: a wire writer lands its wire fill + terminal now.
            self.journal
                .append_money(&[
                    NewEvent::new(
                        self.account.as_str(),
                        "2026-07-06T14:31:00Z".parse().unwrap(),
                        EventKind::LegFilled {
                            intent_id: self.iid,
                            broker: "sim".into(),
                            order_id: "o-frace".into(),
                            instrument_id: "QQQ".into(),
                            side: Side::Buy,
                            price: Decimal::new(50000, 2),
                            quantity: Decimal::ONE,
                            fee: None,
                            fee_in_kind: None,
                            execution_id: "e-frace".into(),
                            fill_source: FillSource::BrokerWire,
                            role: None,
                            tranche: None,
                        },
                    ),
                    NewEvent::new(
                        self.account.as_str(),
                        "2026-07-06T14:31:00Z".parse().unwrap(),
                        EventKind::OrderTerminated {
                            intent_id: self.iid,
                            order_id: "o-frace".into(),
                            state: TerminalState::Filled,
                            terminal_source: TerminalSource::BrokerWire,
                            broker: "sim".into(),
                            why: None,
                        },
                    ),
                ])
                .await
                .expect("racing wire fill + terminal append");
            Ok(vec![InstrumentPosition {
                instrument_id: "QQQ".into(),
                side_quantity: Decimal::ONE,
                avg_entry_price: None,
                current_price: None,
            }])
        })
    }
}

/// In the deployed shape: a wire fill
/// journals inside the pass's `positions` read; the fill patch's discovery of the SAME
/// execution dedupes silently on the now-colliding `(venue, execution_id)`
/// key — ONE fill row, the filled store folds ONCE, zero escalation. This is
/// the structural closure of the read-vs-commit double-count that a
/// read-at-pass-start skip alone cannot see.
#[tokio::test]
async fn discovery_racing_wire_fill_dedupes_silently_and_folds_once() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let iid = taji_brokerage::ids::mint("intent");
    let ts: jiff::Timestamp = "2026-07-06T14:30:00Z".parse().unwrap();
    journal
        .append_money(&[
            NewEvent::new(
                account,
                ts,
                EventKind::IntentReceived {
                    intent: equity_intent_qqq(iid),
                },
            ),
            NewEvent::new(
                account,
                ts,
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "sim".into(),
                    order_id: "o-frace".into(),
                },
            ),
        ])
        .await
        .unwrap();
    let ops: Arc<dyn ReconcileOps> = Arc::new(FillRaceOps {
        journal: journal.clone(),
        account: account.into(),
        iid,
    });
    let halt = race_halt(&journal);

    let now: jiff::Timestamp = "2026-07-06T14:40:00Z".parse().unwrap();
    listed_pass(account, &journal, &ops, None, "tok", now, &halt)
        .await
        .unwrap();

    assert!(
        !halt.is_halted(&HaltScope::Global),
        "a raced fill dedupe is silent -- zero escalation"
    );
    assert!(halts(&journal).await.is_empty(), "zero halts");
    let evs = journal.events_since(account, None).await.unwrap();
    let fills: Vec<_> = evs
        .iter()
        .filter(|e| matches!(e.kind, EventKind::LegFilled { .. }))
        .collect();
    assert_eq!(
        fills.len(),
        1,
        "exactly ONE fill row for the raced execution"
    );
    assert!(
        matches!(
            &fills[0].kind,
            EventKind::LegFilled { fill_source: FillSource::BrokerWire, broker, .. } if broker == "sim"
        ),
        "the FIRST (wire) row stands; the discovery deduped against it"
    );
    assert_eq!(
        Projections::from_events(&evs).expected_qty(
            account,
            &taji_brokerage::intent::Instrument::Equity {
                symbol: "QQQ".into()
            }
        ),
        Decimal::ONE,
        "the filled store folds the raced execution ONCE (Buy 1 = +1)"
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// Phase E leg TRICHOTOMY: ours-with-unconfirmed-quantity
//
// Phase E sorts every broker-held leg into three classes: OURS (present in
// `expected`, i.e. a journaled fill put it there), OURS WITH UNCONFIRMED
// QUANTITY (named by an open item of ours with no fill on file), and OUT OF
// SCOPE. A two-bucket sort would classify a leg we genuinely held with NO fill
// on file as somebody else's, non-halting, with no observable at all.
//
// The third class is data on the clean pass (`PassFindings::Compared { out_of_scope }`),
// not a verdict, because an account is multi-actor by premise: somebody else's
// position is the steady state, not a finding. What none of these tests gives up
// is the DISCRIMINATION they exist for -- which legs this seat owns and must halt on.
//
// The shape that matters is the lost-ack one: a 4-leg 0DTE condor whose ack was lost.
// `expected` is EMPTY, so the Phase D per-leg loop -- which iterates `expected` --
// never compares those legs at all.
//
// The tests below pin BOTH directions. The guard's three conjuncts each exist to
// keep a normal-operation shape OUT of the halt, and each has its own negative
// test here; a change that widens any of them will fail one of these.
// ─────────────────────────────────────────────────────────────────────────────

/// The declared-leg resolution `reconcile_pass` builds for a condor intent:
/// venue option_id -> declared (strike, right). `LEGS` is the option-id order
/// `condor_intent` produces (strikes 480..483, puts then calls).
fn condor_resolution() -> BTreeMap<String, stadium::reconcile::LegRef> {
    use stadium::reconcile::LegRef;
    (0..4)
        .map(|k| {
            (
                LEGS[k as usize].to_string(),
                LegRef {
                    strike: Decimal::new(480 + k, 0),
                    right: if k < 2 {
                        OptionRight::Put
                    } else {
                        OptionRight::Call
                    },
                },
            )
        })
        .collect()
}

/// Settlement windows over the condor's single expiry (2026-07-06), exactly as
/// `reconcile_pass` derives them from stadium's own NYSE calendar.
fn condor_settlement_windows() -> BTreeMap<jiff::civil::Date, stadium::settlement::SettlementWindow>
{
    let d = jiff::civil::date(2026, 7, 6);
    BTreeMap::from([(
        d,
        stadium::settlement::SettlementWindow::for_expiry(d).expect("2026-07-06 is a NYSE session"),
    )])
}

/// The fabricated terminal an adopted `OrderMissing` writes for an intent Phase A could not
/// adopt, byte-for-byte.
fn reconciler_lost(iid: uuid::Uuid) -> EventKind {
    EventKind::OrderTerminated {
        intent_id: iid,
        order_id: iid.to_string(),
        state: TerminalState::Unknown,
        terminal_source: TerminalSource::ReconcilerLostIntent,
        broker: "second".into(),
        why: None,
    }
}

/// The four condor legs as venue positions (short body, long wings).
fn condor_positions() -> Vec<InstrumentPosition> {
    [(-1i64), 1, 1, -1]
        .iter()
        .zip(LEGS)
        .map(|(q, leg)| leg_pos(leg, *q))
        .collect()
}

/// THE lost-ack case. A 4-leg 0DTE condor intent is on file; the adapter stakes
/// no echoable ref (`expected_refs -> None`, the no-ref posture), so Phase A
/// cannot adopt and sights it `OrderMissing`. The venue nevertheless reports all
/// four legs held. `expected` is empty -- no fill was ever journaled.
///
/// Driven as THREE passes, which is also the honest picture of the latency this
/// guard carries: pass 1 only sights (an intent with no terminal is still
/// `in_flight` and must not halt anything); pass 2 confirms the break and, under
/// the seat's `order_missing: Adopt`, writes the fabricated LOST terminal; pass 3
/// reads that terminal back and sights every leg `UnconfirmedQuantity`.
#[test]
fn a_lost_condor_intent_owns_the_venue_legs_it_declared() {
    let intent = condor_intent(Decimal::ONE);
    let iid = intent.intent_id;
    let mut evs = vec![
        ev(1, EventKind::IntentReceived { intent }),
        ev(2, declared("seat:demo", demo_table())),
    ];
    let expected_refs = BTreeMap::from([(iid, None)]);
    let positions = condor_positions();
    let resolution = BTreeMap::from([(iid, condor_resolution())]);
    let pass = |evs: &mut Vec<Event>| {
        journaled_pass(
            evs,
            &[],
            &positions,
            &expected_refs,
            "second",
            &condor_settlement_windows(),
            &resolution,
            c1_now(),
        )
    };

    // ── Pass 1: Phase A sights. NOT a halt -- the intent could still be an
    // ordinary in-flight POST that this tick simply raced.
    let r1 = pass(&mut evs);
    assert!(
        lost_terminals(&evs).is_empty(),
        "a first sighting writes no terminal"
    );
    // The legs are out of scope; the one sighting is the intent itself. The property is the one in the message.
    assert!(
        matches!(
            &r1.findings,
            PassFindings::Compared { out_of_scope, .. } if out_of_scope.len() == 4
        ) && order_missing(&r1.findings) == [("XSP".to_string(), vec![iid])]
            && sighted(&r1.findings).len() == 1,
        "pass 1 must NOT halt on a merely in-flight intent; got {:?}",
        r1.findings
    );

    // ── Pass 2: quiet, so the break confirms and the owner's Adopt writes the
    // fabricated terminal.
    pass(&mut evs);
    assert_eq!(
        lost_terminals(&evs),
        vec![(iid, iid.to_string(), "second".to_string())],
        "the terminal is ReconcilerLostIntent, keyed on the intent"
    );
    assert_eq!(
        ended(&evs, iid),
        Some((TerminalState::Unknown, None)),
        "a venue that echoes no ref says nothing of absence"
    );

    // ── Pass 3: the terminal is read back. NOW the intent is one reconcile has
    // already looked at and failed to resolve.
    let r3 = pass(&mut evs);
    let sighted2 = sighted(&r3.findings);
    let mut want = LEGS.to_vec();
    want.sort_unstable();
    assert_eq!(
        sighted2.keys().map(String::as_str).collect::<Vec<_>>(),
        want,
        "every declared leg the venue holds is classified ours"
    );
    assert!(
        sighted2
            .values()
            .all(|v| v.0 == DiscrepancyKind::UnconfirmedQuantity && v.1 == Decimal::ZERO),
        "PRE-FIX this was a silent foreign verdict; got {sighted2:?}"
    );
}

/// Conjunct (ii) -- the venue class gate. The same lost condor, on an adapter that
/// DOES stake an echoable ref, does NOT claim the legs: there a LOST terminal
/// means "we asked the venue for an order echoing our ref and there was none",
/// which is genuine venue-backed evidence of absence, so the legs are out of
/// this seat's scope. They are marked unconfirmed all the same:
/// whether the venue echoes the staked ref is the adapter's to know, not the journal's.
/// Driven through `reconcile_pass` with no resolver, as the kernel binds every account: the
/// legs are named off the intent, keyed OCC as a ref-staking venue's positions are.
///
/// Without this conjunct the guard would latch FOREVER on every venue: a LOST
/// terminal is permanent, so the intent could never become settled and a seat
/// would halt on its first lost intent and stay halted for the life of the
/// journal.
#[tokio::test]
async fn a_ref_staking_adapter_settles_its_lost_intents() {
    let intent = condor_intent(Decimal::ONE);
    let iid = intent.intent_id;
    let OrderKind::Spread { legs, .. } = &intent.kind else {
        unreachable!("a condor is a spread")
    };
    let positions = [-1i64, 1, 1, -1]
        .iter()
        .zip(legs)
        .map(|(q, leg)| leg_pos(&leg.instrument.id(), *q))
        .collect();
    let journal = journal_of(vec![
        EventKind::IntentReceived {
            intent: intent.clone(),
        },
        reconciler_lost(iid),
    ])
    .await;
    let findings = reconciled_at(&journal, WindowOps::new(positions), &[], c1_now()).await;
    assert!(
        matches!(
            &findings,
            PassFindings::Compared { sightings, out_of_scope, .. }
                if sightings.is_empty() && out_of_scope.len() == 4 && out_of_scope.iter().all(|p| p.unconfirmed)
        ),
        "a ref-staking adapter's LOST terminal claims no break, yet ties back no fill; got {findings:?}"
    );
}

/// An option order lost on a venue that stakes a ref: Phase A sights it
/// lost, and the leg it names reads unconfirmed off the intent's own contract.
#[tokio::test]
async fn a_lost_option_order_on_a_ref_staking_venue_marks_its_leg() {
    let intent = OrderIntent {
        kind: OrderKind::Order {
            instrument: Instrument::Option {
                root: "AAPL".into(),
                expiry: jiff::civil::date(2026, 12, 18),
                strike: Decimal::new(200, 0),
                right: OptionRight::Call,
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Market),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        },
        ..equity_intent_qqq(taji_brokerage::ids::mint("intent"))
    };
    let journal = journal_of(vec![EventKind::IntentReceived { intent }]).await;
    let ops = WindowOps::new(vec![leg_pos("AAPL261218C00200000", 1)]);
    let findings = reconciled_at(&journal, ops, &[], c1_now()).await;
    assert!(
        matches!(findings.out_of_scope(), Some([p]) if p.unconfirmed),
        "{findings:?}"
    );
}

/// A human holds 3 QQQ and a QQQ order of ours was lost. Once the venue lists that order
/// finished unfilled, the lost intent can own none of the 3: the mark clears on that pass.
#[tokio::test]
async fn a_lost_intent_the_venue_lists_unfilled_unmarks_a_humans_position() {
    let iid = taji_brokerage::ids::mint("intent");
    let journal = journal_of(vec![
        EventKind::IntentReceived {
            intent: equity_intent_qqq(iid),
        },
        reconciler_lost(iid),
    ])
    .await;
    let before = reconciled_at(
        &journal,
        WindowOps::new(vec![leg_pos("QQQ", 3)]),
        &[],
        c1_now(),
    )
    .await;
    assert!(
        matches!(before.out_of_scope(), Some([p]) if p.instrument_id == "QQQ" && p.unconfirmed),
        "{before:?}"
    );

    let canceled = OrderSnapshot {
        native_id: None,
        order_id: "o-lost".into(),
        ref_id: Some(iid.to_string()),
        state: "canceled".into(),
        cancelable: false,
        legs: vec![leg_state_no_execs("QQQ", Side::Buy)],
        asked: None,
        why: None,
    };
    let after = reconciled_at(
        &journal,
        WindowOps::new(vec![leg_pos("QQQ", 3)]),
        &[canceled],
        c1_now() + jiff::SignedDuration::from_secs(5),
    )
    .await;
    assert!(
        matches!(after.out_of_scope(), Some([p]) if p.instrument_id == "QQQ" && !p.unconfirmed),
        "{after:?}"
    );
}

/// The mark a sighted-lost intent leaves is bounded from its FIRST sighting, as a
/// reconciler-lost one is from its terminal: by the next session open it lapses.
#[tokio::test]
async fn a_sighted_lost_intents_mark_lapses_at_the_next_session_open() {
    let iid = taji_brokerage::ids::mint("intent");
    let journal = journal_of(vec![EventKind::IntentReceived {
        intent: equity_intent_qqq(iid),
    }])
    .await;
    let first = reconciled_at(
        &journal,
        WindowOps::new(vec![leg_pos("QQQ", 3)]),
        &[],
        c1_now(),
    )
    .await;
    assert!(
        matches!(first.out_of_scope(), Some([p]) if p.unconfirmed),
        "{first:?}"
    );
    let next_day = reconciled_at(
        &journal,
        WindowOps::new(vec![leg_pos("QQQ", 3)]),
        &[],
        "2026-07-07T14:00:00Z".parse().unwrap(),
    )
    .await;
    assert!(
        matches!(next_day.out_of_scope(), Some([p]) if !p.unconfirmed),
        "{next_day:?}"
    );
}

/// Conjunct (iii) -- the expiry bound, which is what makes the halt DISCHARGEABLE.
/// The same lost condor, evaluated after its expiry has passed its settlement
/// deadline: an expired option is not a live position, so the intent stops owning
/// legs and a genuinely foreign leg is reportable again.
///
/// Without this bound a stale lost intent would own its (permanently
/// unresolvable, since a past expiry's chain lookup fails forever) legs for the
/// life of the journal, and the unprovable-ownership fallback below would make
/// the out-of-scope class unreachable on the account for good -- i.e. every
/// position any other actor ever opened would halt this seat.
#[test]
fn a_lost_intent_stops_owning_legs_once_its_expiry_has_settled() {
    let intent = condor_intent(Decimal::ONE);
    let iid = intent.intent_id;
    let evs = vec![
        ev(1, EventKind::IntentReceived { intent }),
        ev(2, reconciler_lost(iid)),
    ];
    let expected_refs = BTreeMap::from([(iid, None)]);
    // Two sessions later: past `deadline_ts` (the next session's open).
    let after: jiff::Timestamp = "2026-07-08T14:00:00Z".parse().unwrap();
    let windows = condor_settlement_windows();
    assert!(
        after >= windows[&jiff::civil::date(2026, 7, 6)].deadline_ts,
        "the test instant must be past the settlement deadline for this to mean anything"
    );
    let res = run(
        "5RH00000",
        &evs,
        &[],
        &condor_positions(),
        &expected_refs,
        "second",
        &windows,
        &BTreeMap::from([(iid, condor_resolution())]),
        after,
    );
    assert!(
        matches!(
            &res.findings,
            PassFindings::Compared { sightings, out_of_scope, .. } if sightings.is_empty() && out_of_scope.len() == 4
        ),
        "a settled expiry cannot be a live position; got {:?}",
        res.findings
    );
}

/// The guard is DISCRIMINATING, not blanket: a venue leg that no order or intent
/// of ours declares is still OUT OF SCOPE, even while a lost intent is outstanding -- the guard must
/// not swallow the class into a halt.
#[test]
fn a_leg_no_intent_of_ours_declares_is_still_out_of_scope() {
    let intent = condor_intent(Decimal::ONE);
    let iid = intent.intent_id;
    let evs = vec![
        ev(1, EventKind::IntentReceived { intent }),
        ev(2, reconciler_lost(iid)),
    ];
    let expected_refs = BTreeMap::from([(iid, None)]);
    let res = run(
        "5RH00000",
        &evs,
        &[],
        &[leg_pos("XSP260706P09026000", 3)],
        &expected_refs,
        "second",
        &condor_settlement_windows(),
        &BTreeMap::from([(iid, condor_resolution())]),
        c1_now(),
    );
    assert_eq!(
        res.findings,
        PassFindings::Compared {
            sightings: vec![],
            balances: BTreeMap::new(),
            out_of_scope: vec![OutOfScopePosition {
                instrument_id: "XSP260706P09026000".to_string(),
                broker_qty: Decimal::new(3, 0),
                avg_entry_price: None,
                current_price: None,
                unconfirmed: false,
            }],
            patches_applied: 0,
        },
        "an undeclared leg belongs to somebody else -- the guard must not swallow the class"
    );
}

/// Fail-closed when leg identity is UNPROVABLE: a lost, still-unexpired multi-leg
/// intent with no declared-leg resolution (resolver unbound, or a transient
/// resolution `Err`) means we cannot name its legs -- so we cannot prove a given
/// venue leg is NOT one of them. No leg may be sorted OUT OF SCOPE while such an
/// intent is outstanding. Bounded by conjunct (iii), so it cannot persist past
/// settlement.
#[test]
fn an_unresolvable_lost_multileg_intent_blocks_the_out_of_scope_verdict() {
    let intent = condor_intent(Decimal::ONE);
    let iid = intent.intent_id;
    let evs = vec![
        ev(1, EventKind::IntentReceived { intent }),
        ev(2, reconciler_lost(iid)),
    ];
    let expected_refs = BTreeMap::from([(iid, None)]);
    let res = run(
        "5RH00000",
        &evs,
        &[],
        &[leg_pos("XSP260706P09028000", 2)],
        &expected_refs,
        "second",
        &condor_settlement_windows(),
        &BTreeMap::new(), // NO resolution for the outstanding intent
        c1_now(),
    );
    assert_eq!(
        sighted(&res.findings),
        BTreeMap::from([(
            "XSP260706P09028000".to_string(),
            (
                DiscrepancyKind::UnconfirmedQuantity,
                Decimal::ZERO,
                Decimal::TWO
            )
        )]),
        "unprovable ownership must not resolve to out-of-scope"
    );
}

/// Case (a) of the trichotomy: an ours-order the venue has FINISHED with, whose
/// legs have no fill on file and whose SNAPSHOT names no execution either.
/// Needs no resolver: the venue's own order row supplies the leg ids.
///
/// The Phase B/C loop journals executions for every mapped terminal, so a
/// terminal snapshot carrying an execution reconciles CLEAN, pinned in
/// `src/reconcile.rs`'s
/// `a_terminal_partial_with_executions_journals_the_fills_and_reconciles_clean`.
///
/// What is reachable, and is what this arm exists for, is a terminal
/// snapshot with NO executions to patch: a futures adapter reports exactly
/// that for a `cancelled` order with a nonzero `filledQuantity` (see
/// [`leg_state_no_execs`]). The venue holds contracts, the order row names them,
/// and nothing quantifies them -- so it is sighted `UnconfirmedQuantity`.
#[test]
fn a_terminal_ours_order_owns_the_legs_it_names() {
    let iid = taji_brokerage::ids::mint("intent");
    let evs = vec![ev(1, acked(iid, "o1"))];
    let expected_refs = BTreeMap::from([(iid, Some(iid.to_string()))]);
    let broker = vec![OrderSnapshot {
        native_id: None,
        order_id: "o1".into(),
        ref_id: Some(iid.to_string()),
        state: "cancelled".into(), // DONE at the venue, partial on the way out
        cancelable: false,
        legs: vec![leg_state_no_execs(LEGS[0], Side::Sell)],
        asked: None,
        why: None,
    }];
    let res = run(
        "5RH00000",
        &evs,
        &broker,
        &[leg_pos(LEGS[0], -1)],
        &expected_refs,
        "third",
        &BTreeMap::new(),
        &BTreeMap::new(),
        c1_now(),
    );
    assert_eq!(
        sighted(&res.findings),
        BTreeMap::from([(
            LEGS[0].to_string(),
            (
                DiscrepancyKind::UnconfirmedQuantity,
                Decimal::ZERO,
                Decimal::NEGATIVE_ONE
            )
        )]),
        "PRE-FIX this was a silent foreign verdict"
    );
}

/// A venue's `expired` over a part fill carries its execution: the pass
/// journals the fill and the expiry, and the order folds a terminal partial
/// that keeps the venue's word.
#[test]
fn an_expired_snapshot_with_fills_folds_terminal_partial_keeping_expired() {
    let iid = taji_brokerage::ids::mint("intent");
    let evs = vec![ev(1, acked(iid, "o1"))];
    let expected_refs = BTreeMap::from([(iid, Some(iid.to_string()))]);
    let broker = vec![OrderSnapshot {
        native_id: None,
        order_id: "o1".into(),
        ref_id: Some(iid.to_string()),
        state: "expired".into(),
        cancelable: false,
        legs: vec![leg_state(LEGS[0], Side::Sell, "e-1", Decimal::TWO)],
        asked: None,
        why: None,
    }];
    let res = run(
        "5RH00000",
        &evs,
        &broker,
        &[leg_pos(LEGS[0], -2)],
        &expected_refs,
        "third",
        &BTreeMap::new(),
        &BTreeMap::new(),
        c1_now(),
    );
    let folded: Vec<EventKind> = std::iter::once(acked(iid, "o1"))
        .chain(res.synthetic_events.iter().map(|e| e.kind.clone()))
        .collect();
    let ratios = BTreeMap::from([(LEGS[0].to_string(), 1)]);
    let order = OrderLifecycle::fold(Decimal::from(5), &ratios, &folded, false);
    assert_eq!(order.state, OrderState::TerminalPartial, "{folded:?}");
    assert_eq!(order.terminal_claim, Some(TerminalState::Expired));
    assert_eq!(order.legs[LEGS[0]].filled_qty, Decimal::TWO);
}

/// The BYSTANDER exemption, and the reason case (a) tests the
/// venue's order STATE rather than merely "is one of ours".
///
/// A still-WORKING order with a venue partial the pass has not journaled yet is
/// NORMAL operation -- `FillPathSummary::working` documents a nonzero count as
/// expected mid-session, and the fill patch patches the fill once the order terminalizes.
/// Reachable from any fill landing while the order works and from the plain
/// orders-then-positions REST race; a closing-auction basket (many orders,
/// partials at the auction) is the worst case. It must not halt the source on
/// first occurrence.
#[test]
fn a_still_working_ours_order_with_an_unjournaled_partial_does_not_halt() {
    let iid = taji_brokerage::ids::mint("intent");
    let evs = vec![ev(1, acked(iid, "o1"))];
    let expected_refs = BTreeMap::from([(iid, Some(iid.to_string()))]);
    let broker = vec![OrderSnapshot {
        native_id: None,
        order_id: "o1".into(),
        ref_id: Some(iid.to_string()),
        state: "confirmed".into(), // still WORKING -- the only difference
        cancelable: true,
        legs: vec![leg_state(LEGS[0], Side::Sell, "exec-x", Decimal::ONE)],
        asked: None,
        why: None,
    }];
    let res = run(
        "5RH00000",
        &evs,
        &broker,
        &[leg_pos(LEGS[0], -1)],
        &expected_refs,
        "third",
        &BTreeMap::new(),
        &BTreeMap::new(),
        c1_now(),
    );
    assert!(
        !sighted(&res.findings)
            .values()
            .any(|v| v.0 == DiscrepancyKind::UnconfirmedQuantity),
        "a working order's un-journaled partial is the fill path doing its job, not a hole; got {:?}",
        res.findings
    );
}

/// Conjunct (i) -- an intent with NO terminal at all is `in_flight` and must not
/// halt anything, whatever the venue happens to hold at that instant. This is the
/// reconcile-races-the-actor interleaving: `IntentReceived` is journaled
/// microseconds before the POST, and reconcile reads the journal and the venue at
/// two different instants.
#[test]
fn an_in_flight_intent_racing_the_position_read_does_not_halt() {
    let intent = condor_intent(Decimal::ONE);
    let iid = intent.intent_id;
    let evs = vec![ev(1, EventKind::IntentReceived { intent })];
    let expected_refs = BTreeMap::from([(iid, None)]);
    let res = run(
        "5RH00000",
        &evs,
        &[],
        &condor_positions(),
        &expected_refs,
        "second",
        &condor_settlement_windows(),
        &BTreeMap::from([(iid, condor_resolution())]),
        c1_now(),
    );
    assert!(
        !sighted(&res.findings)
            .values()
            .any(|v| v.0 == DiscrepancyKind::UnconfirmedQuantity),
        "an intent reconcile has not yet failed to resolve must not halt; got {:?}",
        res.findings
    );
}

/// The NON-EXPIRING arms' bound. A lost FUTURES intent on a
/// `None`-ref venue -- a live pairing -- claims
/// its contract while the claim is fresh, and stops claiming it after the session
/// boundary following the lost declaration.
///
/// The bound exists because equity/futures positions never self-extinguish, so
/// conjunct (iii)'s physical bound has no analogue. Without it, a venue holding
/// that contract for ANY reason (including a human's position this intent never
/// touched) would be claimed forever and re-halt on every pass.
///
/// The futures arm is reachable: the seat's `contract` and the venue position key
/// are the same string (`MNQU26` both sides), so it needs a real bound.
#[test]
fn a_lost_futures_intent_claims_its_contract_only_until_the_session_boundary() {
    let iid = taji_brokerage::ids::mint("intent");
    let lost_at: jiff::Timestamp = "2026-07-06T18:00:00Z".parse().unwrap();
    let intent = OrderIntent {
        hedge_ref: None,
        intent_id: iid,
        account: "5RH00000".into(),
        source: OrderSource::Seat("beta".into()),
        ref_price: Decimal::new(20000, 0),
        ref_price_asof: lost_at,
        kind: OrderKind::Order {
            instrument: Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 9,
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(taji_brokerage::intent::Exec::Market),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        },
    };
    let evs = vec![
        Event {
            id: EventId(1),
            stream_id: "5RH00000".into(),
            ts: lost_at,
            committed_at: lost_at,
            kind: EventKind::IntentReceived { intent },
        },
        Event {
            id: EventId(2),
            stream_id: "5RH00000".into(),
            ts: lost_at,
            committed_at: lost_at,
            kind: reconciler_lost(iid),
        },
    ];
    let expected_refs = BTreeMap::from([(iid, None)]);
    // The venue position key IS the submitted contract string, both `MNQU26`.
    let positions = vec![leg_pos("MNQU26", 1)];
    let run_at = |now: &str| {
        run(
            "5RH00000",
            &evs,
            &[],
            &positions,
            &expected_refs,
            "second",
            &BTreeMap::new(),
            &BTreeMap::new(),
            now.parse().unwrap(),
        )
        .findings
    };

    // Same session, minutes later: the claim is fresh -> ours, and the venue's contract rides
    // out of scope once, marked unconfirmed.
    let fresh = run_at("2026-07-06T18:30:00Z");
    assert!(
        matches!(fresh.out_of_scope(), Some([p]) if p.unconfirmed && p.broker_qty == Decimal::ONE),
        "{fresh:?}"
    );
    assert_eq!(
        sighted(&fresh),
        BTreeMap::from([(
            "MNQU26".to_string(),
            (
                DiscrepancyKind::UnconfirmedQuantity,
                Decimal::ZERO,
                Decimal::ONE
            )
        )]),
        "a fresh lost futures claim must be ours"
    );

    // Past the next session open (2026-07-07 09:30 ET = 13:30Z): the ATTRIBUTION
    // has expired. The leg is reportable again; any halt already raised stays
    // latched (`halt.rs` has no runtime release), so this releases a claim, never
    // an alarm.
    // The released contract lands out of scope on a clean pass. The BOUND is what
    // this measures -- what must not happen is the claim surviving into a halt.
    assert!(
        matches!(
            &run_at("2026-07-07T14:00:00Z"),
            PassFindings::Compared { sightings, out_of_scope, .. }
                if sightings.is_empty() && matches!(out_of_scope.as_slice(), [p] if !p.unconfirmed && p.broker_qty == Decimal::ONE)
        ),
        "past the session boundary the claim must expire, or a human's position \
         becomes a permanent false halt"
    );
}

// ── One listing per pass ─────────────────────────────────────────────────────
//
// The caller lists `orders_since(UNIX_EPOCH)` once per pass and hands the rows
// to `reconcile_pass`, which reads them every pass.
// The position comparison is the complete journal fold against the absolute
// `positions` snapshot either way.

/// A `ReconcileOps` double that RECORDS every `orders_since` call and answers it
/// the way a SERVER-SIDE-FILTERING adapter does: each stored row carries the
/// venue instant it was opened at, and a row older than `since` is not returned.
/// `SimBroker` ignores `since` outright, so it cannot exercise a window at all.
struct WindowOps {
    /// `(row, the venue instant the row was opened at)`.
    orders: Vec<(OrderSnapshot, jiff::Timestamp)>,
    positions: Vec<InstrumentPosition>,
    /// `true` = the Sim posture (the adapter stakes the intent id and the
    /// venue echoes it, so Phase A can adopt); `false` = the no-ref
    /// posture (`expected_ref -> None`, nothing adoptable).
    echo_ref: bool,
    /// Every `since` this double was asked for, in call order.
    calls: Mutex<Vec<jiff::Timestamp>>,
}

impl WindowOps {
    fn new(positions: Vec<InstrumentPosition>) -> Self {
        Self {
            orders: Vec::new(),
            positions,
            echo_ref: true,
            calls: Mutex::new(Vec::new()),
        }
    }
    fn with_order(mut self, order: OrderSnapshot, opened_at: &str) -> Self {
        self.orders
            .push((order, opened_at.parse().expect("valid RFC3339 literal")));
        self
    }
    fn no_ref(mut self) -> Self {
        self.echo_ref = false;
        self
    }
    fn calls(&self) -> Vec<jiff::Timestamp> {
        self.calls.lock().unwrap().clone()
    }
}

impl ReconcileOps for WindowOps {
    fn broker_id(&self) -> &'static str {
        "sim"
    }
    fn expected_ref(&self, intent: &OrderIntent) -> Option<String> {
        self.echo_ref.then(|| intent.intent_id.to_string())
    }
    fn order_status(
        &self,
        _token: &str,
        _order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        Box::pin(async { Err(BrokerageError::Unsupported("unused in this test".into())) })
    }
    fn orders_since(
        &self,
        _token: &str,
        _account: &str,
        since: jiff::Timestamp,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>> {
        self.calls.lock().unwrap().push(since);
        let rows: Vec<OrderSnapshot> = self
            .orders
            .iter()
            .filter(|(_, opened_at)| *opened_at >= since)
            .map(|(row, _)| row.clone())
            .collect();
        Box::pin(async move { Ok(rows) })
    }
    fn positions(
        &self,
        _token: &str,
        _account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>>
    {
        let p = self.positions.clone();
        Box::pin(async move { Ok(p) })
    }
}

fn window_halt(journal: &Arc<MemJournal>) -> HaltController<MemJournal> {
    HaltController::new(
        journal.clone(),
        tempfile::tempdir().unwrap().keep(),
        Clock::Wall,
    )
}

/// A journal holding `kinds`, each stamped 14:30Z as `ev` stamps them.
async fn journal_of(kinds: Vec<EventKind>) -> Arc<MemJournal> {
    let journal = Arc::new(MemJournal::new());
    let ts: jiff::Timestamp = "2026-07-06T14:30:00Z".parse().unwrap();
    let rows: Vec<NewEvent> = kinds
        .into_iter()
        .map(|kind| NewEvent::new("5RH00000", ts, kind))
        .collect();
    journal.append_money(&rows).await.unwrap();
    journal
}

/// One `reconcile_pass` at `now` over `listing` and `ops`' positions, no resolver: its findings.
async fn reconciled_at(
    journal: &Arc<MemJournal>,
    ops: WindowOps,
    listing: &[OrderSnapshot],
    now: jiff::Timestamp,
) -> PassFindings {
    let view: Arc<dyn ReconcileOps> = Arc::new(ops);
    reconcile_pass(
        "5RH00000",
        journal,
        &view,
        listing,
        None,
        "tok",
        FillSource::BrokerWire,
        None,
        now,
        &window_halt(journal),
    )
    .await
    .unwrap()
    .findings
}

/// A settled book reads no order row: a pass is the journal fold plus the
/// positions snapshot, so a foreign row in the listing cannot reach a verdict.
#[tokio::test]
async fn a_settled_book_reads_no_order_row() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let iid = taji_brokerage::ids::mint("intent");
    let ts: jiff::Timestamp = "2026-07-06T14:30:00Z".parse().unwrap();
    journal
        .append_money(&[
            NewEvent::new(
                account,
                ts,
                EventKind::IntentReceived {
                    intent: equity_intent_qqq(iid),
                },
            ),
            NewEvent::new(
                account,
                ts,
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "sim".into(),
                    order_id: "o1".into(),
                },
            ),
            NewEvent::new(
                account,
                ts,
                EventKind::LegFilled {
                    intent_id: iid,
                    broker: "sim".into(),
                    order_id: "o1".into(),
                    instrument_id: "QQQ".into(),
                    side: Side::Buy,
                    price: Decimal::new(500, 0),
                    quantity: Decimal::ONE,
                    fee: None,
                    fee_in_kind: None,
                    execution_id: "exec-1".into(),
                    fill_source: FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                },
            ),
            NewEvent::new(
                account,
                ts,
                EventKind::OrderTerminated {
                    intent_id: iid,
                    order_id: "o1".into(),
                    state: TerminalState::Filled,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "sim".into(),
                    why: None,
                },
            ),
        ])
        .await
        .unwrap();
    let ops = Arc::new(WindowOps::new(vec![InstrumentPosition {
        instrument_id: "QQQ".into(),
        side_quantity: Decimal::ONE,
        avg_entry_price: None,
        current_price: None,
    }]));
    let view: Arc<dyn ReconcileOps> = ops.clone();
    let halt = window_halt(&journal);

    let listing = vec![OrderSnapshot {
        native_id: None,
        order_id: "foreign".into(),
        ref_id: None,
        state: "filled".into(),
        cancelable: false,
        legs: vec![leg_state("SPY", Side::Buy, "e-foreign", Decimal::ONE)],
        asked: None,
        why: None,
    }];

    let outcome = reconcile_pass(
        account,
        &journal,
        &view,
        &listing,
        None,
        "tok",
        FillSource::ReconcilerDiscovery,
        None,
        "2026-07-06T14:40:00Z".parse().unwrap(),
        &halt,
    )
    .await
    .unwrap();

    assert!(
        clean(&outcome.findings) && outcome.findings.out_of_scope() == Some(&[][..]),
        "the pass completes on the two snapshots alone: {outcome:?}"
    );
}

/// A pass reads the account's whole stream whatever its `now`: after the clock steps back, the
/// fill the faster clock stamped still explains the venue's position.
#[tokio::test]
async fn a_fill_stamped_after_the_passs_now_is_still_compared() {
    let iid = taji_brokerage::ids::mint("intent");
    let journal = journal_of(vec![
        EventKind::IntentReceived {
            intent: equity_intent_qqq(iid),
        },
        acked(iid, "o1"),
        EventKind::LegFilled {
            intent_id: iid,
            broker: "third".into(),
            order_id: "o1".into(),
            instrument_id: "QQQ".into(),
            side: Side::Buy,
            price: Decimal::new(500, 0),
            quantity: Decimal::ONE,
            fee: None,
            fee_in_kind: None,
            execution_id: "exec-1".into(),
            fill_source: FillSource::BrokerWire,
            role: None,
            tranche: None,
        },
        terminated(iid, TerminalState::Filled),
    ])
    .await;
    let stepped_back: jiff::Timestamp = "2026-07-06T14:29:00Z".parse().unwrap();
    let findings = reconciled_at(
        &journal,
        WindowOps::new(vec![leg_pos("QQQ", 1)]),
        &[],
        stepped_back,
    )
    .await;
    assert!(
        clean(&findings) && findings.out_of_scope() == Some(&[][..]),
        "{findings:?}"
    );
}

/// An IN-FLIGHT intent (no ack, no terminal): Phase A adopts the listed venue
/// order that echoes its ref.
#[tokio::test]
async fn an_in_flight_intent_is_adopted_from_the_listing() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let iid = taji_brokerage::ids::mint("intent");
    let ts: jiff::Timestamp = "2026-07-06T14:30:00Z".parse().unwrap();
    journal
        .append_money(&[NewEvent::new(
            account,
            ts,
            EventKind::IntentReceived {
                intent: equity_intent_qqq(iid),
            },
        )])
        .await
        .unwrap();
    let ops = Arc::new(WindowOps::new(Vec::new()).with_order(
        OrderSnapshot {
            native_id: None,
            order_id: "o-live".into(),
            ref_id: Some(iid.to_string()),
            state: "working".into(),
            cancelable: true,
            legs: vec![],
            asked: None,
            why: None,
        },
        "2026-07-06T14:30:00Z",
    ));
    let view: Arc<dyn ReconcileOps> = ops.clone();
    let halt = window_halt(&journal);

    let outcome = listed_pass(
        account,
        &journal,
        &view,
        None,
        "tok",
        "2026-07-06T14:40:00Z".parse().unwrap(),
        &halt,
    )
    .await
    .unwrap();

    assert_eq!(
        ops.calls(),
        vec![jiff::Timestamp::UNIX_EPOCH],
        "exactly one listing, from the epoch"
    );
    assert!(
        matches!(&outcome.findings, PassFindings::Compared { sightings, patches_applied, .. } if sightings.is_empty() && *patches_applied == 1),
        "Phase A must adopt the listed order: {outcome:?}"
    );
    let committed = journal.events_since(account, None).await.unwrap();
    assert!(
        committed.iter().any(|e| matches!(&e.kind,
            EventKind::OrderAcked { intent_id, order_id, .. }
                if *intent_id == iid && order_id == "o-live")),
        "the adoption is COMMITTED, not merely computed: {committed:?}"
    );
}

/// An ACKED order with no local terminal: the fill patch
/// discovers its fill from the listing and terminalizes it -- the one path that
/// books any fill.
#[tokio::test]
async fn an_acked_unterminated_order_is_patched_from_the_listing() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let iid = taji_brokerage::ids::mint("intent");
    let intent_ts: jiff::Timestamp = "2026-07-06T14:30:00Z".parse().unwrap();
    let ack_ts: jiff::Timestamp = "2026-07-06T14:31:00Z".parse().unwrap();
    journal
        .append_money(&[NewEvent::new(
            account,
            intent_ts,
            EventKind::IntentReceived {
                intent: equity_intent_qqq(iid),
            },
        )])
        .await
        .unwrap();
    journal
        .append_money(&[NewEvent::new(
            account,
            ack_ts,
            EventKind::OrderAcked {
                native_id: None,
                intent_id: iid,
                broker: "sim".into(),
                order_id: "o1".into(),
            },
        )])
        .await
        .unwrap();
    let ops = Arc::new(WindowOps::new(Vec::new()).with_order(
        OrderSnapshot {
            native_id: None,
            order_id: "o1".into(),
            ref_id: Some(iid.to_string()),
            state: "filled".into(),
            cancelable: false,
            legs: vec![LegState {
                instrument_id: "QQQ".into(),
                side: Side::Buy,
                executions: vec![Execution {
                    corrects: None,
                    price: Decimal::new(500, 0),
                    quantity: Decimal::ONE,
                    timestamp: "2026-07-06T14:35:00Z".into(),
                    execution_id: Some("exec-9".into()),
                    fee: None,
                    fee_in_kind: None,
                }],
                role: None,
                order_id: None,
                state: None,
                tranche: None,
                price: None,
                filled: None,
                limit: None,
            }],
            asked: None,
            why: None,
        },
        "2026-07-06T14:31:00Z",
    ));
    let view: Arc<dyn ReconcileOps> = ops.clone();
    let halt = window_halt(&journal);

    listed_pass(
        account,
        &journal,
        &view,
        None,
        "tok",
        "2026-07-06T14:40:00Z".parse().unwrap(),
        &halt,
    )
    .await
    .unwrap();

    assert_eq!(
        ops.calls(),
        vec![jiff::Timestamp::UNIX_EPOCH],
        "exactly one listing, from the epoch"
    );
    let committed = journal.events_since(account, None).await.unwrap();
    assert!(
        committed.iter().any(|e| matches!(&e.kind,
            EventKind::LegFilled { execution_id, fill_source: FillSource::ReconcilerDiscovery, .. }
                if execution_id == "exec-9")),
        "the fill patch must synthesize the discovered fill: {committed:?}"
    );
    assert!(
        committed.iter().any(|e| matches!(&e.kind,
            EventKind::OrderTerminated { order_id, terminal_source: TerminalSource::ReconcilerCorrection, .. }
                if order_id == "o1")),
        "and terminalize the order: {committed:?}"
    );
}

/// A RECONCILER-LOST intent is not adopted: Phase A skips a terminated
/// intent, and on the `None`-ref venue that produces that terminal no order row
/// could resolve it anyway. The class-2 intent arm names the venue's leg from
/// the journal alone.
#[tokio::test]
async fn a_reconciler_lost_intent_is_named_from_the_journal() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let iid = taji_brokerage::ids::mint("intent");
    let ts: jiff::Timestamp = "2026-07-06T14:30:00Z".parse().unwrap();
    journal
        .append_money(&[
            NewEvent::new(
                account,
                ts,
                EventKind::IntentReceived {
                    intent: equity_intent_qqq(iid),
                },
            ),
            NewEvent::new(
                account,
                ts,
                EventKind::OrderTerminated {
                    intent_id: iid,
                    order_id: iid.to_string(),
                    state: TerminalState::Unknown,
                    terminal_source: TerminalSource::ReconcilerLostIntent,
                    broker: "second".into(),
                    why: None,
                },
            ),
        ])
        .await
        .unwrap();
    let ops = Arc::new(
        WindowOps::new(vec![InstrumentPosition {
            instrument_id: "QQQ".into(),
            side_quantity: Decimal::ONE,
            avg_entry_price: None,
            current_price: None,
        }])
        .no_ref(),
    );
    let view: Arc<dyn ReconcileOps> = ops.clone();
    let halt = window_halt(&journal);

    let outcome = listed_pass(
        account,
        &journal,
        &view,
        None,
        "tok",
        "2026-07-06T14:31:00Z".parse().unwrap(),
        &halt,
    )
    .await
    .unwrap();

    assert_eq!(
        sighted(&outcome.findings),
        BTreeMap::from([(
            "QQQ".to_string(),
            (
                DiscrepancyKind::UnconfirmedQuantity,
                Decimal::ZERO,
                Decimal::ONE
            )
        )]),
        "the leg must still be named from the intent alone"
    );
}

/// A venue holding 25 stale rows from a prior deployment
/// and a wiped journal carrying one in-flight intent of today's. The listing
/// carries all 25 rows; none names anything of ours, so the only sighting is
/// our own unacked intent and nothing is filed foreign.
#[tokio::test]
async fn stale_history_in_the_listing_reaches_no_foreign_verdict() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let iid = taji_brokerage::ids::mint("intent");
    let ts: jiff::Timestamp = "2026-08-21T13:00:00Z".parse().unwrap();
    journal
        .append_money(&[NewEvent::new(
            account,
            ts,
            EventKind::IntentReceived {
                intent: equity_intent_qqq(iid),
            },
        )])
        .await
        .unwrap();
    let mut ops = WindowOps::new(Vec::new()).no_ref();
    for n in 0..25 {
        ops = ops.with_order(
            OrderSnapshot {
                native_id: None,
                order_id: format!("stale-{n}"),
                ref_id: None,
                state: "filled".into(),
                cancelable: false,
                legs: vec![],
                asked: None,
                why: None,
            },
            "2026-08-03T18:00:00Z",
        );
    }
    let ops = Arc::new(ops);
    let view: Arc<dyn ReconcileOps> = ops.clone();
    let halt = window_halt(&journal);

    let outcome = listed_pass(
        account,
        &journal,
        &view,
        None,
        "tok",
        "2026-08-21T13:05:00Z".parse().unwrap(),
        &halt,
    )
    .await
    .unwrap();

    assert_eq!(
        ops.calls(),
        vec![jiff::Timestamp::UNIX_EPOCH],
        "one listing, from the epoch"
    );
    // The one sighting is our own unacked intent, which no row answers (Phase A).
    assert_eq!(
        order_missing(&outcome.findings),
        vec![("QQQ".to_string(), vec![iid])],
        "{outcome:?}"
    );
    assert!(
        sighted(&outcome.findings).len() == 1 && outcome.findings.out_of_scope() == Some(&[][..]),
        "no stale row is filed foreign: {outcome:?}"
    );
}

// ── The conflict matrix, row by row ──────────────────────────────────────────
//
// One case per row of the matrix,
// driven through the same `run()` with one axis moving at a time: what the
// journal says we hold (`db`), when we last touched it, and what the venue
// holds (`bk`). Table-driven so a row cannot be quietly dropped -- adding a
// class to the outcome enum without adding a row here leaves the new class
// unpinned, and CHANGING a row's class fails on the label, not on a
// `matches!` that would still pass for the wrong variant.

/// A `LegFilled` with an explicit side and timestamp -- the matrix needs both
/// axes, and `fill()` fixes the side at `Sell`.
fn matrix_fill(instrument_id: &str, execution_id: &str, side: Side, qty: i64) -> EventKind {
    EventKind::LegFilled {
        intent_id: taji_brokerage::ids::mint("intent"),
        broker: "third".into(),
        order_id: "o-matrix".into(),
        instrument_id: instrument_id.into(),
        side,
        price: Decimal::new(20, 2),
        quantity: Decimal::new(qty, 0),
        fee: None,
        fee_in_kind: None,
        execution_id: execution_id.into(),
        fill_source: FillSource::BrokerWire,
        role: None,
        tranche: None,
    }
}

fn ev_at(id: i64, ts: &str, kind: EventKind) -> Event {
    Event {
        id: EventId(id),
        stream_id: "5RH00000".into(),
        ts: ts.parse().unwrap(),
        committed_at: ts.parse().unwrap(),
        kind,
    }
}

/// The outcome as a STRING, leg ids and all. A label rather than a variant
/// check so a row that lands on the right variant with the wrong legs still
/// fails, and so the failure message says which row and what it got. `?` marks
/// an unconfirmed out-of-scope leg.
fn matrix_label(findings: &PassFindings) -> String {
    let (sightings, out_of_scope) = match findings {
        PassFindings::Reserved { per_leg, .. } => {
            return format!(
                "reserved[{}]",
                per_leg
                    .iter()
                    .map(|(k, (ours, bk))| format!("{k}={ours}/{bk}"))
                    .collect::<Vec<_>>()
                    .join(",")
            );
        }
        PassFindings::Compared {
            sightings,
            out_of_scope,
            ..
        } => (sightings, out_of_scope),
    };
    let mut parts: Vec<String> = sightings
        .iter()
        .map(|(d, _)| format!("{:?}[{}={}/{}]", d.kind, d.instrument, d.expected, d.actual))
        .collect();
    if !out_of_scope.is_empty() {
        parts.push(format!(
            "out-of-scope[{}]",
            out_of_scope
                .iter()
                .map(|p| {
                    let doubt = if p.unconfirmed { "?" } else { "" };
                    format!("{}={}{doubt}", p.instrument_id, p.broker_qty)
                })
                .collect::<Vec<_>>()
                .join(",")
        ));
    }
    if parts.is_empty() {
        "clean".to_string()
    } else {
        parts.join(" ")
    }
}

#[test]
fn the_conflict_matrix_classifies_row_by_row() {
    // 2026-07-06 is a Monday NYSE session; its open is 13:30Z, so an event at
    // 14:30Z on that date is SAME-SESSION and one on 2026-07-02 is stale. `now`
    // sits inside the session so the anchor is today's open, not Friday's.
    let now: jiff::Timestamp = "2026-07-06T18:00:00Z".parse().unwrap();
    let today = "2026-07-06T14:30:00Z";
    let stale = "2026-07-02T14:30:00Z";
    let ours_order_iid = taji_brokerage::ids::mint("intent");
    // Row 4b's clock. CME equity-index futures open their trade date at 18:00 ET
    // on the PREVIOUS day, so 20:00 ET Monday (2026-07-07T00:00Z) and 10:00 ET
    // Tuesday (2026-07-07T14:00Z) are the SAME session -- the case the equities
    // anchor read as two.
    let overnight = "2026-07-07T00:00:00Z";
    let morning_after: jiff::Timestamp = "2026-07-07T14:00:00Z".parse().unwrap();
    // Row 4d's activity: the CME open ITSELF, to the second. 18:00 ET Monday is
    // 22:00Z in July (EDT), which is exactly `session_open_utc(2026-07-07)`
    // (13:30Z) minus `CME_SESSION_LEAD`.
    let at_the_globex_open = "2026-07-06T22:00:00Z";
    // Row 4c's clock and activity: 15:00 ET Monday, asked at 08:00 ET Tuesday --
    // the EQUITIES pre-market, where the previous equities session is still the
    // most recent one and its bookkeeping must still be compared.
    let yesterday_afternoon = "2026-07-06T19:00:00Z";
    let premarket: jiff::Timestamp = "2026-07-07T12:00:00Z".parse().unwrap();

    struct Row {
        row: &'static str,
        events: Vec<Event>,
        orders: Vec<OrderSnapshot>,
        positions: Vec<InstrumentPosition>,
        /// Per row, because the session clause is a function of `now` and the
        /// futures row below is the one case that only reads correctly at an
        /// instant on the OTHER side of the equities open.
        at: jiff::Timestamp,
        want: String,
    }

    let rows = vec![
        Row {
            row: "1: db != 0, bk == db -> clean",
            events: vec![ev_at(1, today, matrix_fill("QQQ", "x1", Side::Sell, 1))],
            orders: vec![],
            positions: vec![leg_pos("QQQ", -1)],
            at: now,
            want: "clean".to_string(),
        },
        Row {
            row: "2: db != 0, bk == 0 -> external flatten",
            events: vec![ev_at(1, today, matrix_fill("QQQ", "x1", Side::Sell, 1))],
            orders: vec![],
            positions: vec![],
            at: now,
            want: "PositionMissing[QQQ=-1/0]".to_string(),
        },
        Row {
            row: "3: db != 0, bk != 0 and != db -> quantity conflict",
            events: vec![ev_at(1, today, matrix_fill("QQQ", "x1", Side::Sell, 1))],
            orders: vec![],
            positions: vec![leg_pos("QQQ", -2)],
            at: now,
            want: "QuantityExcess[QQQ=-1/-2]".to_string(),
        },
        Row {
            // The same-session contradiction window. We traded it flat TODAY and
            // the venue says we hold 3: our own bookkeeping is impeached, so this
            // fails closed even though the net is zero.
            row: "4: db == 0 but ACTIVE this session, bk != 0 -> quantity conflict",
            events: vec![
                ev_at(1, today, matrix_fill("QQQ", "x1", Side::Buy, 1)),
                ev_at(2, today, matrix_fill("QQQ", "x2", Side::Sell, 1)),
            ],
            orders: vec![],
            positions: vec![leg_pos("QQQ", 3)],
            at: now,
            want: "QuantityExcess[QQQ=0/3]".to_string(),
        },
        Row {
            // Arm (a) of the naming trichotomy: our acked order, no local
            // terminal, venue DONE with it, and the snapshot names NO execution
            // to patch. Named -> an `UnconfirmedQuantity` sighting, whose
            // confirmation halts the Source. The snapshot's legs are execution-less
            // because a terminal snapshot that CARRIES its execution reconciles
            // clean, so the unquantifiable case is the one this row has to spell.
            row: "5: db has no record, bk != 0, NAMED by an open item of ours",
            events: vec![ev_at(1, today, acked(ours_order_iid, "o1"))],
            orders: vec![OrderSnapshot {
                native_id: None,
                order_id: "o1".into(),
                ref_id: Some(ours_order_iid.to_string()),
                state: "cancelled".into(),
                cancelable: false,
                legs: vec![leg_state_no_execs("QQQ", Side::Buy)],
                asked: None,
                why: None,
            }],
            positions: vec![leg_pos("QQQ", 3)],
            at: now,
            want: "UnconfirmedQuantity[QQQ=0/3] out-of-scope[QQQ=3?]".to_string(),
        },
        Row {
            // ROW 4, FUTURES SPELLING. Identical shape, on the calendar that
            // makes the equities anchor wrong: the fills are 20:00 ET Monday, we
            // are asking at 10:00 ET Tuesday, and those are ONE CME trade date.
            // Under an NYSE anchor (most recent NYSE open <= now)
            // this would read as `out-of-scope[MNQZ26=2]` at 10:00 ET and
            // `irreconcilable` at 08:00 ET on the same inputs -- the
            // discontinuity `an_overnight_futures_conflict_reads_the_same_on_
            // both_sides_of_the_equities_open` pins.
            row: "4b: db == 0 but ACTIVE this CME session, asked after the equities open",
            events: vec![
                ev_at(1, overnight, matrix_fill("MNQZ26", "n1", Side::Buy, 2)),
                ev_at(2, overnight, matrix_fill("MNQZ26", "n2", Side::Sell, 2)),
            ],
            orders: vec![],
            positions: vec![leg_pos("MNQZ26", 2)],
            at: morning_after,
            want: "QuantityExcess[MNQZ26=0/2]".to_string(),
        },
        Row {
            // ROW 4, AT THE SESSION BOUNDARY ITSELF -- and the reason it exists is
            // the CONSTANT, not the classification.
            //
            // Rows 4b/4c and `an_overnight_futures_conflict_...` constrain
            // `CME_SESSION_LEAD` only from BELOW, and loosely: 4b's fills sit at
            // 20:00 ET Monday, which is `09:30 ET Tuesday - 13h30m`, so every one
            // of those tests passes for any lead >= 13h30m. The true value is
            // 15h30m, which leaves a two-hour band in which the constant is WRONG
            // and the suite is green: it resolves
            // to real code that reads plausibly and is off by an amount no test
            // can see. The band is not academic. A lead inside it shuts the
            // impeachment window on the first ninety minutes after the Globex
            // reopen -- the 18:00-19:30 ET slice at the FRONT of the CME session,
            // the same defect 4b fixes, one notch smaller.
            //
            // Putting the fill AT the open pins the lead from below at the exact
            // value: any shortening moves the anchor past 22:00Z and this row
            // flips to out-of-scope. (It also pins the comparison as INCLUSIVE --
            // a fill at the instant the session opens belongs to that session --
            // so a `>` in place of the `>=` fails here too.)
            //
            // NO UPPER BOUND IS PINNED, DELIBERATELY. Doing so would need a fill
            // just BEFORE 18:00 ET asserted OUT, and 17:00-18:00 ET is the CME
            // daily maintenance halt: no such fill exists, so that assertion
            // would pin a state the venue cannot produce. A too-LARGE lead is the
            // fail-closed direction anyway -- it compares more, never less. The
            // symmetric test is not an improvement; do not add it.
            row: "4d: db == 0, traded AT the CME open to the second, asked after the equities open",
            events: vec![
                ev_at(
                    1,
                    at_the_globex_open,
                    matrix_fill("MNQZ26", "g1", Side::Buy, 2),
                ),
                ev_at(
                    2,
                    at_the_globex_open,
                    matrix_fill("MNQZ26", "g2", Side::Sell, 2),
                ),
            ],
            orders: vec![],
            positions: vec![leg_pos("MNQZ26", 2)],
            at: morning_after,
            want: "QuantityExcess[MNQZ26=0/2]".to_string(),
        },
        Row {
            // ROW 4, EQUITIES PRE-MARKET. The other side of the same anchor: at
            // 08:00 ET the last equities session is YESTERDAY's, so yesterday
            // afternoon's flat-net trading is still this seat's most recent claim
            // and a venue position in it still impeaches our bookkeeping. This
            // row is what stops the futures fix from being applied as a
            // REPLACEMENT of the equities anchor rather than a widening of it:
            // an anchor of 18:00 ET Monday alone would file this clean.
            row: "4c: db == 0 but ACTIVE last equities session, asked pre-market",
            events: vec![
                ev_at(
                    1,
                    yesterday_afternoon,
                    matrix_fill("QQQ", "p1", Side::Buy, 1),
                ),
                ev_at(
                    2,
                    yesterday_afternoon,
                    matrix_fill("QQQ", "p2", Side::Sell, 1),
                ),
            ],
            orders: vec![],
            positions: vec![leg_pos("QQQ", 3)],
            at: premarket,
            want: "QuantityExcess[QQQ=0/3]".to_string(),
        },
        Row {
            // The pair partner of row 4: IDENTICAL venue position, identical
            // zero net, and the ONLY difference is that our activity is from a
            // previous session. The claim has expired, so the question stops
            // being "what quantity" and becomes "whose position", and nothing
            // names it.
            row: "6: db == 0 and NOT active, bk != 0, named by nothing -> out of scope",
            events: vec![
                ev_at(1, stale, matrix_fill("QQQ", "x1", Side::Buy, 1)),
                ev_at(2, stale, matrix_fill("QQQ", "x2", Side::Sell, 1)),
            ],
            orders: vec![],
            positions: vec![leg_pos("QQQ", 3)],
            at: now,
            want: "out-of-scope[QQQ=3]".to_string(),
        },
    ];

    for Row {
        row,
        events,
        orders,
        positions,
        at,
        want,
    } in rows
    {
        let refs = if events
            .iter()
            .any(|e| matches!(e.kind, EventKind::OrderAcked { .. }))
        {
            BTreeMap::from([(ours_order_iid, Some(ours_order_iid.to_string()))])
        } else {
            expected_refs_from(&events)
        };
        let res = run(
            "5RH00000",
            &events,
            &orders,
            &positions,
            &refs,
            "third",
            &BTreeMap::new(),
            &BTreeMap::new(),
            at,
        );
        assert_eq!(
            matrix_label(&res.findings),
            want,
            "matrix row {row}: {:?}",
            res.findings
        );
    }
}

/// THE DISCONTINUITY PIN. Identical inputs, two `now` values 2h apart that
/// straddle 09:30 ET, on a date whose CME trade date began at 18:00 ET the
/// previous day. The classification must not change, because nothing about the
/// account changed -- only the clock.
///
/// # Why this test exists
///
/// The compare set's second clause ("we traded it this session") is what makes
/// a same-session contradiction fail closed: the venue holding what our own
/// journal says we flattened impeaches OUR bookkeeping, so it halts even though
/// the net is zero. Deriving that session from
/// `taji_brokerage::calendar::session_open_utc`, which is US EQUITIES RTH -- 09:30 ET,
/// would apply to every account (`run()` takes no calendar), including a CME
/// equity-index futures account.
///
/// CME equity-index futures trade Sun 18:00 -> Fri 17:00 ET, so the trade date
/// this pass is inside began at 18:00 ET YESTERDAY. Under the equities anchor
/// the window would not merely run short -- it would close DISCONTINUOUSLY at 09:30
/// ET, so the same unreconciled overnight state would halt at 08:00 and read clean
/// at 09:35. A window that shuts mid-morning on a live position is worse than a
/// uniformly narrow one, and it shuts exactly the impeachment window the clause
/// exists for.
///
/// Measured evidence for the 18:00 ET boundary: overnight
/// bars stop at the RTH open and "did not resume until the 18:00 ET Globex
/// reopen".
#[test]
fn an_overnight_futures_conflict_reads_the_same_on_both_sides_of_the_equities_open() {
    // 2026-07-06 is a Monday NYSE session and 2026-07-07 a Tuesday one. The
    // fills are 20:00 ET Monday = the CME trade date that opened 18:00 ET
    // Monday and runs to 17:00 ET Tuesday.
    let events = vec![
        ev_at(
            1,
            "2026-07-07T00:00:00Z",
            matrix_fill("MNQZ26", "n1", Side::Buy, 2),
        ),
        ev_at(
            2,
            "2026-07-07T00:00:00Z",
            matrix_fill("MNQZ26", "n2", Side::Sell, 2),
        ),
    ];
    let positions = vec![leg_pos("MNQZ26", 2)];

    let label_at = |now: &str| {
        let res = run(
            "SIM7654321F",
            &events,
            &[],
            &positions,
            &expected_refs_from(&events),
            "second",
            &BTreeMap::new(),
            &BTreeMap::new(),
            now.parse().unwrap(),
        );
        matrix_label(&res.findings)
    };

    // 08:00 ET and 10:00 ET on the Tuesday -- one CME session, one account
    // state, two clock reads.
    let before_equities_open = label_at("2026-07-07T12:00:00Z");
    let after_equities_open = label_at("2026-07-07T14:00:00Z");
    assert_eq!(
        before_equities_open, after_equities_open,
        "the same overnight state must classify the same at 08:00 ET and 10:00 ET --          crossing the EQUITIES open is not a new session for a CME instrument"
    );
    assert_eq!(
        after_equities_open, "QuantityExcess[MNQZ26=0/2]",
        "and it must be the FAIL-CLOSED answer on both sides: we traded MNQZ26 flat this          CME session and the venue says we hold 2, which impeaches our own bookkeeping"
    );
}

#[test]
fn a_position_missing_sighting_still_carries_the_out_of_scope_set() {
    let iid = taji_brokerage::ids::mint("intent");
    let evs = vec![
        ev(1, acked(iid, "o1")),
        ev(2, fill(iid, "MNQZ26", "e1", Decimal::new(2, 0))), // we hold -2
        ev(3, terminated(iid, TerminalState::Filled)),
    ];
    let res = run(
        "5RH00000",
        &evs,
        &[],
        &[leg_pos("ESZ6", -1)], // flat on ours; a contract we never traded is present
        &expected_refs_from(&evs),
        "third",
        &BTreeMap::new(),
        &BTreeMap::new(),
        "2026-07-06T14:40:00Z".parse().unwrap(),
    );
    assert_eq!(
        sighted(&res.findings),
        BTreeMap::from([(
            "MNQZ26".to_string(),
            (
                DiscrepancyKind::PositionMissing,
                Decimal::new(-2, 0),
                Decimal::ZERO
            )
        )])
    );
    assert_eq!(
        res.findings.out_of_scope(),
        Some(
            &[OutOfScopePosition {
                instrument_id: "ESZ6".to_string(),
                broker_qty: Decimal::new(-1, 0),
                avg_entry_price: None,
                current_price: None,
                unconfirmed: false,
            }][..]
        )
    );
}

// ── a discrepancy is a journaled break, confirmed by a later identical sighting ──

/// The account's discrepancy lifecycle rows, in journal order.
fn lifecycle(evs: &[Event]) -> Vec<EventKind> {
    evs.iter()
        .map(|e| e.kind.clone())
        .filter(|k| {
            matches!(
                k,
                EventKind::DiscrepancyOpened { .. }
                    | EventKind::DiscrepancySighted { .. }
                    | EventKind::DiscrepancyConfirmed { .. }
                    | EventKind::DiscrepancyOverdue { .. }
                    | EventKind::DiscrepancyResolved { .. }
            )
        })
        .collect()
}

/// A moving account, scripted: a held long of 26 and a working
/// sell of 26, read by four passes whose ORDERS and POSITIONS snapshots
/// straddle the fill. Pass 1 reads the orders before the venue's partial and
/// the positions after it; pass 2 reads a working partial against a position
/// the fill already closed. Pass 1 opens a break, pass 2 sights it changed, and
/// neither may halt or write to the ledger. The remaining passes converge from
/// the venue's own cumulative and resolve it.
///
/// A pass that verdicts each snapshot instead reads `Irreconcilable`, `HumanFlatten`,
/// `Reconciled`, `HumanFlatten` -- one halt and two synthesized
/// `PositionAdjusted` rows against a book that was correct the whole time.
struct FillBurstOps {
    pass: Arc<std::sync::atomic::AtomicU32>,
    sell_iid: uuid::Uuid,
}

impl FillBurstOps {
    fn sell_order(&self, state: &str, executed: Option<Decimal>) -> OrderSnapshot {
        OrderSnapshot {
            native_id: None,
            order_id: "o-sell".into(),
            ref_id: Some(self.sell_iid.to_string()),
            state: state.into(),
            cancelable: state == "partially_filled" || state == "accepted",
            legs: vec![LegState {
                instrument_id: "VLO".into(),
                side: Side::Sell,
                // A cumulative venue mints ONE execution per order: the id is the order id
                // and the quantity is the cumulative `filled_qty`.
                executions: executed
                    .map(|q| {
                        vec![Execution {
                            corrects: None,
                            price: Decimal::new(13000, 2),
                            quantity: q,
                            timestamp: "2026-07-06T14:31:00Z".into(),
                            execution_id: Some("o-sell".into()),
                            fee: None,
                            fee_in_kind: None,
                        }]
                    })
                    .unwrap_or_default(),
                role: None,
                order_id: None,
                state: None,
                tranche: None,
                price: None,
                filled: None,
                limit: None,
            }],
            asked: None,
            why: None,
        }
    }
}

impl ReconcileOps for FillBurstOps {
    fn broker_id(&self) -> &'static str {
        "sim"
    }
    fn expected_ref(&self, intent: &OrderIntent) -> Option<String> {
        Some(intent.intent_id.to_string())
    }
    fn order_status(
        &self,
        _token: &str,
        _order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        Box::pin(async { Err(BrokerageError::Unsupported("unused in this test".into())) })
    }
    fn orders_since(
        &self,
        _token: &str,
        _account: &str,
        _since: jiff::Timestamp,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>> {
        Box::pin(async move {
            Ok(match self.pass.load(std::sync::atomic::Ordering::Relaxed) {
                // Read BEFORE the venue's partial: nothing executed yet.
                1 => vec![self.sell_order("accepted", None)],
                2 => vec![self.sell_order("partially_filled", Some(Decimal::new(25, 0)))],
                _ => vec![self.sell_order("filled", Some(Decimal::new(26, 0)))],
            })
        })
    }
    fn positions(
        &self,
        _token: &str,
        _account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>>
    {
        Box::pin(async move {
            // Read AFTER the partial on pass 1, after the completion from pass 2.
            Ok(match self.pass.load(std::sync::atomic::Ordering::Relaxed) {
                1 => vec![leg_pos("VLO", 1)],
                _ => vec![],
            })
        })
    }
}

fn vlo_intent(iid: uuid::Uuid, side: Side) -> OrderIntent {
    OrderIntent {
        hedge_ref: None,
        intent_id: iid,
        account: "5RH00000".into(),
        source: OrderSource::Seat("alpha".into()),
        ref_price: Decimal::new(130, 0),
        ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
        kind: OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "VLO".into(),
            },
            side,
            qty: Decimal::new(26, 0),
            entry: Some(Exec::Moc),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        },
    }
}

#[tokio::test]
async fn a_fill_burst_never_halts_and_never_writes_an_adjustment() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let buy_iid = taji_brokerage::ids::mint("intent");
    let sell_iid = taji_brokerage::ids::mint("intent");
    let ts: jiff::Timestamp = "2026-07-06T14:30:00Z".parse().unwrap();
    journal
        .append_money(&[
            NewEvent::new(
                account,
                ts,
                EventKind::IntentReceived {
                    intent: vlo_intent(buy_iid, Side::Buy),
                },
            ),
            NewEvent::new(account, ts, acked(buy_iid, "o-open")),
            NewEvent::new(
                account,
                ts,
                EventKind::LegFilled {
                    intent_id: buy_iid,
                    broker: "sim".into(),
                    order_id: "o-open".into(),
                    instrument_id: "VLO".into(),
                    side: Side::Buy,
                    price: Decimal::new(12900, 2),
                    quantity: Decimal::new(26, 0),
                    fee: None,
                    fee_in_kind: None,
                    execution_id: "e-open".into(),
                    fill_source: FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                },
            ),
            NewEvent::new(
                account,
                ts,
                EventKind::OrderTerminated {
                    intent_id: buy_iid,
                    order_id: "o-open".into(),
                    state: TerminalState::Filled,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "sim".into(),
                    why: None,
                },
            ),
            NewEvent::new(
                account,
                ts,
                EventKind::IntentReceived {
                    intent: vlo_intent(sell_iid, Side::Sell),
                },
            ),
            NewEvent::new(account, ts, acked(sell_iid, "o-sell")),
        ])
        .await
        .unwrap();

    let pass = Arc::new(std::sync::atomic::AtomicU32::new(0));
    let ops: Arc<dyn ReconcileOps> = Arc::new(FillBurstOps {
        pass: pass.clone(),
        sell_iid,
    });
    let halt = race_halt(&journal);
    let base: jiff::Timestamp = "2026-07-06T14:40:00Z".parse().unwrap();

    for p in 1..=4u32 {
        pass.store(p, std::sync::atomic::Ordering::Relaxed);
        // One driver poll apart.
        let now = base + jiff::SignedDuration::from_secs(5 * i64::from(p));
        let r = listed_pass(account, &journal, &ops, None, "tok", now, &halt)
            .await
            .unwrap();
        assert!(r.sum_breaches.is_empty(), "pass {p}: {:?}", r.sum_breaches);
    }

    let evs = journal.events_since(account, None).await.unwrap();
    match lifecycle(&evs).as_slice() {
        [
            EventKind::DiscrepancyOpened { discrepancy: o, .. },
            EventKind::DiscrepancySighted {
                discrepancy: s,
                n: 1,
                ..
            },
            EventKind::DiscrepancyResolved {
                break_id,
                resolution: Resolution::Converged,
                ..
            },
        ] => {
            assert_eq!(
                (o.kind, o.expected, o.actual),
                (
                    DiscrepancyKind::QuantityShort,
                    Decimal::new(26, 0),
                    Decimal::ONE
                )
            );
            // ours 26 + credit -25 (the venue's partial, not yet journaled).
            assert_eq!(
                (s.kind, s.expected, s.actual),
                (
                    DiscrepancyKind::PositionMissing,
                    Decimal::ONE,
                    Decimal::ZERO
                )
            );
            assert!(
                s.break_id == o.break_id && *break_id == o.break_id,
                "one break"
            );
        }
        other => {
            panic!("every verdict is a sighting on a moving account; got {other:?}")
        }
    }
    assert!(
        !evs.iter()
            .any(|e| matches!(e.kind, EventKind::PositionAdjusted { .. })),
        "no adjustment may be synthesized for a book that was never wrong: {evs:?}"
    );
    assert!(
        journal
            .events_since(stadium::halt::HALT_STREAM, None)
            .await
            .unwrap()
            .is_empty(),
        "nothing halts"
    );
    assert!(halts(&journal).await.is_empty(), "nothing halts");
    let sells: Vec<_> = evs
        .iter()
        .filter(|e| matches!(&e.kind, EventKind::LegFilled { side, .. } if *side == Side::Sell))
        .collect();
    let sold: Vec<(&str, Decimal)> = sells
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::LegFilled {
                execution_id,
                quantity,
                ..
            } => Some((execution_id.as_str(), *quantity)),
            _ => None,
        })
        .collect();
    assert_eq!(
        sold,
        vec![("o-sell", Decimal::new(25, 0)), ("o-sell@26", Decimal::ONE)],
        "the working partial on pass 2, then only the remainder"
    );
    assert_eq!(
        Projections::from_events(&evs).position(
            account,
            &taji_brokerage::intent::Instrument::Equity {
                symbol: "VLO".into()
            }
        ),
        Decimal::ZERO,
        "the ledger converges flat from the real fill alone"
    );
}

/// A `WindowOps` venue holding `positions`: every pass below builds its own.
fn venue(positions: Vec<InstrumentPosition>) -> Arc<dyn ReconcileOps> {
    Arc::new(WindowOps::new(positions))
}

/// A journal holding a fully terminal sell of 2 MNQZ26: we hold -2.
async fn short_two_mnq(account: &str) -> Arc<MemJournal> {
    let journal = Arc::new(MemJournal::new());
    let iid = taji_brokerage::ids::mint("intent");
    let ts: jiff::Timestamp = "2026-07-06T14:30:00Z".parse().unwrap();
    journal
        .append_money(&[
            NewEvent::new(account, ts, acked(iid, "o1")),
            NewEvent::new(account, ts, fill(iid, "MNQZ26", "e1", Decimal::new(2, 0))),
            NewEvent::new(account, ts, terminated(iid, TerminalState::Filled)),
        ])
        .await
        .unwrap();
    journal
}

fn pass_at(k: i64) -> jiff::Timestamp {
    "2026-07-06T14:40:00Z".parse::<jiff::Timestamp>().unwrap()
        + jiff::SignedDuration::from_secs(5 * k)
}

/// The verdicts a real gap still reaches, and the exact shape of the delay. A
/// held leg the venue does not hold: the first pass opens a break and halts
/// nothing; the SAME sighting on the next pass confirms it with the venue's
/// rule, and writes no `PositionAdjusted`. A confirmed break is re-confirmed
/// idempotently until the venue agrees, then resolved. A quantity mismatch
/// takes the same two passes. A sighting that differs in one field is a new
/// sighting, because a moving account is exactly what must not be confirmed.
#[tokio::test]
async fn a_true_positive_is_delayed_by_one_pass_and_never_lost() {
    let account = "5RH00000";

    // (a) venue flat on a leg we hold.
    let journal = short_two_mnq(account).await;
    let halt = window_halt(&journal);
    let r1 = listed_pass(
        account,
        &journal,
        &venue(vec![]),
        None,
        "tok",
        pass_at(1),
        &halt,
    )
    .await
    .unwrap();
    let [
        Transition::Opened {
            discrepancy: opened,
            ..
        },
    ] = r1.transitions.as_slice()
    else {
        panic!("the first sighting opens a break: {r1:?}");
    };
    assert_eq!(
        (opened.kind, opened.expected, opened.actual),
        (
            DiscrepancyKind::PositionMissing,
            Decimal::new(-2, 0),
            Decimal::ZERO
        )
    );
    assert_eq!(r1.open_after(), 1);
    let confirmed = |r: &stadium::reconcile::PassReport| {
        matches!(r.transitions.as_slice(), [Transition::Confirmed { discrepancy, applied: Action::Halt, .. }]
            if discrepancy.break_id == opened.break_id)
    };
    let r2 = listed_pass(
        account,
        &journal,
        &venue(vec![]),
        None,
        "tok",
        pass_at(2),
        &halt,
    )
    .await
    .unwrap();
    assert!(confirmed(&r2), "{r2:?}");
    assert_eq!(r2.open_after(), 0, "a confirmed break is no longer pending");
    let rows = journal.events_since(account, None).await.unwrap();
    assert!(
        !rows
            .iter()
            .any(|e| matches!(e.kind, EventKind::PositionAdjusted { .. })),
        "a confirmation writes nothing to the ledger"
    );
    let r3 = listed_pass(
        account,
        &journal,
        &venue(vec![]),
        None,
        "tok",
        pass_at(3),
        &halt,
    )
    .await
    .unwrap();
    assert!(
        r3.transitions.is_empty() && matches!(r3.open["MNQZ26"].confirmed, Some((Action::Halt, _))),
        "confirmed once, and still an open Halt while it persists: {r3:?}"
    );
    assert_eq!(
        journal.events_since(account, None).await.unwrap().len(),
        rows.len(),
        "nothing more is written"
    );
    let r4 = listed_pass(
        account,
        &journal,
        &venue(vec![leg_pos("MNQZ26", -2)]),
        None,
        "tok",
        pass_at(4),
        &halt,
    )
    .await
    .unwrap();
    assert!(
        matches!(r4.transitions.as_slice(), [Transition::Resolved { break_id, resolution: Resolution::Converged, .. }]
            if *break_id == opened.break_id),
        "{r4:?}"
    );

    // (b) a quantity mismatch takes the same two passes.
    let journal = short_two_mnq(account).await;
    let halt = window_halt(&journal);
    let short = || venue(vec![leg_pos("MNQZ26", -1)]);
    let r1 = listed_pass(account, &journal, &short(), None, "tok", pass_at(1), &halt)
        .await
        .unwrap();
    assert!(
        matches!(r1.transitions.as_slice(), [Transition::Opened { discrepancy, .. }]
            if discrepancy.kind == DiscrepancyKind::QuantityShort),
        "{r1:?}"
    );
    let r2 = listed_pass(account, &journal, &short(), None, "tok", pass_at(2), &halt)
        .await
        .unwrap();
    assert!(
        matches!(r2.transitions.as_slice(), [Transition::Confirmed { discrepancy, applied: Action::Halt, .. }]
            if (discrepancy.kind, discrepancy.expected, discrepancy.actual)
                == (DiscrepancyKind::QuantityShort, Decimal::new(-2, 0), Decimal::NEGATIVE_ONE)),
        "{r2:?}"
    );

    // (c) one field differing (the venue quantity) is a sighting, not a confirmation.
    let journal = short_two_mnq(account).await;
    let halt = window_halt(&journal);
    listed_pass(
        account,
        &journal,
        &venue(vec![leg_pos("MNQZ26", -3)]),
        None,
        "tok",
        pass_at(1),
        &halt,
    )
    .await
    .unwrap();
    let r2 = listed_pass(
        account,
        &journal,
        &venue(vec![leg_pos("MNQZ26", -4)]),
        None,
        "tok",
        pass_at(2),
        &halt,
    )
    .await
    .unwrap();
    assert!(
        matches!(r2.transitions.as_slice(), [Transition::Sighted { discrepancy, n: 1, .. }]
            if discrepancy.actual == Decimal::new(-4, 0)),
        "{r2:?}"
    );
    assert_eq!(r2.open_after(), 1);
}

/// The break is in the journal, not in a process: a pass with nothing carried in
/// memory -- a fresh halt controller, as after a restart -- confirms a break an
/// earlier process opened.
#[tokio::test]
async fn a_break_opened_before_a_restart_confirms_on_the_first_pass_after_it() {
    let account = "5RH00000";
    let journal = short_two_mnq(account).await;
    listed_pass(
        account,
        &journal,
        &venue(vec![]),
        None,
        "tok",
        pass_at(1),
        &window_halt(&journal),
    )
    .await
    .unwrap();
    let after_restart = listed_pass(
        account,
        &journal,
        &venue(vec![]),
        None,
        "tok",
        pass_at(2),
        &window_halt(&journal),
    )
    .await
    .unwrap();
    assert!(
        matches!(after_restart.transitions.as_slice(), [Transition::Confirmed { discrepancy, applied: Action::Halt, .. }]
            if discrepancy.kind == DiscrepancyKind::PositionMissing),
        "{after_restart:?}"
    );
}

/// The age bound delays the page, never the verdict. A working order of ours
/// whose venue cumulative moves every pass keeps the account from ever being
/// quiet: every pass is a new sighting, the first pass 300 s after the break
/// opened writes exactly one Overdue, and nothing confirms -- until the pass
/// after the one that journals the last move, which is quiet and identical.
#[tokio::test]
async fn a_break_that_never_goes_quiet_is_overdue_once_and_confirms_only_when_quiet() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let buy_iid = taji_brokerage::ids::mint("intent");
    let sell_iid = taji_brokerage::ids::mint("intent");
    let ts: jiff::Timestamp = "2026-07-06T14:30:00Z".parse().unwrap();
    // Both 100 shares, so the sell's growing cumulative stays within its order.
    let [held, selling] = [(buy_iid, Side::Buy), (sell_iid, Side::Sell)].map(|(iid, side)| {
        let mut intent = vlo_intent(iid, side);
        if let OrderKind::Order { qty, .. } = &mut intent.kind {
            *qty = Decimal::new(100, 0);
        }
        intent
    });
    journal
        .append_money(&[
            NewEvent::new(account, ts, EventKind::IntentReceived { intent: held }),
            NewEvent::new(account, ts, acked(buy_iid, "o-open")),
            NewEvent::new(
                account,
                ts,
                EventKind::LegFilled {
                    intent_id: buy_iid,
                    broker: "sim".into(),
                    order_id: "o-open".into(),
                    instrument_id: "VLO".into(),
                    side: Side::Buy,
                    price: Decimal::new(12900, 2),
                    quantity: Decimal::new(100, 0),
                    fee: None,
                    fee_in_kind: None,
                    execution_id: "e-open".into(),
                    fill_source: FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                },
            ),
            NewEvent::new(account, ts, terminated(buy_iid, TerminalState::Filled)),
            NewEvent::new(account, ts, EventKind::IntentReceived { intent: selling }),
            NewEvent::new(account, ts, acked(sell_iid, "o-sell")),
        ])
        .await
        .unwrap();
    // We hold 100; the venue holds 10 whatever our working sell has done, so the
    // sell's cumulative `c` never explains the gap (100 - c == 10 needs c == 90).
    let moving = |c: i64| -> Arc<dyn ReconcileOps> {
        Arc::new(WindowOps::new(vec![leg_pos("VLO", 10)]).with_order(
            OrderSnapshot {
                native_id: None,
                order_id: "o-sell".into(),
                ref_id: Some(sell_iid.to_string()),
                state: "partially_filled".into(),
                cancelable: true,
                legs: vec![leg_state("VLO", Side::Sell, "o-sell", Decimal::new(c, 0))],
                asked: None,
                why: None,
            },
            "2026-07-06T14:30:00Z",
        ))
    };
    let halt = window_halt(&journal);
    let rows_of = |evs: &[Event], pick: fn(&EventKind) -> bool| {
        lifecycle(evs).iter().filter(|k| pick(k)).count()
    };
    let is_overdue: fn(&EventKind) -> bool = |k| matches!(k, EventKind::DiscrepancyOverdue { .. });
    let is_confirmed: fn(&EventKind) -> bool =
        |k| matches!(k, EventKind::DiscrepancyConfirmed { .. });

    // Opened at pass 1; pass k is 5(k-1) s later, so pass 61 is the first at >= 300 s.
    for k in 1..=65 {
        listed_pass(
            account,
            &journal,
            &moving(k),
            None,
            "tok",
            pass_at(k),
            &halt,
        )
        .await
        .unwrap();
        let evs = journal.events_since(account, None).await.unwrap();
        assert_eq!(
            rows_of(&evs, is_overdue),
            usize::from(k >= 61),
            "pass {k}: exactly one Overdue, first written at 300 s"
        );
        assert_eq!(
            rows_of(&evs, is_confirmed),
            0,
            "pass {k}: a moving account never confirms"
        );
    }
    let absorbing = listed_pass(
        account,
        &journal,
        &moving(65),
        None,
        "tok",
        pass_at(66),
        &halt,
    )
    .await
    .unwrap();
    assert!(
        !absorbing
            .transitions
            .iter()
            .any(|t| matches!(t, Transition::Confirmed { .. })),
        "pass 65 journaled the sell's growth, so pass 66 is not yet quiet: {absorbing:?}"
    );
    let quiet = listed_pass(
        account,
        &journal,
        &moving(65),
        None,
        "tok",
        pass_at(67),
        &halt,
    )
    .await
    .unwrap();
    assert!(
        matches!(
            quiet.transitions.as_slice(),
            [Transition::Confirmed {
                applied: Action::Halt,
                ..
            }]
        ),
        "{quiet:?}"
    );
    let evs = journal.events_since(account, None).await.unwrap();
    assert_eq!(rows_of(&evs, is_confirmed), 1);
}

/// A forged ref and a lifecycle contradiction are venue-reserved: the pass
/// returns `Reserved` on sight, writes no lifecycle row, and leaves a break
/// opened by an earlier pass exactly as it was.
#[tokio::test]
async fn a_forgery_and_a_lifecycle_contradiction_still_halt_on_sight() {
    let account = "5RH00000";
    let journal = short_two_mnq(account).await;
    let halt = window_halt(&journal);
    listed_pass(
        account,
        &journal,
        &venue(vec![]),
        None,
        "tok",
        pass_at(1),
        &halt,
    )
    .await
    .unwrap();
    let forged_iid = taji_brokerage::ids::mint("intent");
    seed_acked_equity(&journal, account, forged_iid).await;
    let forged: Arc<dyn ReconcileOps> = Arc::new(WindowOps::new(vec![]).with_order(
        OrderSnapshot {
            native_id: None,
            order_id: "o-race".into(),
            ref_id: Some("somebody-elses-coid".into()),
            state: "filled".into(),
            cancelable: false,
            legs: vec![leg_state("QQQ", Side::Buy, "e1", Decimal::ONE)],
            asked: None,
            why: None,
        },
        "2026-07-06T14:30:00Z",
    ));
    let before = lifecycle(&journal.events_since(account, None).await.unwrap());
    let res = listed_pass(account, &journal, &forged, None, "tok", pass_at(2), &halt)
        .await
        .unwrap();
    assert!(
        matches!(&res.findings, PassFindings::Reserved { reason, .. } if reason.contains("refId forgery")),
        "{res:?}"
    );
    assert!(res.transitions.is_empty(), "{res:?}");
    assert_eq!(res.open_after(), 1, "the earlier break is still open");
    assert_eq!(
        lifecycle(&journal.events_since(account, None).await.unwrap()),
        before,
        "no lifecycle row is written, and the open break is untouched"
    );

    // Pre-pass: a `Filled` terminal on a condor intent with zero leg fills.
    let intent = condor_intent(Decimal::ONE);
    let iid = intent.intent_id;
    let evs = vec![
        ev(1, EventKind::IntentReceived { intent }),
        ev(2, acked(iid, "o1")),
        ev(3, terminated(iid, TerminalState::Filled)),
    ];
    let res = run(
        "5RH00000",
        &evs,
        &[],
        &[],
        &expected_refs_from(&evs),
        "third",
        &BTreeMap::new(),
        &BTreeMap::new(),
        "2026-07-06T14:40:00Z".parse().unwrap(),
    );
    assert!(
        matches!(&res.findings, PassFindings::Reserved { reason, .. }
            if reason.contains("Filled terminal with zero leg fills")),
        "{:?}",
        res.findings
    );
}

/// The credit is `C - J` per `(order, leg)`: the venue's cumulative minus what
/// the journal holds for it. A bare journaled row of 1 plus a venue
/// cumulative of 2 credits 1 -- the id-keyed predecessor credited NOTHING here,
/// because the venue re-reports its cumulative under the id already on file.
#[test]
fn the_credit_is_the_venue_cumulative_minus_the_journal() {
    let iid = taji_brokerage::ids::mint("intent");
    let held = |qty: i64, exec_qty: i64| {
        vec![
            ev(1, acked(iid, "O")),
            ev(
                2,
                EventKind::LegFilled {
                    intent_id: iid,
                    broker: "first".into(),
                    order_id: "O-open".into(),
                    instrument_id: "NTAP".into(),
                    side: Side::Buy,
                    price: Decimal::new(100, 0),
                    quantity: Decimal::new(qty, 0),
                    fee: None,
                    fee_in_kind: None,
                    execution_id: "e-open".into(),
                    fill_source: FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                },
            ),
            ev(
                3,
                EventKind::LegFilled {
                    intent_id: iid,
                    broker: "first".into(),
                    order_id: "O".into(),
                    instrument_id: "NTAP".into(),
                    side: Side::Sell,
                    price: Decimal::new(100, 0),
                    quantity: Decimal::new(exec_qty, 0),
                    fee: None,
                    fee_in_kind: None,
                    execution_id: "O".into(),
                    fill_source: FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                },
            ),
        ]
    };
    let order = |state: &str, cum: i64| {
        vec![OrderSnapshot {
            native_id: None,
            order_id: "O".into(),
            ref_id: Some(iid.to_string()),
            state: state.into(),
            cancelable: state != "filled",
            legs: vec![leg_state("NTAP", Side::Sell, "O", Decimal::new(cum, 0))],
            asked: None,
            why: None,
        }]
    };
    let refs = BTreeMap::from([(iid, Some(iid.to_string()))]);
    let now: jiff::Timestamp = "2026-07-06T14:40:00Z".parse().unwrap();

    // Held 4, an earlier pass journaled 1 of the sell, the venue reports 2 working:
    // ours 3, broker 2, credit -1 -> explained.
    let events = held(4, 1);
    let res = run(
        "5RH00000",
        &events,
        &order("partially_filled", 2),
        &[leg_pos("NTAP", 2)],
        &refs,
        "first",
        &BTreeMap::new(),
        &BTreeMap::new(),
        now,
    );
    assert!(
        clean(&res.findings),
        "a working order's un-journaled remainder is credited: {:?}",
        res.findings
    );

    // The same order VENUE-DONE at 4: ours 3, broker 0, credit -3 -> explained,
    // and the discovery carries the venue's FINAL cumulative.
    let res = run(
        "5RH00000",
        &events,
        &order("filled", 4),
        &[],
        &refs,
        "first",
        &BTreeMap::new(),
        &BTreeMap::new(),
        now,
    );
    assert!(clean(&res.findings));
    assert!(
        res.synthetic_events.iter().any(|ne| matches!(
            &ne.kind,
            EventKind::LegFilled { execution_id, quantity, .. }
                if execution_id == "O" && *quantity == Decimal::new(4, 0)
        )),
        "the discovery is the venue's cumulative, not an increment: {:?}",
        res.synthetic_events
    );

    // A cumulative that SHRANK is a bust: corrected, and its -1 credited until journaled.
    let events = held(4, 3);
    let res = run(
        "5RH00000",
        &events,
        &order("partially_filled", 2),
        &[leg_pos("NTAP", 2)],
        &refs,
        "first",
        &BTreeMap::new(),
        &BTreeMap::new(),
        now,
    );
    assert!(clean(&res.findings), "{:?}", res.findings);
    assert!(
        res.synthetic_events.iter().any(|ne| matches!(
            &ne.kind,
            EventKind::FillCorrected { replaces, quantity, .. }
                if replaces == "O" && *quantity == Decimal::TWO
        )),
        "{:?}",
        res.synthetic_events
    );
}

/// The reconciler's own remainder path. The journal holds a bare
/// `(O, 1)`; the venue reports order O `filled` at a cumulative of 4 under the
/// SAME id. the fill patch re-submits `(O, 4)`, the journal dedupes it against the smaller
/// row, and the pass journals `(O@4, 3)` -- so the ledger reaches the venue's 4
/// from real fills instead of a synthesized adjustment. A second identical pass
/// appends nothing: the order is locally terminal and the derived id dedupes.
struct DoneOrderOps {
    iid: uuid::Uuid,
}

impl ReconcileOps for DoneOrderOps {
    fn broker_id(&self) -> &'static str {
        "first"
    }
    fn expected_ref(&self, intent: &OrderIntent) -> Option<String> {
        Some(intent.intent_id.to_string())
    }
    fn order_status(
        &self,
        _token: &str,
        _order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        Box::pin(async { Err(BrokerageError::Unsupported("unused in this test".into())) })
    }
    fn orders_since(
        &self,
        _token: &str,
        _account: &str,
        _since: jiff::Timestamp,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>> {
        Box::pin(async move {
            Ok(vec![OrderSnapshot {
                native_id: None,
                order_id: "O".into(),
                ref_id: Some(self.iid.to_string()),
                state: "filled".into(),
                cancelable: false,
                legs: vec![leg_state("NTAP", Side::Buy, "O", Decimal::new(4, 0))],
                asked: None,
                why: None,
            }])
        })
    }
    fn positions(
        &self,
        _token: &str,
        _account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>>
    {
        Box::pin(async { Ok(vec![leg_pos("NTAP", 4)]) })
    }
}

#[tokio::test]
async fn reconcile_pass_journals_the_cumulative_remainder_once() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let iid = taji_brokerage::ids::mint("intent");
    let ts: jiff::Timestamp = "2026-07-06T14:30:00Z".parse().unwrap();
    let mut intent = equity_intent_qqq(iid);
    intent.kind = OrderKind::Order {
        instrument: Instrument::Equity {
            symbol: "NTAP".into(),
        },
        side: Side::Buy,
        qty: Decimal::new(4, 0),
        entry: Some(Exec::Moc),
        exits: vec![],
        tif: Tif::Day,
        session: EquitySession::Regular,
        notional: None,
        effect: None,
        constraints: None,
        chase: None,
    };
    journal
        .append_money(&[
            NewEvent::new(account, ts, EventKind::IntentReceived { intent }),
            NewEvent::new(account, ts, acked(iid, "O")),
            NewEvent::new(
                account,
                ts,
                EventKind::LegFilled {
                    intent_id: iid,
                    broker: "first".into(),
                    order_id: "O".into(),
                    instrument_id: "NTAP".into(),
                    side: Side::Buy,
                    price: Decimal::new(19062, 2),
                    quantity: Decimal::ONE,
                    fee: None,
                    fee_in_kind: None,
                    execution_id: "O".into(),
                    fill_source: FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                },
            ),
        ])
        .await
        .unwrap();
    let ops: Arc<dyn ReconcileOps> = Arc::new(DoneOrderOps { iid });
    let halt = race_halt(&journal);
    let base: jiff::Timestamp = "2026-07-06T14:40:00Z".parse().unwrap();

    for p in 1..=2i64 {
        let outcome = listed_pass(
            account,
            &journal,
            &ops,
            None,
            "tok",
            base + jiff::SignedDuration::from_secs(5 * p),
            &halt,
        )
        .await
        .unwrap();
        assert!(
            clean(&outcome.findings),
            "the venue's cumulative explains the delta on both passes: {outcome:?}"
        );
    }

    let evs = journal.events_since(account, None).await.unwrap();
    let fills: Vec<(String, Decimal)> = evs
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::LegFilled {
                execution_id,
                quantity,
                ..
            } => Some((execution_id.clone(), *quantity)),
            _ => None,
        })
        .collect();
    assert_eq!(
        fills,
        vec![
            ("O".to_string(), Decimal::ONE),
            ("O@4".to_string(), Decimal::new(3, 0)),
        ],
        "the bare row and its remainder, written once across two passes: {fills:?}"
    );
    assert_eq!(
        evs.iter()
            .filter(|e| matches!(e.kind, EventKind::OrderTerminated { .. }))
            .count(),
        1,
        "one terminal"
    );
    assert_eq!(
        Projections::from_events(&evs).position(
            account,
            &taji_brokerage::intent::Instrument::Equity {
                symbol: "NTAP".into()
            }
        ),
        Decimal::new(4, 0),
        "the ledger reaches the venue's 4 from real fills"
    );
}

/// A cumulative venue (one execution under the order id, quantity = filled so
/// far) whose order lists `first` filled and working, then `then` filled in
/// state `ended`.
struct Growing {
    iid: uuid::Uuid,
    listings: Mutex<u32>,
    first: i64,
    then: i64,
    ended: &'static str,
}

impl Growing {
    fn new(iid: uuid::Uuid, first: i64, then: i64, ended: &'static str) -> Self {
        Self {
            iid,
            listings: Mutex::new(0),
            first,
            then,
            ended,
        }
    }

    fn filled(&self) -> i64 {
        if *self.listings.lock().unwrap() < 2 {
            self.first
        } else {
            self.then
        }
    }
}

impl ReconcileOps for Growing {
    fn broker_id(&self) -> &'static str {
        "sim"
    }
    fn expected_ref(&self, intent: &OrderIntent) -> Option<String> {
        Some(intent.intent_id.to_string())
    }
    fn order_status(
        &self,
        _token: &str,
        _order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        Box::pin(async { Err(BrokerageError::Unsupported("unused in this test".into())) })
    }
    fn orders_since(
        &self,
        _token: &str,
        _account: &str,
        _since: jiff::Timestamp,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>> {
        *self.listings.lock().unwrap() += 1;
        let filled = self.filled();
        let working = *self.listings.lock().unwrap() < 2;
        let state = if working {
            "partially_filled"
        } else {
            self.ended
        };
        let iid = self.iid;
        Box::pin(async move {
            Ok(vec![OrderSnapshot {
                native_id: Some("O".into()),
                order_id: "O".into(),
                ref_id: Some(iid.to_string()),
                state: state.into(),
                cancelable: working,
                legs: vec![leg_state("SPY", Side::Buy, "O", Decimal::new(filled, 0))],
                asked: None,
                why: None,
            }])
        })
    }
    fn positions(
        &self,
        _token: &str,
        _account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>>
    {
        let held = self.filled();
        Box::pin(async move { Ok(vec![leg_pos("SPY", held)]) })
    }
}

/// Main's red proof that two writers booking one cumulative contradict each
/// other is `without_the_queue_the_two_writers_contradict` (afaa794db,
/// since deleted). The pass is now the one booker: two sequential
/// passes over the growing order book exactly the venue's 4.
#[tokio::test]
async fn the_double_booking_race_cannot_occur() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let iid = taji_brokerage::ids::mint("intent");
    let ts: jiff::Timestamp = "2026-07-06T14:30:00Z".parse().unwrap();
    let mut intent = equity_intent_qqq(iid);
    intent.kind = OrderKind::Order {
        instrument: Instrument::Equity {
            symbol: "SPY".into(),
        },
        side: Side::Buy,
        qty: Decimal::new(4, 0),
        entry: Some(Exec::Limit(Decimal::new(10000, 2))),
        exits: vec![],
        tif: Tif::Day,
        session: EquitySession::Regular,
        notional: None,
        effect: None,
        constraints: None,
        chase: None,
    };
    journal
        .append_money(&[
            NewEvent::new(account, ts, EventKind::IntentReceived { intent }),
            NewEvent::new(account, ts, acked(iid, "O")),
        ])
        .await
        .unwrap();
    let growing = Arc::new(Growing::new(iid, 1, 4, "filled"));
    let ops: Arc<dyn ReconcileOps> = growing.clone();
    let halt = race_halt(&journal);

    for p in 1..=2i64 {
        listed_pass(
            account,
            &journal,
            &ops,
            None,
            "tok",
            ts + jiff::SignedDuration::from_secs(5 * p),
            &halt,
        )
        .await
        .expect("the pass runs");
    }

    assert_eq!(
        *growing.listings.lock().unwrap(),
        2,
        "two passes, two listings"
    );
    let evs = journal.events_since(account, None).await.unwrap();
    let booked: Decimal = evs
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::LegFilled { quantity, .. } => Some(*quantity),
            _ => None,
        })
        .sum();
    assert_eq!(
        booked,
        Decimal::new(4, 0),
        "booked equals the venue's cumulative"
    );
    assert!(!halt.is_halted(&HaltScope::Global), "no halt");
    assert!(halts(&journal).await.is_empty(), "no halt row");
}

/// A cumulative order of 10 read working at 2, then cancelled at 5 in one
/// listing: the growth is booked in the terminal's batch, ahead of it, so no
/// fold between the two reads the order cancelled at 2.
#[tokio::test]
async fn a_cumulative_growth_seen_with_the_cancel_is_booked_before_it() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let iid = taji_brokerage::ids::mint("intent");
    let ts: jiff::Timestamp = "2026-07-06T14:30:00Z".parse().unwrap();
    let mut intent = equity_intent_qqq(iid);
    intent.kind = OrderKind::Order {
        instrument: Instrument::Equity {
            symbol: "SPY".into(),
        },
        side: Side::Buy,
        qty: Decimal::new(10, 0),
        entry: Some(Exec::Limit(Decimal::new(10000, 2))),
        exits: vec![],
        tif: Tif::Day,
        session: EquitySession::Regular,
        notional: None,
        effect: None,
        constraints: None,
        chase: None,
    };
    journal
        .append_money(&[
            NewEvent::new(account, ts, EventKind::IntentReceived { intent }),
            NewEvent::new(account, ts, acked(iid, "O")),
        ])
        .await
        .unwrap();
    let ops: Arc<dyn ReconcileOps> = Arc::new(Growing::new(iid, 2, 5, "canceled"));
    let halt = race_halt(&journal);
    for p in 1..=2i64 {
        listed_pass(
            account,
            &journal,
            &ops,
            None,
            "tok",
            ts + jiff::SignedDuration::from_secs(5 * p),
            &halt,
        )
        .await
        .expect("a pass");
    }

    let evs = journal.events_since(account, None).await.unwrap();
    let ended = evs
        .iter()
        .position(|e| matches!(e.kind, EventKind::OrderTerminated { .. }))
        .expect("the cancel is on file");
    let booked = |rows: &[Event]| -> Decimal {
        rows.iter()
            .filter_map(|e| match &e.kind {
                EventKind::LegFilled { quantity, .. } => Some(*quantity),
                _ => None,
            })
            .sum()
    };
    assert_eq!(
        booked(&evs[..ended]),
        Decimal::new(5, 0),
        "the growth precedes the terminal: {evs:#?}"
    );
    assert_eq!(booked(&evs), Decimal::new(5, 0), "booked once");
    assert!(!halt.is_halted(&HaltScope::Global), "no halt");
}

// ── the owner's declared rule decides what a confirmation does ──────────

/// Alpha holds 26 VLO, bought and filled through us.
async fn alpha_holds_26_vlo(account: &str, policy: DiscrepancyPolicy) -> Arc<MemJournal> {
    let journal = Arc::new(MemJournal::new());
    let iid = taji_brokerage::ids::mint("intent");
    let ts: jiff::Timestamp = "2026-07-06T14:30:00Z".parse().unwrap();
    journal
        .append_money(&[
            NewEvent::new(
                account,
                ts,
                EventKind::IntentReceived {
                    intent: vlo_intent(iid, Side::Buy),
                },
            ),
            NewEvent::new(account, ts, acked(iid, "o1")),
            NewEvent::new(
                account,
                ts,
                EventKind::LegFilled {
                    intent_id: iid,
                    broker: "third".into(),
                    order_id: "o1".into(),
                    instrument_id: "VLO".into(),
                    side: Side::Buy,
                    price: Decimal::new(12900, 2),
                    quantity: Decimal::new(26, 0),
                    fee: None,
                    fee_in_kind: None,
                    execution_id: "e1".into(),
                    fill_source: FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                },
            ),
            NewEvent::new(account, ts, terminated(iid, TerminalState::Filled)),
            NewEvent::new(account, ts, declared("seat:alpha", policy)),
        ])
        .await
        .unwrap();
    journal
}

/// Walkthrough 4. `alpha` holds 26, the venue 16: pass 1 opens, pass 2 on a quiet account
/// confirms under the seat's `Adopt/Info` and writes the Confirmed, the ledger offset and the
/// Resolved together; pass 3 finds the ledger and the venue agreeing and writes nothing.
#[tokio::test]
async fn a_confirmed_break_under_an_owner_adopt_offsets_the_ledger_and_resolves() {
    let account = "5RH00000";
    let journal = alpha_holds_26_vlo(account, adopt_table()).await;
    let halt = window_halt(&journal);
    let at16 = || venue(vec![leg_pos("VLO", 16)]);

    let r1 = listed_pass(account, &journal, &at16(), None, "tok", pass_at(1), &halt)
        .await
        .unwrap();
    assert!(r1.sum_breaches.is_empty(), "{r1:?}");
    let [
        Transition::Opened {
            discrepancy: opened,
            ..
        },
    ] = r1.transitions.as_slice()
    else {
        panic!("the first sighting opens a break: {r1:?}");
    };
    assert_eq!(
        (opened.kind, opened.expected, opened.actual),
        (
            DiscrepancyKind::QuantityShort,
            Decimal::new(26, 0),
            Decimal::new(16, 0)
        )
    );
    let before = journal.events_since(account, None).await.unwrap().len();

    let r2 = listed_pass(account, &journal, &at16(), None, "tok", pass_at(2), &halt)
        .await
        .unwrap();
    assert!(r2.sum_breaches.is_empty(), "{r2:?}");
    assert!(
        matches!(
            r2.transitions.as_slice(),
            [
                Transition::Confirmed {
                    applied: Action::Adopt,
                    page: PageSeverity::Info,
                    ..
                },
                Transition::Adopted {
                    ledger: AdoptLedger::LegOffset { .. },
                    ..
                },
            ]
        ),
        "{r2:?}"
    );
    let evs = journal.events_since(account, None).await.unwrap();
    let id = opened.break_id;
    match &evs[before..] {
        [
            Event {
                kind:
                    EventKind::DiscrepancyConfirmed {
                        break_id: c,
                        applied: Action::Adopt,
                        page: PageSeverity::Info,
                        ..
                    },
                ..
            },
            Event {
                kind:
                    EventKind::PositionAdjusted {
                        source: TerminalSource::HumanReported,
                        adjustment_id,
                        body:
                            stadium::event::AdjustmentBody::LegOffset {
                                instrument_id,
                                quantity_delta,
                                ..
                            },
                        ..
                    },
                ..
            },
            Event {
                kind:
                    EventKind::DiscrepancyResolved {
                        break_id: r,
                        resolution: Resolution::Adopted,
                        ..
                    },
                ..
            },
        ] => {
            assert_eq!((*c, *r), (id, id));
            assert_eq!(adjustment_id, &format!("adopt:{id}"));
            assert_eq!(
                (instrument_id.as_str(), *quantity_delta),
                ("VLO", Decimal::new(-10, 0))
            );
        }
        other => panic!("Confirmed, PositionAdjusted, Resolved in one append; got {other:?}"),
    }
    assert_eq!(
        Projections::from_events(&evs).position(
            account,
            &taji_brokerage::intent::Instrument::Equity {
                symbol: "VLO".into()
            }
        ),
        Decimal::new(16, 0),
        "the ledger holds what the venue holds"
    );

    let r3 = listed_pass(account, &journal, &at16(), None, "tok", pass_at(3), &halt)
        .await
        .unwrap();
    assert!(
        clean(&r3.findings) && r3.transitions.is_empty() && r3.sum_breaches.is_empty(),
        "{r3:?}"
    );
    assert_eq!(
        journal.events_since(account, None).await.unwrap().len(),
        evs.len(),
        "a clean pass writes nothing"
    );
}

/// `demo_table()` on an option leg: the same two passes confirm `Halt` under its own rule,
/// and nothing touches the ledger. The item stays in the error book, tracks the venue when it
/// moves, and an operator's resolution offsets the book and empties it.
#[tokio::test]
async fn a_confirmed_break_under_an_owner_halt_writes_no_ledger_row() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let intent = condor_intent(Decimal::ONE);
    let iid = intent.intent_id;
    let ts: jiff::Timestamp = "2026-07-06T14:30:00Z".parse().unwrap();
    // OCC-spelled legs filled on their declared sides, so the fold names demo the owner.
    let held: Vec<(String, Side)> = intent
        .kind
        .legs()
        .iter()
        .map(|l| (l.instrument.id(), l.side))
        .collect();
    let mut rows = vec![
        NewEvent::new(account, ts, EventKind::IntentReceived { intent }),
        NewEvent::new(account, ts, acked(iid, "o1")),
    ];
    for (n, (id, side)) in held.iter().enumerate() {
        let mut f = fill(iid, id, &format!("e{n}"), Decimal::ONE);
        if let EventKind::LegFilled { side: s, .. } = &mut f {
            *s = *side;
        }
        rows.push(NewEvent::new(account, ts, f));
    }
    rows.push(NewEvent::new(
        account,
        ts,
        terminated(iid, TerminalState::Filled),
    ));
    rows.push(NewEvent::new(
        account,
        ts,
        declared("seat:demo", demo_table()),
    ));
    journal.append_money(&rows).await.unwrap();
    let halt = window_halt(&journal);
    // We hold one of each leg; the venue holds `n` of the long call wing.
    let wing = held[3].0.clone();
    let wing_at = |n: i64| {
        venue(
            held.iter()
                .map(|(id, side)| {
                    let q = if *side == Side::Sell { -1 } else { 1 };
                    leg_pos(id, if *id == wing { n * q } else { q })
                })
                .collect(),
        )
    };
    let excess = || wing_at(2);
    let r1 = listed_pass(account, &journal, &excess(), None, "tok", pass_at(1), &halt)
        .await
        .unwrap();
    assert!(
        matches!(r1.transitions.as_slice(), [Transition::Opened { discrepancy, .. }]
            if discrepancy.instrument == wing && discrepancy.kind == DiscrepancyKind::QuantityExcess),
        "{r1:?}"
    );
    let r2 = listed_pass(account, &journal, &excess(), None, "tok", pass_at(2), &halt)
        .await
        .unwrap();
    assert!(
        matches!(r2.transitions.as_slice(), [Transition::Confirmed { applied: Action::Halt, page: PageSeverity::Critical, reason, .. }]
            if reason == "policy Halt"),
        "{r2:?}"
    );
    assert!(
        !journal
            .events_since(account, None)
            .await
            .unwrap()
            .iter()
            .any(|e| matches!(e.kind, EventKind::PositionAdjusted { .. })),
        "a Halt writes nothing to the ledger"
    );

    let r3 = listed_pass(account, &journal, &excess(), None, "tok", pass_at(3), &halt)
        .await
        .unwrap();
    assert!(r3.sum_breaches.is_empty(), "{r3:?}");
    let book = |evs: &[Event]| error_book(&open_breaks(evs).unwrap());
    let evs = journal.events_since(account, None).await.unwrap();
    let item = book(&evs)[&wing].clone();
    assert_eq!(item.quantity, Decimal::ONE);

    let r4 = listed_pass(
        account,
        &journal,
        &wing_at(3),
        None,
        "tok",
        pass_at(4),
        &halt,
    )
    .await
    .unwrap();
    assert!(
        matches!(r4.transitions.as_slice(), [Transition::Sighted { .. }])
            && r4.sum_breaches.is_empty(),
        "{r4:?}"
    );
    let evs = journal.events_since(account, None).await.unwrap();
    assert_eq!(
        book(&evs)[&wing].quantity,
        Decimal::new(2, 0),
        "the item tracks the venue"
    );

    let rows = operator_resolution(
        account,
        &open_breaks(&evs).unwrap(),
        item.break_id,
        "desk",
        "bought by hand",
        &adoptable_keys(&evs, account),
        None,
        Some(Decimal::new(40, 0)),
        "sim",
        pass_at(4) + jiff::SignedDuration::from_secs(1),
    )
    .unwrap();
    assert!(
        matches!(
            rows.iter().map(|r| &r.kind).collect::<Vec<_>>().as_slice(),
            [
                EventKind::PositionAdjusted { .. },
                EventKind::DiscrepancyResolved {
                    resolution: Resolution::Operator { .. },
                    ..
                }
            ]
        ),
        "{rows:?}"
    );
    journal.append_money(&rows).await.unwrap();
    let before = journal.events_since(account, None).await.unwrap().len();
    let r5 = listed_pass(
        account,
        &journal,
        &wing_at(3),
        None,
        "tok",
        pass_at(5),
        &halt,
    )
    .await
    .unwrap();
    assert!(
        clean(&r5.findings) && r5.transitions.is_empty() && r5.sum_breaches.is_empty(),
        "{r5:?}"
    );
    let evs = journal.events_since(account, None).await.unwrap();
    assert_eq!(evs.len(), before, "a clean pass writes nothing");
    assert!(book(&evs).is_empty());
}

/// Decision 7's race: a pass folds while a break is open, the operator's resolution lands, then
/// the pass's rows land (a `Sighted` for the now-closed break). The late row is skipped by every
/// fold, and the next pass is clean against the operator's book.
#[tokio::test]
async fn a_pass_row_landing_after_an_operator_resolution_is_skipped() {
    let account = "5RH00000";
    let journal = alpha_holds_26_vlo(account, demo_table()).await;
    let halt = window_halt(&journal);
    let at16 = || venue(vec![leg_pos("VLO", 16)]);
    for k in 1..=2 {
        listed_pass(account, &journal, &at16(), None, "tok", pass_at(k), &halt)
            .await
            .unwrap();
    }

    // Pass 3 folds, and sees the venue at 21.
    let evs = journal.events_since(account, None).await.unwrap();
    let open = open_breaks(&evs).unwrap();
    let b = &open["VLO"];
    let t = transitions(
        account,
        &open,
        &[(
            Discrepancy {
                actual: Decimal::new(21, 0),
                ..b.current.clone()
            },
            b.quiet.clone(),
        )],
        pass_at(3),
        &declared_policies(&evs),
        &adoptable_keys(&evs, account),
        &[],
        &BTreeMap::new(),
    );
    assert!(
        matches!(t.as_slice(), [Transition::Sighted { .. }]),
        "{t:?}"
    );
    assert_eq!(
        error_book(&apply(&open, &t, pass_at(3)))["VLO"].quantity,
        Decimal::new(-5, 0)
    );

    // The operator's rows land first, off the fold before pass 3's rows.
    let rows = operator_resolution(
        account,
        &open,
        b.current.break_id,
        "desk",
        "sold by hand",
        &adoptable_keys(&evs, account),
        None,
        Some(Decimal::new(40, 0)),
        "sim",
        pass_at(3),
    )
    .unwrap();
    journal.append_money(&rows).await.unwrap();
    journal
        .append_money(&to_events(account, pass_at(3), &t, "sim", &BTreeSet::new()))
        .await
        .unwrap();
    let evs = journal.events_since(account, None).await.unwrap();
    assert!(
        matches!(
            lifecycle(&evs).as_slice(),
            [
                ..,
                EventKind::DiscrepancyResolved {
                    resolution: Resolution::Operator { .. },
                    ..
                },
                EventKind::DiscrepancySighted { .. },
            ]
        ),
        "the late row is on file: {:?}",
        lifecycle(&evs)
    );
    assert!(
        open_breaks(&evs).unwrap().is_empty(),
        "the actor's fold skips it"
    );

    let r4 = listed_pass(account, &journal, &at16(), None, "tok", pass_at(4), &halt)
        .await
        .unwrap();
    assert!(
        clean(&r4.findings) && r4.transitions.is_empty() && r4.sum_breaches.is_empty(),
        "{r4:?}"
    );
}

/// Walkthrough 5. An unacked intent no venue order answers: pass 1 opens `OrderMissing` and
/// writes NO terminal; pass 2 on a quiet account confirms. Under `Adopt` it writes the LOST
/// terminal, then resolves, and pass 3 sights nothing; under
/// `Halt` it writes no terminal and the operator owns the intent.
#[tokio::test]
async fn a_lost_intent_is_an_order_missing_break_the_owner_decides() {
    let account = "5RH00000";
    for adopt in [true, false] {
        let journal = Arc::new(MemJournal::new());
        let iid = taji_brokerage::ids::mint("intent");
        let ts: jiff::Timestamp = "2026-07-06T14:30:00Z".parse().unwrap();
        let table = if adopt {
            adopt_table()
        } else {
            policy(
                Rule {
                    action: Action::Halt,
                    page: PageSeverity::Critical,
                },
                Action::Halt,
            )
        };
        journal
            .append_money(&[
                NewEvent::new(
                    account,
                    ts,
                    EventKind::IntentReceived {
                        intent: equity_intent_qqq(iid),
                    },
                ),
                NewEvent::new(account, ts, declared("seat:alpha", table)),
            ])
            .await
            .unwrap();
        let halt = window_halt(&journal);
        let pass = |k| {
            let journal = journal.clone();
            let halt = &halt;
            async move {
                listed_pass(
                    account,
                    &journal,
                    &venue(vec![]),
                    None,
                    "tok",
                    pass_at(k),
                    halt,
                )
                .await
                .unwrap()
            }
        };

        let r1 = pass(1).await;
        assert!(
            matches!(r1.transitions.as_slice(), [Transition::Opened { discrepancy, .. }]
                if discrepancy.kind == DiscrepancyKind::OrderMissing
                    && discrepancy.instrument == "QQQ"
                    && discrepancy.structure == [iid]),
            "{r1:?}"
        );
        assert!(lost_terminals(&journal.events_since(account, None).await.unwrap()).is_empty());

        let r2 = pass(2).await;
        let evs = journal.events_since(account, None).await.unwrap();
        if adopt {
            assert!(
                matches!(r2.transitions.as_slice(), [
                    Transition::Confirmed { applied: Action::Adopt, page: PageSeverity::None, .. },
                    Transition::Adopted { ledger: AdoptLedger::LostIntent { intent_id }, .. },
                ] if *intent_id == iid),
                "{r2:?}"
            );
            assert_eq!(
                lost_terminals(&evs),
                vec![(iid, iid.to_string(), "sim".to_string())]
            );
            assert!(matches!(
                &evs.last().unwrap().kind,
                EventKind::DiscrepancyResolved {
                    resolution: Resolution::Adopted,
                    ..
                }
            ));
            let r3 = pass(3).await;
            assert!(clean(&r3.findings) && r3.transitions.is_empty(), "{r3:?}");
        } else {
            assert!(
                matches!(
                    r2.transitions.as_slice(),
                    [Transition::Confirmed {
                        applied: Action::Halt,
                        ..
                    }]
                ),
                "{r2:?}"
            );
            assert!(lost_terminals(&evs).is_empty(), "Halt writes no terminal");
        }
    }
}

/// A position Taji never heard fill (its own KO round trip netted flat this session, so no
/// nonzero filled key): the operator adopts it under a named class, the book holds the venue's
/// quantity, and the next pass at the same venue sights nothing.
#[tokio::test]
async fn an_operator_adopt_of_an_unfilled_position_holds_it() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let iid = taji_brokerage::ids::mint("intent");
    let mut intent = vlo_intent(iid, Side::Buy);
    if let OrderKind::Order { instrument, .. } = &mut intent.kind {
        *instrument = Instrument::Equity {
            symbol: "KO".into(),
        };
    }
    let mut bought = fill(iid, "KO", "e1", Decimal::new(5, 0));
    if let EventKind::LegFilled { side, .. } = &mut bought {
        *side = Side::Buy;
    }
    let ts: jiff::Timestamp = "2026-07-06T14:30:00Z".parse().unwrap();
    journal
        .append_money(&[
            NewEvent::new(account, ts, EventKind::IntentReceived { intent }),
            NewEvent::new(account, ts, acked(iid, "o1")),
            NewEvent::new(account, ts, bought),
            NewEvent::new(account, ts, fill(iid, "KO", "e2", Decimal::new(5, 0))),
            NewEvent::new(account, ts, terminated(iid, TerminalState::Filled)),
        ])
        .await
        .unwrap();
    let halt = window_halt(&journal);
    let ko = || {
        venue(vec![InstrumentPosition {
            avg_entry_price: Some(Decimal::new(4210, 2)),
            ..leg_pos("KO", 5)
        }])
    };
    for k in 1..=2 {
        listed_pass(account, &journal, &ko(), None, "tok", pass_at(k), &halt)
            .await
            .unwrap();
    }
    let evs = journal.events_since(account, None).await.unwrap();
    let open = open_breaks(&evs).unwrap();
    let b = &open["KO"];
    assert_eq!(b.current.kind, DiscrepancyKind::QuantityExcess);
    assert!(adoptable_keys(&evs, account).is_empty());
    let key = taji_brokerage::intent::Instrument::Equity {
        symbol: "KO".into(),
    };
    let rows = operator_resolution(
        account,
        &open,
        b.current.break_id,
        "desk",
        "bought by hand",
        &adoptable_keys(&evs, account),
        Some(key.clone()),
        Some(Decimal::new(4210, 2)),
        "sim",
        pass_at(2) + jiff::SignedDuration::from_secs(1),
    )
    .unwrap();
    journal.append_money(&rows).await.unwrap();
    let evs = journal.events_since(account, None).await.unwrap();
    assert_eq!(
        Projections::from_events(&evs).positions(account),
        vec![taji_brokerage::Position {
            instrument: key,
            qty: Decimal::new(5, 0),
            basis: None,
            mark: None,
        }]
    );
    let r3 = listed_pass(account, &journal, &ko(), None, "tok", pass_at(3), &halt)
        .await
        .unwrap();
    assert!(
        clean(&r3.findings) && r3.transitions.is_empty() && r3.sum_breaches.is_empty(),
        "{r3:?}"
    );
    assert!(
        open_breaks(&journal.events_since(account, None).await.unwrap())
            .unwrap()
            .is_empty()
    );
}

/// A venue whose order listing and positions a test sets between passes: Alpaca's REST order
/// read lags its positions read, so one pass can see a fill's position before its order.
struct LaggingVenue {
    orders: Mutex<Vec<OrderSnapshot>>,
    positions: Mutex<Vec<InstrumentPosition>>,
}

impl LaggingVenue {
    fn set(&self, orders: Vec<OrderSnapshot>, positions: Vec<InstrumentPosition>) {
        *self.orders.lock().unwrap() = orders;
        *self.positions.lock().unwrap() = positions;
    }
}

impl ReconcileOps for LaggingVenue {
    fn broker_id(&self) -> &'static str {
        "alpaca"
    }
    fn expected_ref(&self, _intent: &OrderIntent) -> Option<String> {
        None
    }
    fn order_status(
        &self,
        _token: &str,
        _order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        Box::pin(async { Err(BrokerageError::Unsupported("unused in this test".into())) })
    }
    fn orders_since(
        &self,
        _token: &str,
        _account: &str,
        _since: jiff::Timestamp,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>> {
        let orders = self.orders.lock().unwrap().clone();
        Box::pin(async move { Ok(orders) })
    }
    fn positions(
        &self,
        _token: &str,
        _account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>>
    {
        let positions = self.positions.lock().unwrap().clone();
        Box::pin(async move { Ok(positions) })
    }
}

const PAPER: &str = "alpaca_paper_test";

/// The human's policy as Taji declares it: adopt every quantity kind.
async fn seed_recorded(journal: &Arc<MemJournal>, intent: &str, order_id: &str) -> uuid::Uuid {
    let intent: OrderIntent = serde_json::from_str(intent).unwrap();
    let ts: jiff::Timestamp = "2026-11-25T14:33:00Z".parse().unwrap();
    journal
        .append_money(&[
            NewEvent::new(PAPER, ts, declared("human", adopt_table())),
            NewEvent::new(
                PAPER,
                ts,
                EventKind::IntentReceived {
                    intent: intent.clone(),
                },
            ),
            NewEvent::new(
                PAPER,
                ts,
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: intent.intent_id,
                    broker: "alpaca".into(),
                    order_id: order_id.into(),
                },
            ),
        ])
        .await
        .unwrap();
    intent.intent_id
}

/// The Alpaca adapter's equity leg: one cumulative execution named for its order.
fn alpaca_leg(symbol: &str, side: Side, order_id: &str, filled: i64, price: Decimal) -> LegState {
    LegState {
        instrument_id: symbol.into(),
        side,
        executions: (filled > 0)
            .then(|| Execution {
                corrects: None,
                price,
                quantity: Decimal::new(filled, 0),
                timestamp: "2026-11-25T14:37:00Z".into(),
                execution_id: Some(order_id.into()),
                fee: None,
                fee_in_kind: None,
            })
            .into_iter()
            .collect(),
        role: None,
        order_id: None,
        state: None,
        tranche: None,
        price: None,
        filled: Some(Decimal::new(filled, 0)),
        limit: None,
    }
}

fn alpaca_order(order_id: &str, state: &str, legs: Vec<LegState>) -> OrderSnapshot {
    OrderSnapshot {
        native_id: Some(order_id.into()),
        order_id: order_id.into(),
        ref_id: None,
        state: state.into(),
        cancelable: !matches!(state, "filled" | "canceled"),
        legs,
        asked: None,
        why: None,
    }
}

/// Runs one pass per step at one-second steps from 14:37:00, failing on any halt.
async fn passes(
    journal: &Arc<MemJournal>,
    venue: &Arc<LaggingVenue>,
    steps: Vec<(Vec<OrderSnapshot>, Vec<InstrumentPosition>)>,
) -> Vec<Event> {
    passes_from(journal, venue, "2026-11-25T14:37:00Z", steps).await
}

async fn passes_from(
    journal: &Arc<MemJournal>,
    venue: &Arc<LaggingVenue>,
    start: &str,
    steps: Vec<(Vec<OrderSnapshot>, Vec<InstrumentPosition>)>,
) -> Vec<Event> {
    let ops: Arc<dyn ReconcileOps> = venue.clone();
    let halt = race_halt(journal);
    let start: jiff::Timestamp = start.parse().unwrap();
    for (i, (orders, positions)) in steps.into_iter().enumerate() {
        venue.set(orders, positions);
        let now = start + jiff::SignedDuration::from_secs(i as i64);
        let report = listed_pass(PAPER, journal, &ops, None, "tok", now, &halt)
            .await
            .unwrap();
        assert!(
            report.sum_breaches.is_empty(),
            "pass {i}: {:?}",
            report.sum_breaches
        );
    }
    journal.events_since(PAPER, None).await.unwrap()
}

fn net(events: &[Event], symbol: &str) -> Decimal {
    Projections::from_events(events).position(
        PAPER,
        &Instrument::Equity {
            symbol: symbol.into(),
        },
    )
}

fn adjusted(events: &[Event]) -> Vec<&EventKind> {
    events
        .iter()
        .map(|e| &e.kind)
        .filter(|k| matches!(k, EventKind::PositionAdjusted { .. }))
        .collect()
}

/// Measured on a paper account: a 3-share PFE limit fills 2, then 1. Two passes 0.27 s and
/// 0.67 s after the last fill read Alpaca's order at 2 of 3 while its position read 3; the
/// second confirmed the +1 as `QuantityExcess` and adopted it, and the order's own fill then
/// counted the same share again: Taji net 4 against Alpaca's 3. A gap our own working order
/// can still close is not a break while it works.
#[tokio::test]
async fn a_fill_the_order_read_lags_is_counted_once_not_adopted() {
    let journal = Arc::new(MemJournal::new());
    let o = "00000000-0000-4000-8000-000000000003";
    seed_recorded(
        &journal,
        r#"{"intent_id":"00000000-0000-4000-8000-000000000004","account":"alpaca_paper_test","source":"Human","ref_price":"100.00","ref_price_asof":"2026-11-25T14:38:02Z","kind":{"Order":{"instrument":{"Equity":{"symbol":"PFE"}},"side":"Buy","qty":"3","entry":{"Limit":"100.00"},"tif":"Day"}}}"#,
        o,
    )
    .await;
    let venue = Arc::new(LaggingVenue {
        orders: Mutex::default(),
        positions: Mutex::default(),
    });
    let px = Decimal::new(9995, 2);
    let partial = || {
        vec![alpaca_order(
            o,
            "partially_filled",
            vec![alpaca_leg("PFE", Side::Buy, o, 2, px)],
        )]
    };
    let events = passes(
        &journal,
        &venue,
        vec![
            (partial(), vec![leg_pos("PFE", 2)]),
            (partial(), vec![leg_pos("PFE", 3)]),
            (partial(), vec![leg_pos("PFE", 3)]),
            (partial(), vec![leg_pos("PFE", 3)]),
            (
                vec![alpaca_order(
                    o,
                    "filled",
                    vec![alpaca_leg("PFE", Side::Buy, o, 3, px)],
                )],
                vec![leg_pos("PFE", 3)],
            ),
        ],
    )
    .await;
    assert_eq!(net(&events, "PFE"), Decimal::new(3, 0));
    assert_eq!(adjusted(&events), Vec::<&EventKind>::new());
    assert!(events.iter().any(|e| matches!(
        &e.kind,
        EventKind::OrderTerminated {
            state: TerminalState::Filled,
            ..
        }
    )));
    assert!(
        open_breaks(&events).unwrap().is_empty(),
        "{:?}",
        open_breaks(&events)
    );
}

/// Measured on a paper account: a 1-share F bracket's entry fills and is journaled; its take
/// fills, and the pass 170 ms later reads the take still `new` while the
/// position reads flat. The bracket's working exits explain the gap: no adopt, and the pass
/// that reads the fill journals it once.
#[tokio::test]
async fn a_brackets_exit_fill_the_order_read_lags_is_counted_once() {
    let journal = Arc::new(MemJournal::new());
    let o = "00000000-0000-4000-8000-000000000005";
    let (take, stop) = (
        "00000000-0000-4000-8000-000000000006",
        "00000000-0000-4000-8000-000000000007",
    );
    seed_recorded(
        &journal,
        r#"{"intent_id":"00000000-0000-4000-8000-000000000008","account":"alpaca_paper_test","source":"Human","ref_price":"50.00","ref_price_asof":"2026-11-25T14:33:18Z","kind":{"Order":{"instrument":{"Equity":{"symbol":"F"}},"side":"Buy","qty":"1","entry":{"Limit":"50.00"},"exits":[{"qty":"1","take":"50.05","stop":{"price":"49.95"}}],"tif":"Day"}}}"#,
        o,
    )
    .await;
    let venue = Arc::new(LaggingVenue {
        orders: Mutex::default(),
        positions: Mutex::default(),
    });
    let bracket = |take_state: &str, take_filled: i64, stop_state: &str| {
        let entry = LegState {
            role: Some(taji_brokerage::LegRole::Entry),
            ..alpaca_leg("F", Side::Buy, o, 1, Decimal::new(5000, 2))
        };
        let member = |id: &str, state: &str, filled: i64, role, price| LegState {
            role: Some(role),
            order_id: Some(id.into()),
            state: Some(state.into()),
            price: Some(price),
            ..alpaca_leg("F", Side::Sell, id, filled, price)
        };
        vec![alpaca_order(
            o,
            "filled",
            vec![
                entry,
                member(
                    take,
                    take_state,
                    take_filled,
                    taji_brokerage::LegRole::Take,
                    Decimal::new(5005, 2),
                ),
                member(
                    stop,
                    stop_state,
                    0,
                    taji_brokerage::LegRole::Stop,
                    Decimal::new(4995, 2),
                ),
            ],
        )]
    };
    let events = passes(
        &journal,
        &venue,
        vec![
            (bracket("new", 0, "held"), vec![leg_pos("F", 1)]),
            (bracket("new", 0, "held"), vec![]),
            (bracket("new", 0, "held"), vec![]),
            (bracket("new", 0, "held"), vec![]),
            (bracket("filled", 1, "canceled"), vec![]),
        ],
    )
    .await;
    assert_eq!(net(&events, "F"), Decimal::ZERO);
    assert_eq!(adjusted(&events), Vec::<&EventKind>::new());
    let fills: Vec<(String, Decimal, Decimal)> = events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::LegFilled {
                execution_id,
                quantity,
                price,
                ..
            } => Some((execution_id.clone(), *quantity, *price)),
            _ => None,
        })
        .collect();
    assert_eq!(
        fills,
        vec![
            (o.to_string(), Decimal::ONE, Decimal::new(5000, 2)),
            (take.to_string(), Decimal::ONE, Decimal::new(5005, 2)),
        ]
    );
    assert!(open_breaks(&events).unwrap().is_empty());
}

/// A GTC bracket on 10 F rests its exits after the entry filled; the person sells 2 in the
/// venue's own app. The exits' room covers the gap, but no fill of ours is coming: past the
/// read-lag bound the break confirms and adopts, rather than waiting weeks for the bracket.
#[tokio::test]
async fn a_gap_our_working_exits_could_cover_confirms_past_the_read_lag() {
    let journal = Arc::new(MemJournal::new());
    let o = "gtc-bracket";
    seed_recorded(
        &journal,
        r#"{"intent_id":"00000000-0000-4000-8000-000000000009","account":"alpaca_paper_test","source":"Human","ref_price":"50.00","ref_price_asof":"2026-11-25T14:00:00Z","kind":{"Order":{"instrument":{"Equity":{"symbol":"F"}},"side":"Buy","qty":"10","entry":{"Limit":"50.00"},"exits":[{"qty":"10","take":"13","stop":{"price":"11"}}],"tif":"Gtc"}}}"#,
        o,
    )
    .await;
    let venue = Arc::new(LaggingVenue {
        orders: Mutex::default(),
        positions: Mutex::default(),
    });
    let bracket = || {
        let member = |id: &str, state: &str, role, price| LegState {
            role: Some(role),
            order_id: Some(id.into()),
            state: Some(state.into()),
            price: Some(price),
            ..alpaca_leg("F", Side::Sell, id, 0, price)
        };
        vec![alpaca_order(
            o,
            "filled",
            vec![
                LegState {
                    role: Some(taji_brokerage::LegRole::Entry),
                    ..alpaca_leg("F", Side::Buy, o, 10, Decimal::new(5000, 2))
                },
                member(
                    "gtc-take",
                    "new",
                    taji_brokerage::LegRole::Take,
                    Decimal::new(13, 0),
                ),
                member(
                    "gtc-stop",
                    "held",
                    taji_brokerage::LegRole::Stop,
                    Decimal::new(11, 0),
                ),
            ],
        )]
    };
    let mut steps = vec![(bracket(), vec![leg_pos("F", 10)])];
    steps.extend((0..8).map(|_| (bracket(), vec![leg_pos("F", 8)])));
    let events = passes(&journal, &venue, steps).await;
    assert_eq!(net(&events, "F"), Decimal::new(8, 0));
    assert!(open_breaks(&events).unwrap().is_empty());
}

/// A reprice, measured on a paper account: a 3-share PFE buy fills 2 and
/// the replacement reports them again, as the Alpaca adapter spells a carried fill:
/// an execution named for the replaced order, at its price. A pass journaled the 2 under the
/// replaced order before the reprice, so the replacement's leg holds no credit for them: net 3,
/// no adopt, each share once.
#[tokio::test]
async fn a_replacements_carried_fill_on_file_under_the_replaced_order_counts_once() {
    reprice(true).await;
}

/// The same reprice with no pass between the fill and the replace: the 2 reach the journal
/// only off the replacement, for the intent, at the replaced order's price.
#[tokio::test]
async fn a_replacements_carried_fill_no_pass_saw_is_journaled_once() {
    reprice(false).await;
}

async fn reprice(pass_before: bool) {
    let journal = Arc::new(MemJournal::new());
    let (old, new) = (
        "00000000-0000-4000-8000-000000000001",
        "00000000-0000-4000-8000-000000000002",
    );
    let intent_id = seed_recorded(
        &journal,
        r#"{"intent_id":"00000000-0000-4000-8000-000000000010","account":"alpaca_paper_test","source":"Human","ref_price":"100.10","ref_price_asof":"2026-11-25T15:16:43Z","kind":{"Order":{"instrument":{"Equity":{"symbol":"PFE"}},"side":"Buy","qty":"3","entry":{"Limit":"100.10"},"tif":"Day"}}}"#,
        old,
    )
    .await;
    let venue = Arc::new(LaggingVenue {
        orders: Mutex::default(),
        positions: Mutex::default(),
    });
    let carried_px = Decimal::new(10005, 2);
    if pass_before {
        passes_from(
            &journal,
            &venue,
            "2026-11-25T15:16:44Z",
            vec![(
                vec![alpaca_order(
                    old,
                    "partially_filled",
                    vec![alpaca_leg("PFE", Side::Buy, old, 2, carried_px)],
                )],
                vec![leg_pos("PFE", 2)],
            )],
        )
        .await;
    }
    journal
        .append_money(&[NewEvent::new(
            PAPER,
            "2026-11-25T15:16:45.35Z".parse().unwrap(),
            EventKind::OrderReplaced {
                intent_id,
                old_order_id: old.into(),
                new_order_id: new.into(),
                new_ref: None,
                basis: 0,
                limit_price: Some(Decimal::new(9990, 2)),
                stop_price: None,
                broker: "alpaca".into(),
            },
        )])
        .await
        .unwrap();
    let replacement = |state: &str, own: i64| {
        let mut leg = alpaca_leg("PFE", Side::Buy, old, 2, carried_px);
        leg.executions
            .extend(alpaca_leg("PFE", Side::Buy, new, own, Decimal::new(9990, 2)).executions);
        leg.filled = Some(Decimal::new(2 + own, 0));
        vec![alpaca_order(new, state, vec![leg])]
    };
    let events = passes_from(
        &journal,
        &venue,
        "2026-11-25T15:16:46Z",
        vec![
            (replacement("partially_filled", 0), vec![leg_pos("PFE", 2)]),
            (replacement("partially_filled", 0), vec![leg_pos("PFE", 2)]),
            (replacement("partially_filled", 0), vec![leg_pos("PFE", 2)]),
            (replacement("filled", 1), vec![leg_pos("PFE", 3)]),
            (replacement("filled", 1), vec![leg_pos("PFE", 3)]),
        ],
    )
    .await;
    assert_eq!(net(&events, "PFE"), Decimal::new(3, 0));
    assert_eq!(adjusted(&events), Vec::<&EventKind>::new());
    let fills: Vec<(uuid::Uuid, String, Decimal, Decimal)> = events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::LegFilled {
                intent_id,
                execution_id,
                quantity,
                price,
                ..
            } => Some((*intent_id, execution_id.clone(), *quantity, *price)),
            _ => None,
        })
        .collect();
    assert_eq!(
        fills,
        vec![
            (intent_id, old.to_string(), Decimal::TWO, carried_px),
            (
                intent_id,
                new.to_string(),
                Decimal::ONE,
                Decimal::new(9990, 2)
            ),
        ]
    );
    assert!(open_breaks(&events).unwrap().is_empty());
}

/// One pass over `venue` set to `orders` and `positions`; the journal after it.
async fn compared_pass(
    journal: &Arc<MemJournal>,
    venue: &Arc<LaggingVenue>,
    at: &str,
    orders: Vec<OrderSnapshot>,
    positions: Vec<InstrumentPosition>,
) -> Vec<Event> {
    venue.set(orders, positions);
    let ops: Arc<dyn ReconcileOps> = venue.clone();
    let report = listed_pass(
        PAPER,
        journal,
        &ops,
        None,
        "tok",
        at.parse().unwrap(),
        &race_halt(journal),
    )
    .await
    .unwrap();
    assert!(clean(&report.findings), "{at}: {:?}", report.findings);
    journal.events_since(PAPER, None).await.unwrap()
}

fn corrections(events: &[Event]) -> Vec<(String, String, Decimal)> {
    (events.iter())
        .filter_map(|e| match &e.kind {
            EventKind::FillCorrected {
                execution_id,
                replaces,
                quantity,
                ..
            } => Some((execution_id.clone(), replaces.clone(), *quantity)),
            _ => None,
        })
        .collect()
}

fn fills(events: &[Event]) -> Vec<(String, Decimal)> {
    (events.iter())
        .filter_map(|e| match &e.kind {
            EventKind::LegFilled {
                execution_id,
                quantity,
                ..
            } => Some((execution_id.clone(), *quantity)),
            _ => None,
        })
        .collect()
}

/// A venue that lowers a closed order's cumulative (a bust, FIX ExecType H/G) is
/// booked as a correction to its number, the pass stays `Compared`, and another
/// closed order's late fill in that pass is journaled; the cumulative growing back books a
/// growth under an id no earlier row carries.
#[tokio::test]
async fn a_lower_venue_cumulative_is_booked_as_a_correction() {
    let journal = Arc::new(MemJournal::new());
    let (a, b) = (
        "00000000-0000-4000-8000-000000000011",
        "00000000-0000-4000-8000-000000000012",
    );
    seed_recorded(
        &journal,
        r#"{"intent_id":"00000000-0000-4000-8000-000000000013","account":"alpaca_paper_test","source":"Human","ref_price":"100.00","ref_price_asof":"2026-11-25T14:36:00Z","kind":{"Order":{"instrument":{"Equity":{"symbol":"PFE"}},"side":"Buy","qty":"4","entry":{"Limit":"100.00"},"tif":"Day"}}}"#,
        a,
    )
    .await;
    seed_recorded(
        &journal,
        r#"{"intent_id":"00000000-0000-4000-8000-000000000014","account":"alpaca_paper_test","source":"Human","ref_price":"50.00","ref_price_asof":"2026-11-25T14:36:00Z","kind":{"Order":{"instrument":{"Equity":{"symbol":"F"}},"side":"Buy","qty":"2","entry":{"Limit":"50.00"},"tif":"Day"}}}"#,
        b,
    )
    .await;
    let venue = Arc::new(LaggingVenue {
        orders: Mutex::default(),
        positions: Mutex::default(),
    });
    let px = Decimal::new(9995, 2);
    let pfe = |state: &str, filled: i64| {
        alpaca_order(a, state, vec![alpaca_leg("PFE", Side::Buy, a, filled, px)])
    };
    let f = |state: &str, filled: i64| {
        alpaca_order(
            b,
            state,
            vec![alpaca_leg("F", Side::Buy, b, filled, Decimal::new(5000, 2))],
        )
    };

    compared_pass(
        &journal,
        &venue,
        "2026-11-25T14:37:00Z",
        vec![pfe("partially_filled", 3), f("canceled", 0)],
        vec![leg_pos("PFE", 3)],
    )
    .await;
    let events = compared_pass(
        &journal,
        &venue,
        "2026-11-25T14:37:01Z",
        vec![pfe("filled", 4), f("canceled", 0)],
        vec![leg_pos("PFE", 4)],
    )
    .await;
    assert_eq!(
        fills(&events),
        vec![
            (a.to_string(), Decimal::new(3, 0)),
            (format!("{a}@4"), Decimal::ONE)
        ]
    );

    // Both orders are closed: `b` now reports a fill that raced its cancel.
    let bust = vec![pfe("filled", 3), f("canceled", 1)];
    let held = vec![leg_pos("PFE", 3), leg_pos("F", 1)];
    let events = compared_pass(
        &journal,
        &venue,
        "2026-11-25T14:37:02Z",
        bust.clone(),
        held.clone(),
    )
    .await;
    assert_eq!(
        corrections(&events),
        vec![(format!("{a}@3~2"), format!("{a}@4"), Decimal::ZERO)]
    );
    assert_eq!(net(&events, "PFE"), Decimal::new(3, 0));
    assert_eq!(
        fills(&events).last(),
        Some(&(b.to_string(), Decimal::ONE)),
        "the other order's fill is journaled in the same pass"
    );
    assert_eq!(net(&events, "F"), Decimal::ONE);
    let after = compared_pass(&journal, &venue, "2026-11-25T14:37:03Z", bust, held).await;
    assert_eq!(
        after.len(),
        events.len(),
        "a repeat of the bust owes nothing"
    );

    let events = compared_pass(
        &journal,
        &venue,
        "2026-11-25T14:37:04Z",
        vec![pfe("filled", 4), f("canceled", 1)],
        vec![leg_pos("PFE", 4), leg_pos("F", 1)],
    )
    .await;
    assert_eq!(
        fills(&events).last(),
        Some(&(format!("{a}@4~3"), Decimal::ONE)),
        "the growth back to 4 takes an id no earlier row carries"
    );
    assert_eq!(net(&events, "PFE"), Decimal::new(4, 0));
    assert_eq!(adjusted(&events), Vec::<&EventKind>::new());
    assert!(open_breaks(&events).unwrap().is_empty());
}

/// A cumulative venue's whole bust lists no execution, only the leg's cumulative
/// at 0: every chain of the order is corrected to 0, the pass stays `Compared`,
/// and a never-filled order beside it gains no row.
#[tokio::test]
async fn a_whole_bust_lists_no_execution_and_is_booked() {
    let journal = Arc::new(MemJournal::new());
    let (a, b) = (
        "00000000-0000-4000-8000-000000000011",
        "00000000-0000-4000-8000-000000000012",
    );
    seed_recorded(
        &journal,
        r#"{"intent_id":"00000000-0000-4000-8000-000000000013","account":"alpaca_paper_test","source":"Human","ref_price":"100.00","ref_price_asof":"2026-11-25T14:36:00Z","kind":{"Order":{"instrument":{"Equity":{"symbol":"PFE"}},"side":"Buy","qty":"4","entry":{"Limit":"100.00"},"tif":"Day"}}}"#,
        a,
    )
    .await;
    seed_recorded(
        &journal,
        r#"{"intent_id":"00000000-0000-4000-8000-000000000014","account":"alpaca_paper_test","source":"Human","ref_price":"50.00","ref_price_asof":"2026-11-25T14:36:00Z","kind":{"Order":{"instrument":{"Equity":{"symbol":"F"}},"side":"Buy","qty":"2","entry":{"Limit":"50.00"},"tif":"Day"}}}"#,
        b,
    )
    .await;
    let venue = Arc::new(LaggingVenue {
        orders: Mutex::default(),
        positions: Mutex::default(),
    });
    let px = Decimal::new(9995, 2);
    let pfe = |state: &str, filled: i64| {
        alpaca_order(a, state, vec![alpaca_leg("PFE", Side::Buy, a, filled, px)])
    };
    let f = |state: &str, filled: i64| {
        alpaca_order(
            b,
            state,
            vec![alpaca_leg("F", Side::Buy, b, filled, Decimal::new(5000, 2))],
        )
    };

    compared_pass(
        &journal,
        &venue,
        "2026-11-25T14:37:00Z",
        vec![pfe("partially_filled", 3), f("canceled", 0)],
        vec![leg_pos("PFE", 3)],
    )
    .await;
    compared_pass(
        &journal,
        &venue,
        "2026-11-25T14:37:01Z",
        vec![pfe("filled", 4), f("canceled", 0)],
        vec![leg_pos("PFE", 4)],
    )
    .await;

    let bust = vec![pfe("canceled", 0), f("canceled", 0)];
    let events = compared_pass(
        &journal,
        &venue,
        "2026-11-25T14:37:02Z",
        bust.clone(),
        vec![],
    )
    .await;
    assert_eq!(
        corrections(&events),
        vec![
            (format!("{a}@0~2"), format!("{a}@4"), Decimal::ZERO),
            (format!("{a}@0~3"), a.to_string(), Decimal::ZERO),
        ]
    );
    assert_eq!(net(&events, "PFE"), Decimal::ZERO);
    assert!(
        !(events.iter()).any(|e| matches!(&e.kind,
            EventKind::FillCorrected { order_id, .. } | EventKind::LegFilled { order_id, .. }
                if order_id == b)),
        "the never-filled order gains no fill row"
    );
    assert!(
        (events.iter()).any(|e| matches!(&e.kind,
            EventKind::OrderTerminated { order_id, state: TerminalState::Canceled, .. }
                if order_id == b)),
        "the never-filled order ends canceled"
    );
    assert_eq!(adjusted(&events), Vec::<&EventKind>::new());
    assert!(open_breaks(&events).unwrap().is_empty());
    let after = compared_pass(&journal, &venue, "2026-11-25T14:37:03Z", bust, vec![]).await;
    assert_eq!(
        after.len(),
        events.len(),
        "a repeat of the bust owes nothing"
    );
}

/// Order `a`, PFE 4, at a per-execution venue that stated each leg's cumulative:
/// `E1` and `E2` (2 + 2) booked over two passes, the order then filled.
async fn two_executions_booked() -> (Arc<MemJournal>, Arc<LaggingVenue>) {
    let journal = Arc::new(MemJournal::new());
    seed_recorded(
        &journal,
        r#"{"intent_id":"00000000-0000-4000-8000-000000000013","account":"alpaca_paper_test","source":"Human","ref_price":"100.00","ref_price_asof":"2026-11-25T14:36:00Z","kind":{"Order":{"instrument":{"Equity":{"symbol":"PFE"}},"side":"Buy","qty":"4","entry":{"Limit":"100.00"},"tif":"Day"}}}"#,
        EXEC_ORDER,
    )
    .await;
    let venue = Arc::new(LaggingVenue {
        orders: Mutex::default(),
        positions: Mutex::default(),
    });
    compared_pass(
        &journal,
        &venue,
        "2026-11-25T14:37:00Z",
        per_execution("partially_filled", 2, &["E1"]),
        vec![leg_pos("PFE", 2)],
    )
    .await;
    compared_pass(
        &journal,
        &venue,
        "2026-11-25T14:37:01Z",
        per_execution("filled", 4, &["E1", "E2"]),
        vec![leg_pos("PFE", 4)],
    )
    .await;
    (journal, venue)
}

const EXEC_ORDER: &str = "00000000-0000-4000-8000-000000000011";

/// [`EXEC_ORDER`] stating `filled` and listing 2 under each of `listed`.
fn per_execution(state: &str, filled: i64, listed: &[&str]) -> Vec<OrderSnapshot> {
    let mut leg = leg_state_no_execs("PFE", Side::Buy);
    leg.executions = (listed.iter())
        .map(|id| Execution {
            corrects: None,
            price: Decimal::new(9995, 2),
            quantity: Decimal::TWO,
            timestamp: "2026-11-25T14:37:00Z".into(),
            execution_id: Some((*id).into()),
            fee: None,
            fee_in_kind: None,
        })
        .collect();
    leg.filled = Some(Decimal::new(filled, 0));
    vec![alpaca_order(EXEC_ORDER, state, vec![leg])]
}

/// A per-execution venue's cumulative that equals what it still lists busts the
/// execution it stopped listing: corrected to 0, the pass `Compared`.
#[tokio::test]
async fn a_per_execution_venue_busts_the_execution_it_stops_listing() {
    let (journal, venue) = two_executions_booked().await;
    let bust = per_execution("filled", 2, &["E1"]);
    let events = compared_pass(
        &journal,
        &venue,
        "2026-11-25T14:37:02Z",
        bust.clone(),
        vec![leg_pos("PFE", 2)],
    )
    .await;
    assert_eq!(
        corrections(&events),
        vec![("E2@0~1".to_string(), "E2".to_string(), Decimal::ZERO)]
    );
    assert_eq!(net(&events, "PFE"), Decimal::TWO);
    assert_eq!(adjusted(&events), Vec::<&EventKind>::new());
    assert!(open_breaks(&events).unwrap().is_empty());
    let after = compared_pass(
        &journal,
        &venue,
        "2026-11-25T14:37:03Z",
        bust,
        vec![leg_pos("PFE", 2)],
    )
    .await;
    assert_eq!(
        after.len(),
        events.len(),
        "a repeat of the bust owes nothing"
    );
}

/// One listing of an order for 10 whose `X.1` for 10 is booked: its executions
/// `(id, corrects, quantity)`, the leg's `filled`, the position the venue holds.
type Relisted<'a> = (&'a [(&'a str, Option<&'a str>, i64)], i64, i64);

/// The rows v0.5.4 journals over its two passes that list `X.2` correcting
/// `X.1` from 10 to `quantity`, under a `filled` of 10.
fn corrected_by_v054(quantity: i64) -> [NewEvent; 3] {
    let ts: jiff::Timestamp = "2026-11-25T14:37:01Z".parse().unwrap();
    let intent_id: uuid::Uuid = "00000000-0000-4000-8000-000000000013".parse().unwrap();
    let left = 10 - quantity;
    let corrected = |id: String, quantity: i64| EventKind::FillCorrected {
        intent_id,
        broker: "alpaca".into(),
        order_id: EXEC_ORDER.into(),
        execution_id: id,
        replaces: "X.1".into(),
        price: Decimal::new(9995, 2),
        quantity: Decimal::from(quantity),
        fee: None,
    };
    [
        corrected("X.2".into(), quantity),
        corrected(format!("X.1@{left}~1"), left),
        EventKind::LegFilled {
            intent_id,
            broker: "alpaca".into(),
            order_id: EXEC_ORDER.into(),
            instrument_id: "PFE".into(),
            side: Side::Buy,
            price: Decimal::new(9995, 2),
            quantity: Decimal::from(quantity),
            fee: None,
            fee_in_kind: None,
            execution_id: format!("X.2@{quantity}"),
            fill_source: FillSource::ReconcilerDiscovery,
            role: None,
            tranche: None,
        },
    ]
    .map(|kind| NewEvent::new(PAPER, ts, kind))
}

/// A per-execution venue's correction (IB: the same id, a higher suffix) is
/// booked once on the pass that first lists it and on each after, whichever
/// execution of its chain it names: the first, or, relaunched since, the one
/// listed then. Each listing is read twice; the book reads what the venue holds, and,
/// with nothing in flight, each fill's fee once.
#[tokio::test]
async fn a_corrected_execution_is_booked_once_on_every_pass() {
    const TO_2: Relisted = (&[("X.2", Some("X.1"), 10)], 10, 10);
    const TO_3: Relisted = (&[("X.3", Some("X.1"), 10)], 10, 10);
    const ONLY_2: Relisted = (&[("X.2", None, 10)], 10, 10);
    const TO_3_FROM_2: Relisted = (&[("X.3", Some("X.2"), 10)], 10, 10);
    const TO_4_FROM_2: Relisted = (&[("X.4", Some("X.2"), 10)], 10, 10);
    const BESIDE_ONE_IN_FLIGHT: Relisted = (&[("X.2", Some("X.1"), 10)], 20, 20);
    let cases: [(&str, Option<i64>, &[Relisted]); 17] = [
        ("one", None, &[TO_2]),
        ("two", None, &[TO_2, TO_3]),
        ("relaunched before it", None, &[ONLY_2]),
        ("relaunched between two", None, &[TO_2, ONLY_2, TO_3_FROM_2]),
        (
            "two since a relaunch, then one after another",
            None,
            &[
                TO_2,
                ONLY_2,
                TO_3_FROM_2,
                TO_4_FROM_2,
                (&[("X.4", None, 10)], 10, 10),
                (&[("X.5", Some("X.4"), 10)], 10, 10),
            ],
        ),
        (
            "to less, then to more",
            None,
            &[(&[("X.2", Some("X.1"), 6)], 6, 6), TO_3],
        ),
        ("to nothing", None, &[(&[("X.2", Some("X.1"), 0)], 0, 0)]),
        (
            "to less, then again beside a second fill",
            None,
            &[
                (&[("X.2", Some("X.1"), 6)], 6, 6),
                (&[("X.2", Some("X.1"), 6), ("Y.1", None, 4)], 10, 10),
                (&[("X.3", Some("X.1"), 5), ("Y.1", None, 4)], 9, 9),
            ],
        ),
        (
            "the same, then to more",
            None,
            &[TO_2, (&[("X.3", Some("X.1"), 12)], 12, 12)],
        ),
        (
            "to nothing, then a second fill",
            None,
            &[
                (&[("X.2", Some("X.1"), 0)], 0, 0),
                (&[("X.2", Some("X.1"), 0), ("Y.1", None, 10)], 10, 10),
            ],
        ),
        (
            "beside one in flight, then to more",
            None,
            &[
                BESIDE_ONE_IN_FLIGHT,
                (&[("X.2", Some("X.1"), 10), ("Y.1", None, 10)], 20, 20),
                (&[("X.3", Some("X.1"), 12), ("Y.1", None, 10)], 22, 22),
            ],
        ),
        (
            "beside one in flight, corrected before it lands",
            None,
            &[
                BESIDE_ONE_IN_FLIGHT,
                (
                    &[("X.2", Some("X.1"), 10), ("Y.2", Some("Y.1"), 12)],
                    22,
                    22,
                ),
            ],
        ),
        (
            "no execution listed before it",
            None,
            &[(&[], 10, 10), TO_2],
        ),
        (
            "taken out, put back, corrected",
            None,
            &[(&[], 0, 0), (&[("X.1", None, 10)], 10, 10), TO_2],
        ),
        ("one booked by v0.5.4", Some(10), &[TO_2, TO_3]),
        (
            "one booked by v0.5.4, relaunched",
            Some(10),
            &[ONLY_2, TO_3_FROM_2],
        ),
        (
            "to less, booked by v0.5.4",
            Some(6),
            &[(&[("X.2", Some("X.1"), 6)], 6, 6)],
        ),
    ];
    for (case, from_v054, listings) in cases {
        let journal = Arc::new(MemJournal::new());
        seed_recorded(
            &journal,
            r#"{"intent_id":"00000000-0000-4000-8000-000000000013","account":"alpaca_paper_test","source":"Human","ref_price":"100.00","ref_price_asof":"2026-11-25T14:36:00Z","kind":{"Order":{"instrument":{"Equity":{"symbol":"PFE"}},"side":"Buy","qty":"40","entry":{"Limit":"100.00"},"tif":"Day"}}}"#,
            EXEC_ORDER,
        )
        .await;
        let venue = Arc::new(LaggingVenue {
            orders: Mutex::default(),
            positions: Mutex::default(),
        });
        let booked: Relisted = (&[("X.1", None, 10)], 10, 10);
        for (i, &(executions, filled, held)) in [&[booked], listings].concat().iter().enumerate() {
            if let (1, Some(quantity)) = (i, from_v054) {
                let rows = corrected_by_v054(quantity);
                journal.append_money(&rows).await.unwrap();
            }
            let mut leg = leg_state_no_execs("PFE", Side::Buy);
            leg.filled = Some(Decimal::from(filled));
            leg.executions = (executions.iter())
                .map(|(id, corrects, quantity)| Execution {
                    corrects: corrects.map(str::to_string),
                    price: Decimal::new(9995, 2),
                    quantity: Decimal::from(*quantity),
                    timestamp: "2026-11-25T14:37:00Z".into(),
                    execution_id: Some((*id).into()),
                    fee: Some(Decimal::ONE),
                    fee_in_kind: None,
                })
                .collect();
            let order = alpaca_order(EXEC_ORDER, "filled", vec![leg]);
            let position = (held != 0).then(|| leg_pos("PFE", held));
            for pass in 0..2 {
                let events = compared_pass(
                    &journal,
                    &venue,
                    &format!("2026-11-25T14:37:{:02}Z", 2 * i + pass),
                    vec![order.clone()],
                    position.clone().into_iter().collect(),
                )
                .await;
                let at = format!("{case}: listing {i}, pass {pass}");
                assert_eq!(net(&events, "PFE"), Decimal::from(held), "{at}");
                assert_eq!(adjusted(&events), Vec::<&EventKind>::new(), "{at}");
                assert!(open_breaks(&events).unwrap().is_empty(), "{at}");
                let listed = executions
                    .iter()
                    .map(|(.., quantity)| quantity)
                    .sum::<i64>();
                if from_v054.is_none() && listed == filled {
                    let fees = (stadium::event::corrected(&events).iter())
                        .filter_map(|e| match &e.kind {
                            EventKind::LegFilled { fee, .. } => *fee,
                            _ => None,
                        })
                        .sum::<Decimal>();
                    assert_eq!(fees, Decimal::from(executions.len()), "{at}: fees");
                }
            }
        }
    }
}

/// An execution the venue no longer lists under a cumulative that still counts
/// it (aged out of its executions window) is no bust and reserves nothing; nor
/// does a cumulative its listed executions still match.
#[tokio::test]
async fn a_per_execution_venue_listing_less_than_its_cumulative_books_nothing() {
    let (journal, venue) = two_executions_booked().await;
    let before = journal.events_since(PAPER, None).await.unwrap().len();
    for (at, listed) in [
        ("2026-11-25T14:37:02Z", &["E2"][..]),
        ("2026-11-25T14:37:03Z", &["E1", "E2"][..]),
    ] {
        let events = compared_pass(
            &journal,
            &venue,
            at,
            per_execution("filled", 4, listed),
            vec![leg_pos("PFE", 4)],
        )
        .await;
        assert_eq!(events.len(), before, "{listed:?} owes nothing");
    }
}

/// An order the venue no longer lists at all is no evidence of a bust: nothing
/// is corrected and the pass is `Compared`.
#[tokio::test]
async fn an_order_the_venue_stops_listing_corrects_nothing() {
    let (journal, venue) = two_executions_booked().await;
    let events = compared_pass(
        &journal,
        &venue,
        "2026-11-25T14:39:00Z",
        vec![],
        vec![leg_pos("PFE", 4)],
    )
    .await;
    assert_eq!(corrections(&events), Vec::new());
    assert_eq!(net(&events, "PFE"), Decimal::new(4, 0));
}

/// Order `a`, PFE 6, at a cumulative venue that withholds the execution of a
/// fill it states no price for (Robinhood).
fn unpriced(state: &str, filled: i64, priced: bool) -> Vec<OrderSnapshot> {
    let mut leg = alpaca_leg("PFE", Side::Buy, EXEC_ORDER, filled, Decimal::new(9995, 2));
    if !priced {
        leg.executions.clear();
    }
    vec![alpaca_order(EXEC_ORDER, state, vec![leg])]
}

async fn seeded_six() -> (Arc<MemJournal>, Arc<LaggingVenue>) {
    let journal = Arc::new(MemJournal::new());
    seed_recorded(
        &journal,
        r#"{"intent_id":"00000000-0000-4000-8000-000000000013","account":"alpaca_paper_test","source":"Human","ref_price":"100.00","ref_price_asof":"2026-11-25T14:36:00Z","kind":{"Order":{"instrument":{"Equity":{"symbol":"PFE"}},"side":"Buy","qty":"6","entry":{"Limit":"100.00"},"tif":"Day"}}}"#,
        EXEC_ORDER,
    )
    .await;
    let venue = Arc::new(LaggingVenue {
        orders: Mutex::default(),
        positions: Mutex::default(),
    });
    (journal, venue)
}

/// A cumulative lowered with no price is a correction, which keeps the booked
/// price: booked 6, stated 4, one `FillCorrected` to 4, the pass `Compared`.
#[tokio::test]
async fn an_unpriced_lower_cumulative_is_booked_as_a_correction() {
    let (journal, venue) = seeded_six().await;
    compared_pass(
        &journal,
        &venue,
        "2026-11-25T14:37:00Z",
        unpriced("filled", 6, true),
        vec![leg_pos("PFE", 6)],
    )
    .await;
    let events = compared_pass(
        &journal,
        &venue,
        "2026-11-25T14:37:01Z",
        unpriced("filled", 4, false),
        vec![leg_pos("PFE", 4)],
    )
    .await;
    assert_eq!(
        corrections(&events),
        vec![(
            format!("{EXEC_ORDER}@4~1"),
            EXEC_ORDER.to_string(),
            Decimal::new(4, 0)
        )]
    );
    assert_eq!(net(&events, "PFE"), Decimal::new(4, 0));
    assert_eq!(adjusted(&events), Vec::<&EventKind>::new());
    assert!(open_breaks(&events).unwrap().is_empty());
}

/// A cumulative grown with no price books nothing until the venue prices it:
/// the growth is our own fill in flight, credited, and the pass `Compared`.
#[tokio::test]
async fn an_unpriced_higher_cumulative_waits_for_its_price() {
    let (journal, venue) = seeded_six().await;
    compared_pass(
        &journal,
        &venue,
        "2026-11-25T14:37:00Z",
        unpriced("partially_filled", 4, true),
        vec![leg_pos("PFE", 4)],
    )
    .await;
    let events = compared_pass(
        &journal,
        &venue,
        "2026-11-25T14:37:01Z",
        unpriced("filled", 6, false),
        vec![leg_pos("PFE", 6)],
    )
    .await;
    assert_eq!(corrections(&events), Vec::new());
    assert_eq!(
        fills(&events),
        vec![(EXEC_ORDER.to_string(), Decimal::new(4, 0))],
        "no fill is booked without its price"
    );
    let events = compared_pass(
        &journal,
        &venue,
        "2026-11-25T14:37:02Z",
        unpriced("filled", 6, true),
        vec![leg_pos("PFE", 6)],
    )
    .await;
    assert_eq!(
        fills(&events).last(),
        Some(&(format!("{EXEC_ORDER}@6"), Decimal::TWO)),
        "the priced growth is booked"
    );
    assert_eq!(net(&events, "PFE"), Decimal::new(6, 0));
    assert!(open_breaks(&events).unwrap().is_empty());
}

/// A lone order, filled and closed, that the venue busts to 0 is corrected on the
/// next pass: no other item is open, and the listing is still read.
#[tokio::test]
async fn a_lone_filled_orders_bust_is_booked() {
    let journal = Arc::new(MemJournal::new());
    let a = "00000000-0000-4000-8000-000000000011";
    seed_recorded(
        &journal,
        r#"{"intent_id":"00000000-0000-4000-8000-000000000013","account":"alpaca_paper_test","source":"Human","ref_price":"100.00","ref_price_asof":"2026-11-25T14:36:00Z","kind":{"Order":{"instrument":{"Equity":{"symbol":"PFE"}},"side":"Buy","qty":"4","entry":{"Limit":"100.00"},"tif":"Day"}}}"#,
        a,
    )
    .await;
    let venue = Arc::new(LaggingVenue {
        orders: Mutex::default(),
        positions: Mutex::default(),
    });
    let pfe = |state: &str, filled: i64| {
        vec![alpaca_order(
            a,
            state,
            vec![alpaca_leg(
                "PFE",
                Side::Buy,
                a,
                filled,
                Decimal::new(9995, 2),
            )],
        )]
    };
    compared_pass(
        &journal,
        &venue,
        "2026-11-25T14:37:00Z",
        pfe("filled", 4),
        vec![leg_pos("PFE", 4)],
    )
    .await;
    let events = compared_pass(
        &journal,
        &venue,
        "2026-11-25T14:37:01Z",
        pfe("canceled", 0),
        vec![],
    )
    .await;
    assert_eq!(
        corrections(&events),
        vec![(format!("{a}@0~1"), a.to_string(), Decimal::ZERO)]
    );
    assert_eq!(net(&events, "PFE"), Decimal::ZERO);
    assert!(open_breaks(&events).unwrap().is_empty());
}

/// The order's state as the read model folds it: its rows, each correction applied by the fold.
fn folded(events: &[Event], intent: uuid::Uuid, qty: i64, symbol: &str) -> OrderState {
    let kinds: Vec<EventKind> = (events.iter())
        .filter(|e| stadium::event::index_keys(&e.kind).ref_intent_id == Some(intent))
        .map(|e| e.kind.clone())
        .collect();
    let ratios = BTreeMap::from([(symbol.to_string(), 1)]);
    OrderLifecycle::fold(Decimal::new(qty, 0), &ratios, &kinds, false).state
}

/// A filled order whose fills the venue busts is filled no longer: busted to 0
/// it reads `Canceled`, busted to part `TerminalPartial`, as FIX keeps an ended
/// order's done status at its lowered CumQty after a Trade Cancel.
#[tokio::test]
async fn a_busted_filled_order_reads_what_is_left() {
    let journal = Arc::new(MemJournal::new());
    let (a, b, c) = (
        "00000000-0000-4000-8000-000000000021",
        "00000000-0000-4000-8000-000000000022",
        "00000000-0000-4000-8000-000000000025",
    );
    let whole = seed_recorded(
        &journal,
        r#"{"intent_id":"00000000-0000-4000-8000-000000000023","account":"alpaca_paper_test","source":"Human","ref_price":"100.00","ref_price_asof":"2026-11-25T14:36:00Z","kind":{"Order":{"instrument":{"Equity":{"symbol":"PFE"}},"side":"Buy","qty":"4","entry":{"Limit":"100.00"},"tif":"Day"}}}"#,
        a,
    )
    .await;
    let part = seed_recorded(
        &journal,
        r#"{"intent_id":"00000000-0000-4000-8000-000000000024","account":"alpaca_paper_test","source":"Human","ref_price":"50.00","ref_price_asof":"2026-11-25T14:36:00Z","kind":{"Order":{"instrument":{"Equity":{"symbol":"F"}},"side":"Buy","qty":"10","entry":{"Limit":"50.00"},"tif":"Day"}}}"#,
        b,
    )
    .await;
    seed_recorded(
        &journal,
        r#"{"intent_id":"00000000-0000-4000-8000-000000000026","account":"alpaca_paper_test","source":"Human","ref_price":"75.00","ref_price_asof":"2026-11-25T14:36:00Z","kind":{"Order":{"instrument":{"Equity":{"symbol":"T"}},"side":"Buy","qty":"1","entry":{"Limit":"75.00"},"tif":"Day"}}}"#,
        c,
    )
    .await;
    let working = || {
        alpaca_order(
            c,
            "new",
            vec![alpaca_leg("T", Side::Buy, c, 0, Decimal::ZERO)],
        )
    };
    let venue = Arc::new(LaggingVenue {
        orders: Mutex::default(),
        positions: Mutex::default(),
    });
    let pfe = |state: &str, filled: i64| {
        alpaca_order(
            a,
            state,
            vec![alpaca_leg(
                "PFE",
                Side::Buy,
                a,
                filled,
                Decimal::new(9995, 2),
            )],
        )
    };
    let f = |state: &str, filled: i64| {
        alpaca_order(
            b,
            state,
            vec![alpaca_leg("F", Side::Buy, b, filled, Decimal::new(5000, 2))],
        )
    };

    compared_pass(
        &journal,
        &venue,
        "2026-11-25T14:36:59Z",
        vec![
            pfe("partially_filled", 3),
            f("partially_filled", 6),
            working(),
        ],
        vec![leg_pos("PFE", 3), leg_pos("F", 6)],
    )
    .await;
    let events = compared_pass(
        &journal,
        &venue,
        "2026-11-25T14:37:00Z",
        vec![pfe("filled", 4), f("filled", 10), working()],
        vec![leg_pos("PFE", 4), leg_pos("F", 10)],
    )
    .await;
    assert_eq!(
        (
            folded(&events, whole, 4, "PFE"),
            folded(&events, part, 10, "F")
        ),
        (OrderState::Filled, OrderState::Filled)
    );

    let events = compared_pass(
        &journal,
        &venue,
        "2026-11-25T14:37:01Z",
        vec![pfe("canceled", 0), f("filled", 6), working()],
        vec![leg_pos("F", 6)],
    )
    .await;
    assert_eq!(
        (
            folded(&events, whole, 4, "PFE"),
            folded(&events, part, 10, "F")
        ),
        (OrderState::Canceled, OrderState::TerminalPartial)
    );
}
