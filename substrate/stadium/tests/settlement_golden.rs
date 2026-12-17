//! Two consecutive settled days through the FULL
//! actor+gate path. Day-1 entry fills (held 4); the venue drops the expired
//! legs; `settlement_pass` commits exactly ONE `ComboSettlement`; the day-2
//! same-size entry is ADMITTED — never `PositionLimit` — with
//! `max_contracts`/`position_limits` untouched at the pin (4).
//! SimBroker hardcodes 1-lot option fills (sim.rs `leg()`), so this golden
//! runs the identical mechanism at qty 1 /
//! limit 1 (the leak, the rejection, and the release are qty-independent);
//! the 4-lot arithmetic (held 4 == limit 4) is pinned at unit level in the
//! gate battery and settlement planner tests.
//! Virtual clock throughout (never sleeps); venue truth is a scriptable
//! `ReconcileOps` double (the real drop timing is unobserved, so the
//! double scripts both sides of the venue-flat gate).
//!
//! `g_settle_a_sim_fill_clears_the_venue_flat_gate_at_expiry`
//! removes the double from the loop entirely: the venue is a real clocked
//! `SimBroker` holding a real fill, and the venue-flat gate flips from waiting
//! to settled purely because the venue clock crossed the expiry's close. The
//! scripted double above proves the gate's two branches; that test proves the
//! branch a sim session actually takes, which is the composition the scripted
//! double structurally cannot reach (it never holds a fill).

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use rust_decimal::Decimal;
mod support;

use stadium::actor::SubmitOutcome;
use stadium::clock::{Clock, VirtualClock};
use stadium::event::{Event, EventKind};
use stadium::gate::{GateConfig, RiskGate};
use stadium::halt::{HaltController, HaltScope};
use stadium::journal::Journal;
use stadium::journal::mem::MemJournal;
use stadium::projection::Projections;
use stadium::reconcile::{PassFindings, PassReport, listed_pass};
use stadium::reconcile_ops::{ReconcileOps, ReconcileView};
use stadium::settlement::{SettlementOutcome, SettlementSession, settlement_pass};
use stadium::sim::{SETTLED_DROP_LAG_SECS, Script, SimBroker};
use taji_brokerage::EquitySession;
use taji_brokerage::error::BrokerageError;
use taji_brokerage::execution::{InstrumentPosition, OrderSnapshot};
use taji_brokerage::intent::{
    Instrument, Leg, NetPrice, OptionRight, OrderIntent, OrderKind, OrderSource,
    PositionIntentEffect, Side, Tif,
};

const ACCT: &str = "5RH00000";

/// A 4-leg SPX condor (SPX gate/intent underlying, non-inverted 1-wide
/// wings) expiring on `expiry`, with `ref_price_asof` pinned near the test's
/// virtual now (a wall-clock asof against a virtual gate clock
/// trips StaleRefPrice). `ref_price = 500` is a deliberate conservative test
/// placeholder (true M = $5), not a seat's honest stamp.
fn condor(expiry: jiff::civil::Date, asof: &str) -> OrderIntent {
    OrderIntent {
        hedge_ref: None,
        intent_id: taji_brokerage::ids::mint("intent"),
        account: ACCT.into(),
        source: OrderSource::Seat("demo".into()),
        ref_price: Decimal::new(500, 0),
        ref_price_asof: asof.parse().unwrap(),
        kind: OrderKind::Spread {
            legs: (0..4)
                .map(|k| Leg {
                    instrument: Instrument::Option {
                        root: "SPX".into(),
                        expiry,
                        strike: Decimal::new(480 + k, 0),
                        right: if k < 2 {
                            OptionRight::Put
                        } else {
                            OptionRight::Call
                        },
                    },
                    side: match k {
                        0 => Side::Buy,
                        1 => Side::Sell,
                        2 => Side::Sell,
                        _ => Side::Buy,
                    },
                    ratio: 1,
                    effect: Some(PositionIntentEffect::Open),
                })
                .collect(),
            qty: Decimal::ONE,
            net: NetPrice::Credit(Decimal::new(95, 2)),
            tif: Tif::Day,
            session: EquitySession::Regular,
            constraints: None,
            chase: None,
            exits: vec![],
        },
    }
}

/// The gate pin: position limit 4 on the account/underlying, NO
/// max_contracts weakening (the golden's whole point: liveness comes from the
/// settlement release, never from loosening the caps).
fn gate_cfg() -> GateConfig {
    toml::from_str(
        r#"
        [sources."seat:demo"]
        kill = false
        max_ref_price_age_ms = 60000
        capped_only = false
        max_intents_per_minute = 100
        notional_cap = "250000"
        allow = ["5RH00000/Option"]
        max_contracts = "1"
        max_future_contracts = "1"
        [sources."seat:demo".position_limits]
        "5RH00000/SPX" = "1"
    "#,
    )
    .unwrap()
}

