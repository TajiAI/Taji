//! Determinism gate : two identical
//! toy sessions under a fixed virtual clock produce byte-identical journal
//! KIND payloads, with `intent_id` (the sole UUIDv7 time-based non-determinism
//! inside `EventKind`) normalized to first-appearance positional placeholders.
//!
//! The toy condor and EOD-flatten intents are built inline: open a 4-leg XSP
//! condor on the first bar (`FillAfterPolls(1)`), hold through the middle bar,
//! flatten on the last.
//!
//! `AccountActor::spawn` takes an injected `Clock`; this driver builds a
//! `Clock::Virtual(Arc<VirtualClock>)`, stamps every intent's `ref_price_asof`
//! from `clock.now()`, and the actor evaluates the gate's staleness rule
//! against that SAME clock -- so `age_ms` is always ~0 regardless of real
//! wall-clock time, with a realistic `max_ref_price_age_ms = 60000` (60s).
//! `stale_ref_price_reject_is_byte_identical_under_virtual_clock` below is the
//! load-bearing proof that clock injection makes a staleness-reject case
//! deterministic.

use jiff::ToSpan;
use rust_decimal::Decimal;
mod support;

use stadium::actor::SubmitOutcome;
use stadium::clock::{Clock, VirtualClock};
use stadium::event::{Event, EventKind, TerminalSource};
use stadium::gate::{GateConfig, RiskGate};
use stadium::halt::HaltController;
use stadium::journal::Journal;
use stadium::journal::mem::MemJournal;
use stadium::sim::{Script, SimBroker};
use std::sync::Arc;
use taji_brokerage::EquitySession;
use taji_brokerage::intent::{
    Instrument, Leg, NetPrice, OptionRight, OrderIntent, OrderKind, OrderSource,
    PositionIntentEffect, Side, Tif,
};

/// Fresh `HaltController` on a unique per-call temp dir, sharing the SAME
/// journal the actor writes to (production shape: one halt controller per
/// account journal). `AccountActor::spawn` requires this.
fn test_halt(journal: Arc<MemJournal>) -> Arc<HaltController<MemJournal>> {
    let dir = std::env::temp_dir().join(format!(
        "stadium_determinism_halt_{}",
        taji_brokerage::ids::mint("test")
    ));
    Arc::new(HaltController::new(journal, dir, Clock::Wall))
}

fn gate_cfg() -> GateConfig {
    toml::from_str(
        r#"
        [sources."seat:demo"]
        kill = false
        max_ref_price_age_ms = 60000
        capped_only = false
        max_intents_per_minute = 100
        notional_cap = "250000"
        max_contracts = "1000000"
        max_future_contracts = "1000000"
        allow = ["5RH00000/Option"]
        [sources."seat:demo".position_limits]
        [sources."eod_flatten"]
        kill = false
        max_ref_price_age_ms = 60000
        capped_only = false
        max_intents_per_minute = 100
        notional_cap = "250000"
        max_contracts = "1000000"
        max_future_contracts = "1000000"
        allow = ["5RH00000/Option"]
        [sources."eod_flatten".position_limits]
    "#,
    )
    .unwrap()
}