/// Scriptable venue-truth double (query-only, the `ReconcileOps` vocabulary).
struct FakeVenue {
    positions: Mutex<Vec<InstrumentPosition>>,
}

impl FakeVenue {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            positions: Mutex::new(Vec::new()),
        })
    }
    fn set_positions(&self, p: Vec<InstrumentPosition>) {
        *self.positions.lock().unwrap() = p;
    }
}

impl ReconcileOps for FakeVenue {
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
        Box::pin(async { Err(BrokerageError::Provider("not scripted".into())) })
    }
    fn orders_since(
        &self,
        _token: &str,
        _account: &str,
        _since: jiff::Timestamp,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn positions(
        &self,
        _token: &str,
        _account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>>
    {
        let p = self.positions.lock().unwrap().clone();
        Box::pin(async move { Ok(p) })
    }
}

fn test_halt(journal: Arc<MemJournal>) -> Arc<HaltController<MemJournal>> {
    let dir = std::env::temp_dir().join(format!(
        "stadium_settle_golden_{}",
        taji_brokerage::ids::mint("test")
    ));
    Arc::new(HaltController::new(journal, dir, Clock::Wall))
}

#[tokio::test]
async fn g_settle_2day_day2_entry_admitted_after_settlement() {
    let journal = Arc::new(MemJournal::new());
    let sim = Arc::new(SimBroker::new());
    let vclock = Arc::new(VirtualClock::new("2026-07-06T14:30:00Z".parse().unwrap()));
    let handle = support::spawn_with_passes(
        ACCT,
        journal.clone(),
        RiskGate::new(gate_cfg()),
        sim.clone(),
        "tok",
        Clock::Virtual(vclock.clone()),
        test_halt(journal.clone()),
    );

    // ── Day 1: entry fills through the full actor+gate. ──
    let day1 = condor(jiff::civil::date(2026, 7, 6), "2026-07-06T14:29:55Z");
    sim.script(&day1.intent_id.to_string(), Script::FillAfterPolls(1));
    let out = handle.submit(day1).await.unwrap();
    assert!(
        matches!(out, SubmitOutcome::Accepted { .. }),
        "day-1 entry: {out:?}"
    );
    let evs = journal.events_since(ACCT, None).await.unwrap();
    assert_eq!(
        evs.iter()
            .filter(|e| matches!(e.kind, EventKind::LegFilled { .. }))
            .count(),
        4,
        "4 leg fills journaled"
    );
    let proj = Projections::from_events(&evs);
    assert_eq!(proj.position_contracts(ACCT, "SPX"), Decimal::ONE, "held 1");

    // Deliberate PRE-proof: without settlement, the day-2 same-size entry
    // would project 8 > 4 and reject -- the liveness kill this golden
    // exists to prevent. (Evaluated directly at the gate; the actor path
    // proves the post-settlement admission below.)
    {
        use stadium::gate::{RateState, RejectReason};
        let gate = RiskGate::new(gate_cfg());
        let would_be = condor(jiff::civil::date(2026, 7, 7), "2026-07-06T14:29:55Z");
        let r = gate.evaluate(
            &would_be,
            "2026-07-06T14:30:00Z".parse().unwrap(),
            Some(&proj),
            &mut RateState::default(),
        );
        assert!(
            matches!(r, Err(RejectReason::PositionLimit { projected, limit })
                if projected == Decimal::from(2) && limit == Decimal::from(1)),
            "pre-settlement the leak rejects the day-2 entry: {r:?}"
        );
    }

    // ── Expiry: the venue lists the legs until the drop, then flat. ──
    let venue = FakeVenue::new();
    let venue_ops: Arc<dyn ReconcileOps> = venue.clone();
    let session = SettlementSession::for_date(jiff::civil::date(2026, 7, 6)).unwrap();
    let post_close: jiff::Timestamp = "2026-07-06T20:05:00Z".parse().unwrap();

    // Venue still lists the expired legs (same-evening-listing side):
    // the venue-flat gate WAITS -- no event.
    venue.set_positions(
        [
            "XSP260706P09023000",
            "XSP260706P09022000",
            "XSP260706C09016000",
            "XSP260706C09017000",
        ]
        .iter()
        .enumerate()
        .map(|(i, leg)| InstrumentPosition {
            instrument_id: (*leg).to_string(),
            side_quantity: Decimal::new(if i % 2 == 0 { -1 } else { 1 }, 0),
            avg_entry_price: None,
            current_price: None,
        })
        .collect(),
    );
    let out = settlement_pass(&journal, &venue_ops, "tok", ACCT, &session, post_close)
        .await
        .unwrap();
    assert!(
        matches!(out, SettlementOutcome::AwaitingVenueFlat { .. }),
        "venue still lists the legs: {out:?}"
    );

    // Venue dropped the expired legs: exactly ONE ComboSettlement commits.
    venue.set_positions(Vec::new());
    let out = settlement_pass(&journal, &venue_ops, "tok", ACCT, &session, post_close)
        .await
        .unwrap();
    assert_eq!(out, SettlementOutcome::Settled { deduped: false });
    let evs = journal.events_since(ACCT, None).await.unwrap();
    let settlements: Vec<_> = evs
        .iter()
        .filter(|e| matches!(&e.kind, EventKind::PositionAdjusted { .. }))
        .collect();
    assert_eq!(settlements.len(), 1, "exactly ONE settlement event");

    // Post-settlement truth: flat and released.
    let proj = Projections::from_events(&evs);
    assert!(proj.positions(ACCT).is_empty(), "positions() empty");
    assert_eq!(
        proj.position_contracts(ACCT, "SPX"),
        Decimal::ZERO,
        "position_contracts == 0"
    );

    // Reconcile pass on the settled book: clean, ZERO synthetics (the
    // guard suppresses nothing -- the nets are already zero; broker is flat).
    let halt = test_halt(journal.clone());
    let outcome = listed_pass(
        ACCT,
        &journal,
        &venue_ops,
        None,
        "tok",
        "2026-07-06T21:00:00Z".parse().unwrap(),
        &halt,
    )
    .await
    .unwrap();
    assert!(clean(&outcome), "full outcome: {outcome:?}");
    assert_eq!(
        journal.events_since(ACCT, None).await.unwrap().len(),
        evs.len(),
        "ZERO synthetics on the settled pass (summaries are the driver's, not the pass's)"
    );

    // Re-run settlement_pass: journal row count unchanged (idempotent -- the
    // plan converged to NotDue; the structural-dedupe layer is proven in
    // journal_contract step 7).
    let rows_before = journal.events_since(ACCT, None).await.unwrap().len();
    let out = settlement_pass(&journal, &venue_ops, "tok", ACCT, &session, post_close)
        .await
        .unwrap();
    assert_eq!(out, SettlementOutcome::NotDue);
    assert_eq!(
        journal.events_since(ACCT, None).await.unwrap().len(),
        rows_before,
        "re-run appends nothing"
    );

    // ── Day 2: the SAME-SIZE entry through the full actor+gate is ADMITTED
    //    (never PositionLimit). ──
    vclock.set("2026-07-07T14:30:00Z".parse().unwrap());
    let day2 = condor(jiff::civil::date(2026, 7, 7), "2026-07-07T14:29:55Z");
    sim.script(&day2.intent_id.to_string(), Script::FillAfterPolls(1));
    let out = handle.submit(day2).await.unwrap();
    assert!(
        matches!(out, SubmitOutcome::Accepted { .. }),
        "day-2 same-size entry must be ADMITTED, got {out:?}"
    );

    // ── Re-fold over a deterministically PERMUTED slice (the LegFilled
    //    subsequence in reverse, every other event pinned). `filled`/`positions`
    //    are commutative signed sums on an option-stable key, and `held`/`open`
    //    are driven only by the (unmoved) Acked/Terminated/PositionAdjusted
    //    events, so the projection is INVARIANT here by construction -- but a
    //    spurious fill-ORDER dependence would make p1 != p2, where a
    //    same-slice-twice assertion could never fail. ──
    let full = journal.events_since(ACCT, None).await.unwrap();
    let mut reversed_fills: Vec<Event> = full
        .iter()
        .filter(|e| matches!(&e.kind, EventKind::LegFilled { .. }))
        .cloned()
        .collect();
    reversed_fills.reverse();
    let mut reversed_fills = reversed_fills.into_iter();
    let permuted: Vec<Event> = full
        .iter()
        .map(|e| match &e.kind {
            EventKind::LegFilled { .. } => reversed_fills.next().unwrap(),
            _ => e.clone(),
        })
        .collect();
    // The permutation must be a genuine reorder (the stream carries >= 2
    // distinct fills), else the invariance below would be vacuous.
    let exec_order = |evs: &[Event]| -> Vec<String> {
        evs.iter()
            .filter_map(|e| match &e.kind {
                EventKind::LegFilled { execution_id, .. } => Some(execution_id.clone()),
                _ => None,
            })
            .collect()
    };
    assert_ne!(
        exec_order(&permuted),
        exec_order(&full),
        "the fill subsequence must actually be reordered"
    );
    let p1 = Projections::from_events(&full);
    let p2 = Projections::from_events(&permuted);
    assert_eq!(
        p1.positions(ACCT),
        p2.positions(ACCT),
        "re-fold is order-invariant across the independent fills"
    );
    assert_eq!(
        p1.position_contracts(ACCT, "SPX"),
        p2.position_contracts(ACCT, "SPX")
    );
    assert_eq!(
        p1.position_contracts(ACCT, "SPX"),
        Decimal::ONE,
        "day-2 held 1 (fresh position), day-1 fully settled"
    );
    // The day-1 legs stay net-zero in the re-fold; day-2's are live.
    for leg in [
        "XSP260706P09023000",
        "XSP260706P09022000",
        "XSP260706C09016000",
        "XSP260706C09017000",
    ] {
        // SimBroker reuses the same leg ids per condor, so day-1 (settled,
        // zeroed) + day-2 (live) nets on the same key are +/-4.
        let key = Instrument::of_symbol(leg).unwrap();
        assert_eq!(
            p1.expected_qty(ACCT, &key).abs(),
            Decimal::ONE,
            "day-2 live net on {leg}"
        );
    }
}

/// The full-lifecycle capstone, one
/// walk end-to-end: entry 4-leg fill (held 4) -> the 2-leg
/// all-Close STOP is ADMITTED by the gate at held == limit (the golden
/// at the true 4-lot arithmetic) -> stop fills (put nets 0; held floors to 0,
/// the under-count exercised DELIBERATELY) -> the venue drops the
/// residual call legs at expiry -> settlement synthesizes ONE ComboSettlement
/// with held_release 0 and the 2 call-leg deltas -> flat; reconcile pass 2 is
/// clean with ZERO synthetics. Journal-level events + doubles (MemJournal; SimBroker cannot fill declared 2-leg closes -- it
/// fabricates a fixed 4-leg fill set).
#[tokio::test]
async fn g_settle_residual_full_lifecycle_capstone() {
    use stadium::event::{NewEvent, TerminalSource, TerminalState};
    use stadium::gate::RateState;
    use taji_brokerage::EquitySession;
    use taji_brokerage::FillSource;
    use taji_brokerage::intent::OrderKind;

    let journal = Arc::new(MemJournal::new());
    let ts0: jiff::Timestamp = "2026-07-06T14:30:00Z".parse().unwrap();

    // Leg ids: two puts (short 480P, long 479P), two calls (short 520C, long 521C).
    const P_SHORT: &str = "XSP260706P09004000";
    const P_LONG: &str = "XSP260706P09003000";
    const C_SHORT: &str = "XSP260706C09007000";
    const C_LONG: &str = "XSP260706C09008000";

    // ── Entry: 4-leg condor qty 4, all legs filled, Filled terminal. ──
    let entry = OrderIntent {
        hedge_ref: None,
        intent_id: taji_brokerage::ids::mint("intent"),
        account: ACCT.into(),
        source: OrderSource::Seat("demo".into()),
        ref_price: Decimal::new(500, 0),
        ref_price_asof: "2026-07-06T14:29:55Z".parse().unwrap(),
        kind: OrderKind::Spread {
            legs: vec![
                Leg {
                    instrument: Instrument::Option {
                        root: "SPX".into(),
                        expiry: jiff::civil::date(2026, 7, 6),
                        strike: Decimal::new(480, 0),
                        right: OptionRight::Put,
                    },
                    side: Side::Sell,
                    ratio: 1,
                    effect: Some(PositionIntentEffect::Open),
                },
                Leg {
                    instrument: Instrument::Option {
                        root: "SPX".into(),
                        expiry: jiff::civil::date(2026, 7, 6),
                        strike: Decimal::new(479, 0),
                        right: OptionRight::Put,
                    },
                    side: Side::Buy,
                    ratio: 1,
                    effect: Some(PositionIntentEffect::Open),
                },
                Leg {
                    instrument: Instrument::Option {
                        root: "SPX".into(),
                        expiry: jiff::civil::date(2026, 7, 6),
                        strike: Decimal::new(520, 0),
                        right: OptionRight::Call,
                    },
                    side: Side::Sell,
                    ratio: 1,
                    effect: Some(PositionIntentEffect::Open),
                },
                Leg {
                    instrument: Instrument::Option {
                        root: "SPX".into(),
                        expiry: jiff::civil::date(2026, 7, 6),
                        strike: Decimal::new(521, 0),
                        right: OptionRight::Call,
                    },
                    side: Side::Buy,
                    ratio: 1,
                    effect: Some(PositionIntentEffect::Open),
                },
            ],
            qty: Decimal::new(4, 0),
            net: NetPrice::Credit(Decimal::new(95, 2)),
            tif: Tif::Day,
            session: EquitySession::Regular,
            constraints: None,
            chase: None,
            exits: vec![],
        },
    };
    let entry_id = entry.intent_id;
    let fill = |iid, order: &str, leg: &str, side, exec: &str| EventKind::LegFilled {
        intent_id: iid,
        broker: "third".into(),
        order_id: order.into(),
        instrument_id: leg.into(),
        side,
        price: Decimal::new(20, 2),
        quantity: Decimal::new(4, 0),
        fee: None,
        fee_in_kind: None,
        execution_id: exec.into(),
        fill_source: FillSource::BrokerWire,
        role: None,
        tranche: None,
    };
    let mut batch = vec![
        NewEvent::new(ACCT, ts0, EventKind::IntentReceived { intent: entry }),
        NewEvent::new(
            ACCT,
            ts0,
            EventKind::OrderAcked {
                native_id: None,
                intent_id: entry_id,
                broker: "third".into(),
                order_id: "o-entry".into(),
            },
        ),
        NewEvent::new(
            ACCT,
            ts0,
            fill(entry_id, "o-entry", P_SHORT, Side::Sell, "xe1"),
        ),
        NewEvent::new(
            ACCT,
            ts0,
            fill(entry_id, "o-entry", P_LONG, Side::Buy, "xe2"),
        ),
        NewEvent::new(
            ACCT,
            ts0,
            fill(entry_id, "o-entry", C_SHORT, Side::Sell, "xe3"),
        ),
        NewEvent::new(
            ACCT,
            ts0,
            fill(entry_id, "o-entry", C_LONG, Side::Buy, "xe4"),
        ),
        NewEvent::new(
            ACCT,
            ts0,
            EventKind::OrderTerminated {
                intent_id: entry_id,
                order_id: "o-entry".into(),
                state: TerminalState::Filled,
                terminal_source: TerminalSource::BrokerWire,
                broker: "third".into(),
                why: None,
            },
        ),
    ];
    journal.append_money(&batch).await.unwrap();
    let evs = journal.events_since(ACCT, None).await.unwrap();
    let proj = Projections::from_events(&evs);
    assert_eq!(
        proj.position_contracts(ACCT, "SPX"),
        Decimal::new(4, 0),
        "held 4"
    );

    // ── The 2-leg all-Close STOP at qty 4: gate ADMITS at held == limit
    //    (the golden at 4-lot arithmetic; limit 4, max_contracts 4). ──
    let stop = OrderIntent {
        hedge_ref: None,
        intent_id: taji_brokerage::ids::mint("intent"),
        account: ACCT.into(),
        source: OrderSource::Seat("demo".into()),
        ref_price: Decimal::new(500, 0),
        ref_price_asof: "2026-07-06T15:29:55Z".parse().unwrap(),
        kind: OrderKind::Spread {
            legs: vec![
                Leg {
                    instrument: Instrument::Option {
                        root: "SPX".into(),
                        expiry: jiff::civil::date(2026, 7, 6),
                        strike: Decimal::new(480, 0),
                        right: OptionRight::Put,
                    },
                    side: Side::Buy,
                    ratio: 1,
                    effect: Some(PositionIntentEffect::Close),
                },
                Leg {
                    instrument: Instrument::Option {
                        root: "SPX".into(),
                        expiry: jiff::civil::date(2026, 7, 6),
                        strike: Decimal::new(479, 0),
                        right: OptionRight::Put,
                    },
                    side: Side::Sell,
                    ratio: 1,
                    effect: Some(PositionIntentEffect::Close),
                },
            ],
            qty: Decimal::new(4, 0),
            net: NetPrice::Credit(Decimal::new(95, 2)),
            tif: Tif::Day,
            session: EquitySession::Regular,
            constraints: None,
            chase: None,
            exits: vec![],
        },
    };
    let stop_id = stop.intent_id;
    {
        let cfg: GateConfig = toml::from_str(
            r#"
            [sources."seat:demo"]
            kill = false
            max_ref_price_age_ms = 60000
            capped_only = false
            max_intents_per_minute = 100
            notional_cap = "250000"
            allow = ["5RH00000/Option"]
            max_contracts = "4"
            max_future_contracts = "4"
            [sources."seat:demo".position_limits]
            "5RH00000/SPX" = "4"
        "#,
        )
        .unwrap();
        let r = RiskGate::new(cfg).evaluate(
            &stop,
            "2026-07-06T15:30:00Z".parse().unwrap(),
            Some(&proj),
            &mut RateState::default(),
        );
        assert_eq!(
            r,
            Ok(()),
            "the seat's own stop is ADMITTED at held == limit (4 + 0 <= max(4, 4))"
        );
        // (M-3: the real one-sided 8>4 open-reject assertion lives in the gate
        // battery -- gate.rs `same_size_open_at_held_equals_limit_rejected` -- so
        // the decorative `let _ = RejectReason::PositionLimit { 8, 4 }` that used
        // to sit here, asserting nothing, is removed.)
    }

    // ── Stop fills (put legs -> net 0), held floors 4 -> 0. ──
    batch = vec![
        NewEvent::new(ACCT, ts0, EventKind::IntentReceived { intent: stop }),
        NewEvent::new(
            ACCT,
            ts0,
            EventKind::OrderAcked {
                native_id: None,
                intent_id: stop_id,
                broker: "third".into(),
                order_id: "o-stop".into(),
            },
        ),
        NewEvent::new(
            ACCT,
            ts0,
            fill(stop_id, "o-stop", P_SHORT, Side::Buy, "xs1"),
        ),
        NewEvent::new(
            ACCT,
            ts0,
            fill(stop_id, "o-stop", P_LONG, Side::Sell, "xs2"),
        ),
        NewEvent::new(
            ACCT,
            ts0,
            EventKind::OrderTerminated {
                intent_id: stop_id,
                order_id: "o-stop".into(),
                state: TerminalState::Filled,
                terminal_source: TerminalSource::BrokerWire,
                broker: "third".into(),
                why: None,
            },
        ),
    ];
    journal.append_money(&batch).await.unwrap();
    let evs = journal.events_since(ACCT, None).await.unwrap();
    let proj = Projections::from_events(&evs);
    assert_eq!(
        proj.position_contracts(ACCT, "SPX"),
        Decimal::ZERO,
        "held under-counted to 0 by the subset-close (deliberate)"
    );
    let net = |leg: &str| proj.expected_qty(ACCT, &Instrument::of_symbol(leg).unwrap());
    assert_eq!(net(P_SHORT), Decimal::ZERO);
    assert_eq!(net(P_LONG), Decimal::ZERO);
    assert_eq!(net(C_SHORT), Decimal::new(-4, 0), "residual call wing on");
    assert_eq!(net(C_LONG), Decimal::new(4, 0));

    // ── Expiry: venue drops the residual call legs; settlement synthesizes
    //    ONE ComboSettlement with held_release 0 + the 2 call-leg deltas. ──
    let venue = FakeVenue::new(); // positions empty = venue flat
    let venue_ops: Arc<dyn ReconcileOps> = venue.clone();
    let session = SettlementSession::for_date(jiff::civil::date(2026, 7, 6)).unwrap();
    let post_close: jiff::Timestamp = "2026-07-06T20:05:00Z".parse().unwrap();
    let out = settlement_pass(&journal, &venue_ops, "tok", ACCT, &session, post_close)
        .await
        .unwrap();
    assert_eq!(out, SettlementOutcome::Settled { deduped: false });
    let evs = journal.events_since(ACCT, None).await.unwrap();
    let settle = evs
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::PositionAdjusted {
                body:
                    stadium::event::AdjustmentBody::ComboSettlement {
                        held_release, legs, ..
                    },
                ..
            } => Some((held_release, legs)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(settle.len(), 1, "exactly ONE ComboSettlement");
    let (held_release, legs) = &settle[0];
    assert_eq!(
        **held_release,
        Decimal::ZERO,
        "held already 0: release 0 (honest)"
    );
    assert_eq!(legs.len(), 2, "the two residual call legs");
    let leg_ids: Vec<&str> = legs.iter().map(|l| l.instrument_id.as_str()).collect();
    assert!(leg_ids.contains(&C_SHORT) && leg_ids.contains(&C_LONG));

    // Journal order: entry events < stop events < settlement (id-ordered).
    let kinds: Vec<&'static str> = evs.iter().map(|e| e.kind.discriminant()).collect();
    let settle_pos = kinds
        .iter()
        .rposition(|k| *k == "PositionAdjusted")
        .unwrap();
    assert_eq!(settle_pos, kinds.len() - 1, "settlement is the final event");

    // ── Two-intents-one-position fold correctness: everything flat. ──
    let proj = Projections::from_events(&evs);
    assert!(proj.positions(ACCT).is_empty(), "flat across BOTH intents");
    assert_eq!(proj.position_contracts(ACCT, "SPX"), Decimal::ZERO);

    // ── Reconcile pass 2: clean, ZERO synthetics. ──
    let halt = test_halt(journal.clone());
    let rows_before = evs.len();
    let outcome = listed_pass(
        ACCT,
        &journal,
        &venue_ops,
        None,
        "tok",
        "2026-07-06T21:00:00Z".parse().unwrap(),
        &halt,
    )
    .await
    .unwrap();
    assert!(clean(&outcome), "{outcome:?}");
    assert_eq!(
        journal.events_since(ACCT, None).await.unwrap().len(),
        rows_before,
        "zero synthetics on pass 2"
    );
}

// ---------------------------------------------------------------------------
// The sim composition — a real fill in a real SimBroker clears the
// venue-flat gate because the venue clock crossed the expiry's close.
// ---------------------------------------------------------------------------

/// The composition the scripted `FakeVenue` structurally cannot reach:
/// the venue IS the `SimBroker` that granted the fill, so the leg ids the
/// settlement gate waits on and the leg ids the venue lists come from the SAME
/// fill rather than from two hand-written lists that happen to agree.
///
/// Without it a paper lifecycle can walk to `SettlementOverdue`: a battery that
/// seeds journal events and scripts the venue directly never puts the sim's own
/// position book (which must drop the filled legs at expiry) on the path.
///
/// The two clocks are deliberately split. `settlement_pass` takes `now` as a
/// parameter while the sim reads its injected venue clock; in production both
/// are the same wall clock, so the first post-close pass sees an already-dropped
/// venue. Holding the sim's clock pre-close while passing a post-close `now`
/// isolates the drop as the ONLY variable between the two passes below.
#[tokio::test]
async fn g_settle_a_sim_fill_clears_the_venue_flat_gate_at_expiry() {
    let journal = Arc::new(MemJournal::new());
    let vclock = Arc::new(VirtualClock::new("2026-07-06T14:30:00Z".parse().unwrap()));
    let sim = Arc::new(SimBroker::with_clock(Clock::Virtual(vclock.clone())));
    let handle = support::spawn_with_passes(
        ACCT,
        journal.clone(),
        RiskGate::new(gate_cfg()),
        sim.clone(),
        "tok",
        Clock::Virtual(vclock.clone()),
        test_halt(journal.clone()),
    );

    // ── Entry fills through the full actor+gate. ──
    let expiry = jiff::civil::date(2026, 7, 6);
    let entry = condor(expiry, "2026-07-06T14:29:55Z");
    sim.script(&entry.intent_id.to_string(), Script::FillAfterPolls(1));
    let out = handle.submit(entry).await.unwrap();
    assert!(
        matches!(out, SubmitOutcome::Accepted { .. }),
        "entry: {out:?}"
    );

    let evs = journal.events_since(ACCT, None).await.unwrap();
    let filled_legs: Vec<&str> = evs
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::LegFilled { instrument_id, .. } => Some(instrument_id.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(filled_legs.len(), 4, "4 leg fills journaled");

    // The venue lists exactly what it filled -- same ids, no hand-written list.
    let venue_ops: Arc<dyn ReconcileOps> = Arc::new(ReconcileView::new(sim.clone()));
    let listed: Vec<String> = venue_ops
        .positions("tok", ACCT)
        .await
        .unwrap()
        .into_iter()
        .map(|p| p.instrument_id)
        .collect();
    assert_eq!(
        listed.len(),
        4,
        "the venue lists the filled legs mid-session"
    );
    for leg in &filled_legs {
        assert!(
            listed.iter().any(|l| l == leg),
            "venue must list journaled leg {leg}"
        );
    }

    // ── Pass 1: settlement is due, but the contract has not expired at the
    //    venue yet -- the gate WAITS on the sim's own rows. ──
    let session = SettlementSession::for_date(expiry).unwrap();
    let post_close: jiff::Timestamp = "2026-07-06T20:05:00Z".parse().unwrap();
    let out = settlement_pass(&journal, &venue_ops, "tok", ACCT, &session, post_close)
        .await
        .unwrap();
    match &out {
        SettlementOutcome::AwaitingVenueFlat { still_listed } => {
            assert_eq!(
                still_listed.len(),
                4,
                "all four legs awaited: {still_listed:?}"
            );
        }
        other => panic!("pre-drop pass must await the venue, got {other:?}"),
    }
    assert_eq!(
        journal.events_since(ACCT, None).await.unwrap().len(),
        evs.len(),
        "nothing commits while the venue still lists the legs"
    );

    // ── The boundary the drop lag exists for. At the closing bell itself the
    //    venue must STILL list the legs: `reconcile_pass` captures its `now`
    //    before it reads anything and the sim reads its clock strictly later, so
    //    a venue that dropped exactly at the close could hand a pass whose `now`
    //    predates it a flat book with the suppression window not yet open --
    //    fabricating a `HumanReported` leg offset and a `HumanFlatten` halt. ──
    vclock.set(session.settlement_ts);
    assert_eq!(
        venue_ops.positions("tok", ACCT).await.unwrap().len(),
        4,
        "at the closing bell the venue has not dropped yet -- the lag is what makes \
         the reconcile straddle unrepresentable rather than merely improbable"
    );

    // ── Pass 2: the venue clock crosses the drop instant. NOTHING else
    //    changes -- no `set_positions`, no script, no new event. ──
    let dropped_at = session.settlement_ts + jiff::Span::new().seconds(SETTLED_DROP_LAG_SECS);
    vclock.set(dropped_at);
    assert!(
        venue_ops.positions("tok", ACCT).await.unwrap().is_empty(),
        "the sim drops the cash-settled legs once the venue has settled them"
    );

    // With the venue now FLAT but settlement not yet committed, a reconcile pass
    // must stay quiet: the Phase E guard sees an expiry-attributable leg inside
    // an open settlement window and suppresses it, so the vanished legs are NOT
    // read as an out-of-band human close. This is the live state for the 120s
    // between the close and the first settlement read, and it is the composition
    // the guard's unit tests cannot reach -- they hand-write the venue rows,
    // where here the same SimBroker both filled the legs and dropped them.
    let halt_in_window = test_halt(journal.clone());
    let in_window = listed_pass(
        ACCT,
        &journal,
        &venue_ops,
        None,
        "tok",
        dropped_at + jiff::Span::new().seconds(30),
        &halt_in_window,
    )
    .await
    .unwrap();
    assert!(
        clean(&in_window),
        "post-close, pre-settlement reconcile must be quiet: {in_window:?}"
    );
    assert_eq!(
        journal.events_since(ACCT, None).await.unwrap().len(),
        evs.len(),
        "an expired leg's venue drop must not synthesize a HumanReported leg offset"
    );
    // NOT a HumanFlatten assertion: one could never fail. `reconcile_pass` has exactly one halt
    // path -- it calls `halt::escalate_terminal_contradictions`, which latches
    // `HaltScope::Global` + `HaltTaxonomy::ProtocolContradiction`, and only on a
    // terminal-state dedupe contradiction. The `HumanFlatten` latch lives in the
    // CALLER (boot, the host's reconcile driver), on a confirmed `PositionMissing`
    // break, and is `Source`-scoped besides; this test runs no caller. The two
    // assertions above are what prove the leg was not misclassified; this one
    // only pins that a quiet pass stays quiet at the controller.
    assert!(
        !halt_in_window.is_halted(&HaltScope::Global),
        "a quiet reconcile pass must latch no halt at all"
    );
    let out = settlement_pass(&journal, &venue_ops, "tok", ACCT, &session, post_close)
        .await
        .unwrap();
    assert_eq!(out, SettlementOutcome::Settled { deduped: false });

    let evs = journal.events_since(ACCT, None).await.unwrap();
    assert_eq!(
        evs.iter()
            .filter(|e| matches!(&e.kind, EventKind::PositionAdjusted { .. }))
            .count(),
        1,
        "exactly ONE settlement event"
    );
    let proj = Projections::from_events(&evs);
    assert!(
        proj.positions(ACCT).is_empty(),
        "book flat after settlement"
    );
    assert_eq!(proj.position_contracts(ACCT, "SPX"), Decimal::ZERO);

    // And the reconciler agrees with the settled book against the SAME venue:
    // zero synthetics, no HumanFlatten misclassification of an expired leg.
    let halt = test_halt(journal.clone());
    let outcome = listed_pass(
        ACCT,
        &journal,
        &venue_ops,
        None,
        "tok",
        "2026-07-06T21:00:00Z".parse().unwrap(),
        &halt,
    )
    .await
    .unwrap();
    assert!(clean(&outcome), "{outcome:?}");
    assert_eq!(
        journal.events_since(ACCT, None).await.unwrap().len(),
        evs.len(),
        "zero synthetics on the settled pass"
    );
}

/// Compared, and nothing disagreed.
fn clean(r: &PassReport) -> bool {
    matches!(&r.findings, PassFindings::Compared { sightings, .. } if sightings.is_empty())
}