/// The 4-leg, ratio-1 XSP condor at a fixed leg spec, parameterized on source +
/// `ref_price_asof`.
fn condor(source: OrderSource, asof: jiff::Timestamp) -> OrderIntent {
    OrderIntent {
        hedge_ref: None,
        intent_id: taji_brokerage::ids::mint("intent"),
        account: "5RH00000".into(),
        source,
        ref_price: Decimal::new(500, 0),
        ref_price_asof: asof,
        kind: OrderKind::Spread {
            legs: (0..4)
                .map(|k| Leg {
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

/// Duplicate of `ToyCondorSeat::on_session_end`'s flatten transform: every
/// leg flips to `Close` + the opposite side.
fn flatten(mut i: OrderIntent) -> OrderIntent {
    if let OrderKind::Spread { legs, .. } = &mut i.kind {
        for leg in legs {
            leg.effect = Some(PositionIntentEffect::Close);
            leg.side = match leg.side {
                Side::Buy => Side::Sell,
                Side::Sell => Side::Buy,
            };
        }
    }
    i
}

/// Toy session driver (see module doc): open the condor on bar 0
/// (`FillAfterPolls(1)`), nothing on bar 1, EOD-flatten on bar 2 if filled.
/// Every intent's `ref_price_asof` is stamped from the SAME `Clock::Virtual`
/// the actor evaluates staleness against, so `age_ms` is always fresh.
async fn run_toy_session(sim: Arc<SimBroker>, journal: Arc<MemJournal>) {
    let vc = Arc::new(VirtualClock::new("2020-01-01T00:00:00Z".parse().unwrap()));
    let clock = Clock::Virtual(vc.clone());
    let halt = test_halt(journal.clone());
    let handle = support::spawn_with_passes(
        "5RH00000",
        journal,
        RiskGate::new(gate_cfg()),
        sim.clone(),
        "tok",
        clock.clone(),
        halt,
    );
    let mut opened = false;
    let mut filled = false;
    for bar in 0u32..3 {
        let asof = clock.now();
        let is_session_end = bar + 1 == 3;
        let intent = if is_session_end {
            filled.then(|| flatten(condor(OrderSource::EodFlatten, asof)))
        } else if bar == 0 && !opened {
            opened = true;
            Some(condor(OrderSource::Seat("demo".into()), asof))
        } else {
            None
        };
        if let Some(intent) = intent {
            let iid = intent.intent_id;
            sim.script(&iid.to_string(), Script::FillAfterPolls(1));
            if let SubmitOutcome::Accepted { .. } = handle.submit(intent).await.unwrap() {
                filled = true;
            }
        }
        vc.advance(60);
    }
}

/// Extracts `intent_id` from every `EventKind` variant that carries one.
/// `Halted`, the `Discrepancy*` kinds (and any future `#[non_exhaustive]` variant) have no
/// `intent_id` field, so they fall through the wildcard arm to `None`.
fn kind_intent_id(kind: &EventKind) -> Option<uuid::Uuid> {
    match kind {
        EventKind::IntentReceived { intent } => Some(intent.intent_id),
        EventKind::OrderAcked { intent_id, .. }
        | EventKind::LegFilled { intent_id, .. }
        | EventKind::OrderTerminated { intent_id, .. }
        | EventKind::IntentRejected { intent_id, .. } => Some(*intent_id),
        _ => None,
    }
}

/// Compare full kind payloads (which EXCLUDE the wall-clock `Event.ts`), with
/// each distinct `intent_id` (UUIDv7) mapped to a first-appearance positional
/// placeholder, so two runs whose only difference is the time-based UUIDs
/// compare byte-identical while any value-level divergence (order_id, fill
/// price/qty, source, state, legs) is caught. Strictly stronger than a
/// discriminant-only (event-TYPE sequence) comparison, which would miss a
/// wrong fill price or a mismatched order_id.
fn normalized_kind_stream(evs: &[Event]) -> String {
    let mut map: Vec<(String, String)> = Vec::new(); // (uuid_string, "intent-N"), first-seen order
    let mut out = String::new();
    for e in evs {
        if let Some(iid) = kind_intent_id(&e.kind) {
            let s = iid.to_string();
            if !map.iter().any(|(u, _)| u == &s) {
                let ph = format!("intent-{}", map.len());
                map.push((s, ph));
            }
        }
        let mut json = serde_json::to_string(&e.kind).expect("kind serializes");
        for (u, ph) in &map {
            json = json.replace(u.as_str(), ph.as_str());
        }
        out.push_str(&json);
        out.push('\n');
    }
    out
}

#[tokio::test]
async fn two_identical_runs_produce_identical_event_kind_streams() {
    let mut streams = Vec::new();
    for _ in 0..2 {
        let sim = Arc::new(SimBroker::new());
        let journal = Arc::new(MemJournal::new());
        run_toy_session(sim, journal.clone()).await;
        let evs = journal.events_since("5RH00000", None).await.unwrap();
        // Sanity: every terminal in this run resolved from the SimBroker wire
        // path, never a reconciler synthesis (the reconciler never runs here).
        for e in &evs {
            if let EventKind::OrderTerminated {
                terminal_source, ..
            } = &e.kind
            {
                assert_eq!(
                    *terminal_source,
                    TerminalSource::BrokerWire,
                    "toy session terminals must come from the wire, never be forged"
                );
            }
        }
        streams.push(normalized_kind_stream(&evs));
    }
    assert_eq!(
        streams[0], streams[1],
        "identical runs => identical normalized event-kind streams"
    );
}

/// Load-bearing: a StaleRefPrice reject is byte-identical across
/// two runs ONLY because the actor evaluates staleness against the SAME injected
/// Clock::Virtual the fixture stamps ref_price_asof from. Under wall-clock this
/// test could not be deterministic (age_ms would drift with real time). This is
/// the proof the negative-age class is dead.
#[tokio::test]
async fn stale_ref_price_reject_is_byte_identical_under_virtual_clock() {
    async fn run_stale() -> String {
        let vc = std::sync::Arc::new(stadium::clock::VirtualClock::new(
            "2020-01-01T00:00:00Z".parse().unwrap(),
        ));
        let clock = stadium::clock::Clock::Virtual(vc.clone());
        let journal = Arc::new(MemJournal::new());
        let halt = test_halt(journal.clone());
        let handle = support::spawn_with_passes(
            "5RH00000",
            journal.clone(),
            RiskGate::new(gate_cfg()),
            Arc::new(SimBroker::new()),
            "tok",
            clock.clone(),
            halt,
        );
        // asof = now - 120s, but max_ref_price_age_ms = 60000 => age 120_000 > 60_000.
        let stale_asof = vc.now().checked_sub(120.seconds()).unwrap();
        let intent = condor(OrderSource::Seat("demo".into()), stale_asof);
        let out = handle.submit(intent).await.unwrap();
        assert!(matches!(
            out,
            SubmitOutcome::Rejected(stadium::gate::RejectReason::StaleRefPrice {
                age_ms: 120_000,
                max_age_ms: 60_000
            })
        ));
        let evs = journal.events_since("5RH00000", None).await.unwrap();
        normalized_kind_stream(&evs) // contains the IntentRejected{StaleRefPrice} row
    }
    assert_eq!(run_stale().await, run_stale().await);
}
