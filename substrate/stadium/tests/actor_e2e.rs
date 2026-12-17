//! The per-account writer actor, exercised black-box
//! through `StadiumHandle` against `MemJournal` + `SimBroker`.
//!
//! Divergence from the literal Step-1 listing (both forced by
//! files this task is scoped NOT to touch):
//!   1. `stadium::sim::tests_support::condor_intent` is `#[cfg(test)]`-gated
//!      inside `sim.rs`, so it is compiled out of the normal (non-test) `rlib`
//!      that this external integration-test crate links against -- it is
//!      simply not visible here (confirmed via `error[E0433]`: "found an item
//!      that was configured out"). `condor_intent` below is a same-shape
//!      local replica.
//!   2. That replica sets `ref_price_asof` to `Clock::Wall.now()` rather than
//!      a fixed fixture literal: the actors here run under `Clock::Wall`, so a
//!      hardcoded past/future date would nondeterministically pass or trip the
//!      gate's `StaleRefPrice` rule depending on real run time vs. the
//!      literal.
mod support;

use stadium::actor::{AccountActor, AccountSignals, SubmitOutcome};
use stadium::clock::{Clock, VirtualClock};
use stadium::error::StadiumError;
use stadium::event::{EventKind, NewEvent, TerminalSource, TerminalState};
use stadium::gate::{GateConfig, RejectReason, RiskGate};
use stadium::halt::{
    HaltController, HaltScope, HaltTaxonomy, Holder, escalate_terminal_contradictions,
};
use stadium::journal::Journal;
use stadium::journal::mem::MemJournal;
use stadium::reconcile::{PassFindings, listed_pass};
use stadium::reconcile_ops::{ReconcileOps, ReconcileView};
use stadium::sim::{Script, SimBroker};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use rust_decimal::Decimal;
use taji_brokerage::EquitySession;
use taji_brokerage::capabilities::CapabilityMatrix;
use taji_brokerage::error::BrokerageError;
use taji_brokerage::execution::{InstrumentPosition, OrderSnapshot};
use taji_brokerage::intent::{
    Exec, Instrument, NetPrice, OptionRight, OrderIntent, OrderKind, OrderSource,
    PositionIntentEffect, Side, Stop, Tif, Tranche,
};
use taji_brokerage::traits::ExecutionOps;

/// See module-level divergence note: local replica of
/// `stadium::sim::tests_support::condor_intent`, parameterized on `account`
/// (`two_accounts_progress_independently` needs two distinct
/// accounts sharing one `SimBroker`; the crash-inspection test also needs an
/// explicit account). `condor_intent()` covers the single-account tests.
fn condor_intent_for(account: &str) -> OrderIntent {
    OrderIntent {
        hedge_ref: None,
        intent_id: taji_brokerage::ids::mint("intent"),
        account: account.into(),
        source: OrderSource::Seat("demo".into()),
        // `ref_price` is a deliberate CONSERVATIVE test placeholder, NOT
        // a seat's honest stamp. True per-contract max-loss here is
        // M = (1pt - 0.95) x 100 = $5; 500 overstates it and passes the gate's
        // defined-risk cross-check (the conservative direction).
        // Production stamps `ref_price == M` (the seat's entry-rung builder).
        ref_price: Decimal::new(500, 0),
        ref_price_asof: Clock::Wall.now(),
        kind: OrderKind::Spread {
            legs: (0..4)
                .map(|k| taji_brokerage::intent::Leg {
                    instrument: Instrument::Option {
                        root: "SPX".into(),
                        expiry: jiff::civil::date(2026, 7, 6),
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

fn condor_intent() -> OrderIntent {
    condor_intent_for("5RH00000")
}

/// Same-shape `GateConfig` as `gate_cfg()`, but the `allow` entry is keyed to
/// the given `account` (the `seat:demo` source key is unchanged).
fn gate_cfg_for(account: &str) -> GateConfig {
    let toml_str = format!(
        r#"
        [sources."seat:demo"]
        kill = false
        max_ref_price_age_ms = 60000
        capped_only = false
        max_intents_per_minute = 100
        notional_cap = "250000"
        max_contracts = "1000000"
        max_future_contracts = "1000000"
        allow = ["{account}/Option"]
        [sources."seat:demo".position_limits]
    "#
    );
    toml::from_str(&toml_str).unwrap()
}

fn gate_cfg() -> GateConfig {
    gate_cfg_for("5RH00000")
}

/// Fresh `HaltController` on a unique per-call temp dir, sharing the SAME
/// journal the actor writes to. `AccountActor::spawn` requires
/// this on every call site.
fn test_halt(journal: Arc<MemJournal>) -> Arc<HaltController<MemJournal>> {
    let dir = std::env::temp_dir().join(format!(
        "stadium_actor_e2e_halt_{}",
        taji_brokerage::ids::mint("test")
    ));
    Arc::new(HaltController::new(journal, dir, Clock::Wall))
}

#[tokio::test]
async fn happy_path_commits_intent_before_wire_and_fills() {
    let journal = Arc::new(MemJournal::new());
    let sim = Arc::new(SimBroker::new());
    let gate = RiskGate::new(gate_cfg());
    let handle = support::spawn_with_passes(
        "5RH00000",
        journal.clone(),
        gate,
        sim.clone(),
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    let intent = condor_intent();
    sim.script(&intent.intent_id.to_string(), Script::FillAfterPolls(1));
    let out = handle.submit(intent.clone()).await.unwrap();
    assert!(matches!(out, SubmitOutcome::Accepted { .. }));
    // Journal shows IntentReceived committed BEFORE OrderAcked (id order proves it).
    let evs = journal.events_since("5RH00000", None).await.unwrap();
    let intent_pos = evs
        .iter()
        .position(|e| matches!(e.kind, EventKind::IntentReceived { .. }))
        .unwrap();
    let ack_pos = evs
        .iter()
        .position(|e| matches!(e.kind, EventKind::OrderAcked { .. }))
        .unwrap();
    assert!(
        intent_pos < ack_pos,
        "intent-before-wire: IntentReceived precedes OrderAcked"
    );
}

#[tokio::test]
async fn resubmitting_same_intent_id_does_not_place_a_second_order() {
    let journal = Arc::new(MemJournal::new());
    let sim = Arc::new(SimBroker::new());
    let handle = support::spawn_with_passes(
        "5RH00000",
        journal.clone(),
        RiskGate::new(gate_cfg()),
        sim.clone(),
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    let intent = condor_intent();
    sim.script(&intent.intent_id.to_string(), Script::FillAfterPolls(1));
    let a = handle.submit(intent.clone()).await.unwrap();
    let b = handle.submit(intent.clone()).await.unwrap(); // SAME intent_id
    assert!(matches!(a, SubmitOutcome::Accepted { .. }));
    assert!(matches!(b, SubmitOutcome::Accepted { .. }));
    let evs = journal.events_since("5RH00000", None).await.unwrap();
    let acks = evs
        .iter()
        .filter(|e| matches!(e.kind, EventKind::OrderAcked { .. }))
        .count();
    let intents = evs
        .iter()
        .filter(|e| matches!(e.kind, EventKind::IntentReceived { .. }))
        .count();
    assert_eq!(acks, 1, "resubmission must NOT place a second live order");
    assert_eq!(
        intents, 1,
        "duplicate IntentReceived deduped at the journal"
    );
}

#[tokio::test]
async fn rejected_intent_is_journaled_with_taxonomy() {
    let journal = Arc::new(MemJournal::new());
    let sim = Arc::new(SimBroker::new());
    let mut cfg = gate_cfg();
    cfg.sources.get_mut("seat:demo").unwrap().kill = true;
    let handle = support::spawn_with_passes(
        "5RH00000",
        journal.clone(),
        RiskGate::new(cfg),
        sim,
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    let out = handle.submit(condor_intent()).await.unwrap();
    assert!(matches!(out, SubmitOutcome::Rejected(_)));
    let evs = journal.events_since("5RH00000", None).await.unwrap();
    assert!(
        evs.iter()
            .any(|e| matches!(e.kind, EventKind::IntentRejected { .. }))
    );
    assert!(
        !evs.iter()
            .any(|e| matches!(e.kind, EventKind::OrderAcked { .. })),
        "rejected => no wire"
    );
}

/// Polls `fut` once, which puts its command in the actor's mailbox: the send finds room and
/// the reply is pending.
fn queue<F: Future>(fut: Pin<&mut F>) {
    let pending = fut
        .poll(&mut std::task::Context::from_waker(std::task::Waker::noop()))
        .is_pending();
    assert!(pending, "the command waits on the paused actor");
}

#[tokio::test]
async fn a_gate_swap_admits_the_next_submit() {
    let journal = Arc::new(MemJournal::new());
    let handle = support::spawn_with_passes(
        "5RH00000",
        journal.clone(),
        RiskGate::new(GateConfig {
            sources: Default::default(),
        }),
        Arc::new(SimBroker::new()),
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    let before = handle.submit_working(condor_intent()).await.unwrap();
    assert!(
        matches!(
            before,
            SubmitOutcome::Rejected(RejectReason::NotAllowlisted { .. })
        ),
        "no row: {before:?}"
    );
    handle.set_gate(gate_cfg()).await.unwrap();
    let after = handle.submit_working(condor_intent()).await.unwrap();
    assert!(
        matches!(after, SubmitOutcome::Accepted { .. }),
        "the row set admits it: {after:?}"
    );
}

#[tokio::test]
async fn a_gate_swap_is_judged_after_commands_queued_before_it() {
    let journal = Arc::new(MemJournal::new());
    let handle = support::spawn_with_passes(
        "5RH00000",
        journal.clone(),
        RiskGate::new(gate_cfg()),
        Arc::new(SimBroker::new()),
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    let mut killed = gate_cfg();
    killed.sources.get_mut("seat:demo").unwrap().kill = true;

    let paused = handle.pause().await.expect("an idle actor pauses");
    let mut queued = std::pin::pin!(handle.submit_working(condor_intent()));
    let mut swap = std::pin::pin!(handle.set_gate(killed));
    let mut after = std::pin::pin!(handle.submit_working(condor_intent()));
    queue(queued.as_mut());
    queue(swap.as_mut());
    queue(after.as_mut());
    drop(paused);

    let queued = queued.await.unwrap();
    assert!(
        matches!(queued, SubmitOutcome::Accepted { .. }),
        "queued before the swap, judged by the old rows: {queued:?}"
    );
    swap.await.unwrap();
    let after = after.await.unwrap();
    assert!(
        matches!(
            after,
            SubmitOutcome::Rejected(RejectReason::SourceKill { .. })
        ),
        "queued after the swap, judged by the new rows: {after:?}"
    );
}

#[tokio::test]
async fn a_gate_swap_keeps_the_sources_rate_window() {
    let journal = Arc::new(MemJournal::new());
    let mut one_a_minute = gate_cfg();
    one_a_minute
        .sources
        .get_mut("seat:demo")
        .unwrap()
        .max_intents_per_minute = 1;
    let handle = support::spawn_with_passes(
        "5RH00000",
        journal.clone(),
        RiskGate::new(one_a_minute.clone()),
        Arc::new(SimBroker::new()),
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    let first = handle.submit_working(condor_intent()).await.unwrap();
    assert!(matches!(first, SubmitOutcome::Accepted { .. }), "{first:?}");
    one_a_minute
        .sources
        .get_mut("seat:demo")
        .unwrap()
        .notional_cap = Decimal::new(100_000, 0);
    handle.set_gate(one_a_minute).await.unwrap();
    let second = handle.submit_working(condor_intent()).await.unwrap();
    assert!(
        matches!(
            second,
            SubmitOutcome::Rejected(RejectReason::RateLimited { .. })
        ),
        "the minute's one token is spent before the swap: {second:?}"
    );
}

/// `out` is the `Requested` refusal of a hold on `key`.
fn refused_for_a_hold(out: &SubmitOutcome, key: &str) -> bool {
    matches!(out, SubmitOutcome::Rejected(RejectReason::Halted { scope, taxonomy })
        if *scope == HaltScope::Source(key.into()) && *taxonomy == HaltTaxonomy::Requested)
}

/// `intent` under another source, with an id of its own.
fn as_source(intent: &OrderIntent, source: OrderSource) -> OrderIntent {
    OrderIntent {
        intent_id: taji_brokerage::ids::mint("intent"),
        source,
        ..intent.clone()
    }
}

/// An actor over `gate` whose controller holds `seat` for `holder`.
async fn held_actor(
    seat: &str,
    holder: Holder,
    gate: GateConfig,
) -> (
    Arc<MemJournal>,
    Arc<SimBroker>,
    stadium::actor::StadiumHandle,
) {
    let journal = Arc::new(MemJournal::new());
    let sim = Arc::new(SimBroker::new());
    let halt = test_halt(journal.clone());
    assert!(halt.hold(seat, holder, "stop it").await.unwrap());
    let handle = support::spawn_with_passes(
        "5RH00000",
        journal.clone(),
        RiskGate::new(gate),
        sim.clone(),
        "tok",
        Clock::Wall,
        halt,
    );
    (journal, sim, handle)
}

#[tokio::test]
async fn a_requested_halt_refuses_the_sources_new_order() {
    let (journal, _sim, handle) = held_actor("demo", Holder::Person, gate_cfg()).await;
    let intent = condor_intent();
    let out = handle.submit_working(intent.clone()).await.unwrap();
    assert!(refused_for_a_hold(&out, "seat:demo"), "{out:?}");
    let evs = journal.events_since("5RH00000", None).await.unwrap();
    assert!(
        evs.iter().any(|e| matches!(&e.kind,
            EventKind::IntentRejected { intent_id, .. } if *intent_id == intent.intent_id)),
        "the refusal is journaled"
    );
    assert!(
        !evs.iter().any(|e| matches!(
            e.kind,
            EventKind::IntentReceived { .. } | EventKind::OrderAcked { .. }
        )),
        "refused at admission, before the commit and the wire"
    );
}

#[tokio::test]
async fn a_requested_halt_admits_its_exit() {
    let (_journal, _sim, handle) = held_actor("demo", Holder::Source, gate_cfg()).await;
    let own = handle.submit_working(condor_intent()).await.unwrap();
    assert!(refused_for_a_hold(&own, "seat:demo"), "{own:?}");
    let exit = as_source(
        &condor_intent(),
        OrderSource::Exit(Box::new(OrderSource::Seat("demo".into()))),
    );
    let out = handle.submit_working(exit).await.unwrap();
    assert!(
        matches!(out, SubmitOutcome::Accepted { .. }),
        "the exit Taji holds for a held source still reaches the venue: {out:?}"
    );
}

#[tokio::test]
async fn a_hold_never_refuses_a_human_order() {
    let (_journal, _sim, handle) = held_actor("demo", Holder::Person, gate_cfg()).await;
    let own = handle.submit_working(condor_intent()).await.unwrap();
    assert!(refused_for_a_hold(&own, "seat:demo"), "{own:?}");
    let out = handle
        .submit_working(as_source(&condor_intent(), OrderSource::Human))
        .await
        .unwrap();
    assert!(matches!(out, SubmitOutcome::Accepted { .. }), "{out:?}");
}

#[tokio::test]
async fn a_hold_on_a_seat_named_human_refuses_no_human_or_flatten_order() {
    let mut cfg = gate_cfg();
    let row = cfg.sources["seat:demo"].clone();
    for key in ["seat:human", "eod_flatten", "emergency_flatten"] {
        cfg.sources.insert(key.into(), row.clone());
    }
    let (_journal, _sim, handle) = held_actor("human", Holder::Agent, cfg).await;
    let seat = as_source(&condor_intent(), OrderSource::Seat("human".into()));
    let out = handle.submit_working(seat).await.unwrap();
    assert!(refused_for_a_hold(&out, "seat:human"), "{out:?}");
    for source in [
        OrderSource::Human,
        OrderSource::Agent("taji-agent".into()),
        OrderSource::EodFlatten,
        OrderSource::EmergencyFlatten,
    ] {
        let out = handle
            .submit_working(as_source(&condor_intent(), source.clone()))
            .await
            .unwrap();
        assert!(
            matches!(out, SubmitOutcome::Accepted { .. }),
            "{source:?}: {out:?}"
        );
    }
}

/// A hold and its release on the actor's own controller leave an expired row refused: the
/// hold refuses its order, and once released rule 1 does, on the actor's clock.
#[tokio::test]
async fn a_released_expired_row_is_still_refused() {
    let at: jiff::Timestamp = "2026-01-02T15:00:00Z".parse().unwrap();
    let mut gate = gate_cfg();
    gate.sources.get_mut("seat:demo").unwrap().expires = Some(at);
    let journal = Arc::new(MemJournal::new());
    let halt = test_halt(journal.clone());
    let handle = support::spawn_with_passes(
        "5RH00000",
        journal.clone(),
        RiskGate::new(gate),
        Arc::new(SimBroker::new()),
        "tok",
        Clock::Wall,
        halt.clone(),
    );
    assert!(halt.hold("demo", Holder::Person, "stop").await.unwrap());
    let out = handle.submit_working(condor_intent()).await.unwrap();
    assert!(refused_for_a_hold(&out, "seat:demo"), "{out:?}");

    assert!(halt.release("demo", Holder::Person).await);
    let out = handle.submit_working(condor_intent()).await.unwrap();
    assert!(
        matches!(&out, SubmitOutcome::Rejected(RejectReason::Expired { source, at: when })
            if source == "seat:demo" && *when == at),
        "{out:?}"
    );
}

#[tokio::test]
async fn unknown_then_resolve_resubmits_same_key_and_fills() {
    let journal = Arc::new(MemJournal::new());
    let sim = Arc::new(SimBroker::new());
    let handle = support::spawn_with_passes(
        "5RH00000",
        journal.clone(),
        RiskGate::new(gate_cfg()),
        sim.clone(),
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    let intent = condor_intent_for("5RH00000");
    sim.script(
        &intent.intent_id.to_string(),
        Script::UnknownThenResolve { fail_polls: 2 },
    );
    handle.submit(intent.clone()).await.unwrap();
    let evs = journal.events_since("5RH00000", None).await.unwrap();
    assert!(
        evs.iter().any(|e| matches!(
            &e.kind,
            EventKind::OrderTerminated {
                state: TerminalState::Filled,
                ..
            }
        )),
        "Unknown-outcome retries must converge to a Filled terminal"
    );
    // NOTE: `UnknownThenResolve` returns Network (no leg data) on every poll up
    // to `fail_polls`, then ONE filled poll with each leg's execution
    // delivered exactly once -- it never re-delivers the same execution_id,
    // so "4 not 8" here is structurally guaranteed by the script (there is no
    // duplicate delivery to dedupe against). This test proves: an
    // Unknown-outcome retry sequence converges to a Filled terminal, and each
    // of the 4 legs is committed exactly once. It does NOT exercise dedup --
    // that is `duplicate_execution_dedups_to_four_leg_fills` below (e2e) and
    // `journal_contract.rs` (unit-level, same execution_id delivered twice).
    let fills = evs
        .iter()
        .filter(|e| matches!(e.kind, EventKind::LegFilled { .. }))
        .count();
    assert_eq!(fills, 4, "4 legs, each committed once");
}

#[tokio::test]
async fn duplicate_execution_dedups_to_four_leg_fills() {
    // `DuplicateExecution` re-delivers the SAME execution_id on every poll,
    // but resolves to "filled" on the FIRST poll -- the pass journals the
    // 4 LegFilled rows + terminal on that first observation, so this test
    // does not exercise cross-poll re-delivery dedup (that unit-level case -- same (broker, execution_id)
    // observed twice -- is covered directly in journal_contract.rs via the
    // journal's unique index). What this DOES prove at the integration
    // level: the pass's leg-execution projection yields exactly
    // one LegFilled per leg (no double-count) for a single observed status.
    let journal = Arc::new(MemJournal::new());
    let sim = Arc::new(SimBroker::new());
    let handle = support::spawn_with_passes(
        "5RH00000",
        journal.clone(),
        RiskGate::new(gate_cfg()),
        sim.clone(),
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    let intent = condor_intent();
    sim.script(&intent.intent_id.to_string(), Script::DuplicateExecution);
    let out = handle.submit(intent.clone()).await.unwrap();
    assert!(matches!(out, SubmitOutcome::Accepted { .. }));
    let evs = journal.events_since("5RH00000", None).await.unwrap();
    let fills = evs
        .iter()
        .filter(|e| matches!(e.kind, EventKind::LegFilled { .. }))
        .count();
    assert_eq!(
        fills, 4,
        "exactly 4 leg fills, one per leg, from the single observed status"
    );
    assert!(evs.iter().any(|e| matches!(
        &e.kind,
        EventKind::OrderTerminated {
            state: TerminalState::Filled,
            ..
        }
    )));
}

// `start_paused`: the 12 s wait auto-advances; no assertion reads real time.
#[tokio::test(start_paused = true)]
async fn a_submit_past_its_wait_leaves_the_order_open() {
    // The order rests past `submit`'s 12 s wait: the reply is `Accepted` and
    // nothing fabricates a terminal.
    let journal = Arc::new(MemJournal::new());
    let sim = Arc::new(SimBroker::new());
    let handle = support::spawn_with_passes(
        "5RH00000",
        journal.clone(),
        RiskGate::new(gate_cfg()),
        sim.clone(),
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    let intent = condor_intent();
    let started = tokio::time::Instant::now();
    let out = handle.submit(intent.clone()).await.unwrap();
    assert!(started.elapsed() >= Duration::from_secs(12));
    assert!(matches!(out, SubmitOutcome::Accepted { .. }));
    let evs = journal.events_since("5RH00000", None).await.unwrap();
    let acks = evs
        .iter()
        .filter(|e| matches!(e.kind, EventKind::OrderAcked { .. }))
        .count();
    let terminals = evs
        .iter()
        .filter(|e| matches!(e.kind, EventKind::OrderTerminated { .. }))
        .count();
    assert_eq!(acks, 1, "order was acked");
    assert_eq!(terminals, 0, "the wait's end must NOT fabricate a terminal");
}

// `start_paused`: same reason as the test above.
#[tokio::test(start_paused = true)]
async fn persistent_unknown_leaves_order_open() {
    // The venue cannot say the order's state on any listing: the acked order
    // stays OPEN, with no fabricated terminal and no Err.
    let journal = Arc::new(MemJournal::new());
    let sim = Arc::new(SimBroker::new());
    let handle = support::spawn_with_passes(
        "5RH00000",
        journal.clone(),
        RiskGate::new(gate_cfg()),
        sim.clone(),
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    let intent = condor_intent();
    sim.script(
        &intent.intent_id.to_string(),
        Script::UnknownThenResolve {
            fail_polls: u32::MAX,
        },
    );
    let out = handle.submit(intent.clone()).await.unwrap();
    assert!(matches!(out, SubmitOutcome::Accepted { .. }));
    let evs = journal.events_since("5RH00000", None).await.unwrap();
    let acks = evs
        .iter()
        .filter(|e| matches!(e.kind, EventKind::OrderAcked { .. }))
        .count();
    let terminals = evs
        .iter()
        .filter(|e| matches!(e.kind, EventKind::OrderTerminated { .. }))
        .count();
    assert_eq!(acks, 1, "order was acked");
    assert_eq!(
        terminals, 0,
        "an unreadable order must NOT fabricate a terminal: {evs:?}"
    );
}

/// Wraps `SimBroker`; `place_option_order` blocks on `gate.notified().await`
/// (a genuine `.await` suspension point -- NOT a wall-clock delay) BEFORE
/// delegating to `inner`. Used by `two_accounts_progress_independently` to
/// force account A's actor task to genuinely SUSPEND before its order ever
/// reaches the broker, so the test can prove account B's actor task
/// completes independently of A's stall, not merely that both eventually
/// finish under a fast, non-suspending simulated delay. Delegates the other
/// `ExecutionOps` read methods untouched (same pattern as `AssertCommittedBroker`
/// in `stadium/src/actor.rs`).
struct StalledBroker {
    inner: SimBroker,
    gate: Arc<tokio::sync::Notify>,
}

impl ExecutionOps for StalledBroker {
    fn broker_id(&self) -> &'static str {
        self.inner.broker_id()
    }

    fn capabilities(&self) -> CapabilityMatrix {
        self.inner.capabilities()
    }

    fn expected_ref(&self, intent: &OrderIntent) -> Option<String> {
        self.inner.expected_ref(intent)
    }

    fn place_order(
        &self,
        token: &str,
        intent: &OrderIntent,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        // Copy borrowed input to owned data BEFORE Box::pin (sim.rs
        // convention): the trait's elided lifetimes make `token`/`intent`
        // independent of `&self`, so the returned future can only capture
        // owned values plus `self`.
        let token = token.to_string();
        let intent = intent.clone();
        Box::pin(async move {
            self.gate.notified().await;
            self.inner.place_order(&token, &intent).await
        })
    }

    fn order_status(
        &self,
        token: &str,
        order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        self.inner.order_status(token, order_id)
    }

    fn orders_since(
        &self,
        token: &str,
        account: &str,
        since: jiff::Timestamp,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>> {
        self.inner.orders_since(token, account, since)
    }

    fn positions(
        &self,
        token: &str,
        account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>>
    {
        self.inner.positions(token, account)
    }

    fn cancel_order(
        &self,
        token: &str,
        order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
        self.inner.cancel_order(token, order_id)
    }
}

#[tokio::test]
async fn two_accounts_progress_independently() {
    // Genuine per-account independence proof: under
    // SimBroker's fully-synchronous futures, a merely-long fill latency
    // (e.g. `FillAfterPolls(20)`) never actually
    // suspends A's task, so `tokio::join!` completing both proves nothing
    // about independence -- it would pass even under a single serialized
    // writer. Here, account A's actor task genuinely SUSPENDS on a real
    // `tokio::sync::Notify` `.await` before its order ever reaches the
    // broker; account B (separate mailbox, separate task, plain SimBroker)
    // must complete WHILE A remains blocked.
    let journal = Arc::new(MemJournal::new());
    let gate = Arc::new(tokio::sync::Notify::new());
    let ia = condor_intent_for("acctA");
    let ib = condor_intent_for("acctB");
    let stalled = StalledBroker {
        inner: SimBroker::new(),
        gate: gate.clone(),
    };
    stalled
        .inner
        .script(&ia.intent_id.to_string(), Script::FillAfterPolls(1));
    let stalled = Arc::new(stalled);
    let sim_b = Arc::new(SimBroker::new());
    sim_b.script(&ib.intent_id.to_string(), Script::FillAfterPolls(1));

    let h_a = support::spawn_with_passes(
        "acctA",
        journal.clone(),
        RiskGate::new(gate_cfg_for("acctA")),
        stalled,
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    let h_b = support::spawn_with_passes(
        "acctB",
        journal.clone(),
        RiskGate::new(gate_cfg_for("acctB")),
        sim_b,
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );

    // Spawn A's submit as its own task WITHOUT awaiting it here. It will
    // commit IntentReceived, then suspend inside
    // `StalledBroker::place_order` on `gate.notified()` until this
    // test calls `gate.notify_one()` below.
    let a_task = tokio::spawn(async move { h_a.submit(ia).await });

    // Load-bearing assertion: B must complete here, BEFORE the gate has
    // been notified anywhere in this test. A therefore CANNOT have
    // progressed past its stall at this point -- the ordering is enforced
    // by program order (the gate literally has no permit yet), not merely
    // hoped for via scheduling luck.
    let b = h_b.submit(ib).await.unwrap();
    assert!(
        matches!(b, SubmitOutcome::Accepted { .. }),
        "acctB must complete independently while acctA is still suspended"
    );

    // Release A and confirm it also completes (independence, not deadlock).
    gate.notify_one();
    let a = a_task.await.unwrap().unwrap();
    assert!(matches!(a, SubmitOutcome::Accepted { .. }));
}

#[tokio::test]
async fn crash_between_intent_and_post_leaves_lone_intent_for_reconcile() {
    // Simulate the crash by journaling ONLY IntentReceived (no ack) — the shape
    // the reconciler Phase A must classify. Assert the journal is exactly that.
    let journal = MemJournal::new();
    let intent = condor_intent_for("5RH00000");
    journal
        .append_money(&[NewEvent::new(
            "5RH00000",
            "2026-07-06T14:30:00Z".parse().unwrap(),
            EventKind::IntentReceived {
                intent: intent.clone(),
            },
        )])
        .await
        .unwrap();
    let evs = journal.events_since("5RH00000", None).await.unwrap();
    assert_eq!(evs.len(), 1);
    assert!(matches!(evs[0].kind, EventKind::IntentReceived { .. }));
    assert!(
        !evs.iter()
            .any(|e| matches!(e.kind, EventKind::OrderAcked { .. })),
        "crash-mid-POST: intent with no ack — Phase A recovers this"
    );
}

/// GateConfig that allows a `seat:beta` FUTURES order for `account`.
fn future_gate_cfg_for(account: &str) -> GateConfig {
    let toml_str = format!(
        r#"
        [sources."seat:beta"]
        kill = false
        max_ref_price_age_ms = 60000
        capped_only = false
        max_intents_per_minute = 100
        notional_cap = "250000"
        max_contracts = "1000000"
        max_future_contracts = "1000000"
        allow = ["{account}/Future"]
        [sources."seat:beta".position_limits]
    "#
    );
    toml::from_str(&toml_str).unwrap()
}

/// Local replica of `sim::tests_support::future_intent` (that helper is
/// `#[cfg(test)]`-gated inside `sim.rs`, so it is compiled out of the rlib this
/// external test links — same reason as `condor_intent_for`). A 1-lot MNQZ26
/// market order for `account`.
fn future_market_intent_for(account: &str) -> OrderIntent {
    OrderIntent {
        hedge_ref: None,
        intent_id: taji_brokerage::ids::mint("intent"),
        account: account.into(),
        source: OrderSource::Seat("beta".into()),
        ref_price: Decimal::new(2100000, 2),
        ref_price_asof: Clock::Wall.now(),
        kind: OrderKind::Order {
            instrument: Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 12,
            },
            side: Side::Buy,
            qty: Decimal::new(2, 0),
            entry: Some(taji_brokerage::intent::Exec::Market),
            exits: vec![],
            tif: Tif::Ioc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        },
    }
}

/// A FUTURES market order flows end-to-end through the neutral
/// execution core: submit -> gate -> journal (intent-before-wire) -> SimBroker
/// -> per-leg `LegFilled` (keyed on the contract) -> Filled terminal, and the
/// rebuilt `Projections` show the correct net on `Instrument::Future`.
#[tokio::test]
async fn future_market_order_e2e_fills_and_projects_future_position() {
    let journal = Arc::new(MemJournal::new());
    let sim = Arc::new(SimBroker::new());
    let handle = support::spawn_with_passes(
        "5RH00000",
        journal.clone(),
        RiskGate::new(future_gate_cfg_for("5RH00000")),
        sim.clone(),
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    let intent = future_market_intent_for("5RH00000");
    // No script needed: SimBroker's default paper FillPolicy fills a future
    // after 1 poll at the intent's ref_price.
    let out = handle.submit(intent.clone()).await.unwrap();
    assert!(matches!(out, SubmitOutcome::Accepted { .. }));

    let evs = journal.events_since("5RH00000", None).await.unwrap();
    let fills = evs
        .iter()
        .filter(|e| matches!(e.kind, EventKind::LegFilled { .. }))
        .count();
    assert_eq!(fills, 1, "a 1-leg future produces exactly one LegFilled");
    // The fill carries the contract as its instrument_id and no per-fill fee.
    assert!(evs.iter().any(|e| matches!(
        &e.kind,
        EventKind::LegFilled { instrument_id, fee, .. }
            if instrument_id == "MNQZ26" && fee.is_none()
    )));
    assert!(evs.iter().any(|e| matches!(
        &e.kind,
        EventKind::OrderTerminated {
            state: TerminalState::Filled,
            ..
        }
    )));

    let proj = stadium::projection::Projections::from_events(&evs);
    let fut_key = taji_brokerage::intent::Instrument::Future {
        root: "MNQ".into(),
        year: 2026,
        month: 12,
    };
    assert_eq!(
        proj.position("5RH00000", &fut_key),
        Decimal::new(2, 0),
        "Buy 2 MNQZ26 nets +2 on the Future key"
    );
}

// ── place_order error-contract pins ───────────────────
//
// The retain-not-halt contract already exists end to end in shared code: the taji adapter maps `DefinitiveReject -> OrderRejected`, `Duplicate ->
// Provider` (definitely live at the venue), `Ambiguous -> Network` (may be
// live); the actor (`actor.rs:250-268`, no-halt at `:98`) journals a terminal
// only for `OrderRejected`, RETAINS the intent (as `IntentReceived`-without-ack)
// for any other `BrokerageError` (answering `AmbiguousSubmit` for `Provider` and
// `Network`), and never halts on either; reconcile
// Phase A (`reconcile.rs`) recovers a retained intent by EXACT ref_id/intent_id
// match. These pins drive stadium's actor + a stub broker on an equity `Moc`
// intent to PIN that contract.
//
// HONESTY SCOPE: see the note on `retention_then_reconcile_adopts`
// below for exactly what t1/t2 do and do not prove about the real
// venue-adapter coid path.

/// GateConfig allowing a `seat:alpha` EQUITY order for `account`.
fn alpha_equity_gate_cfg_for(account: &str) -> GateConfig {
    let toml_str = format!(
        r#"
        [sources."seat:alpha"]
        kill = false
        max_ref_price_age_ms = 60000
        capped_only = false
        max_intents_per_minute = 100
        notional_cap = "250000"
        max_contracts = "1000000"
        max_future_contracts = "1000000"
        allow = ["{account}/Equity"]
        [sources."seat:alpha".position_limits]
    "#
    );
    toml::from_str(&toml_str).unwrap()
}

/// Local replica of `sim::tests_support::equity_intent` (that helper is
/// `#[cfg(test)]`-gated inside `sim.rs`, so it is compiled out of the rlib this
/// external test links -- same reason as `condor_intent_for`). A
/// single-leg equity `Moc` BUY for `account`; `ref_price_asof` is stamped from
/// `clock` so the gate's staleness rule stays ~0 under the injected clock.
fn alpha_moc_intent_for(account: &str, clock: &Clock) -> OrderIntent {
    OrderIntent {
        hedge_ref: None,
        intent_id: taji_brokerage::ids::mint("intent"),
        account: account.into(),
        source: OrderSource::Seat("alpha".into()),
        ref_price: Decimal::new(10000, 2),
        ref_price_asof: clock.now(),
        kind: OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "SPY".into(),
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

/// Which mapped `BrokerageError` `place_order` returns: the three the
/// error contract exercises (`Provider`, `Ambiguous -> Network`,
/// `DefinitiveReject -> OrderRejected`), and `NotSent`, a place that failed
/// before the request left.
enum PlaceFail {
    Provider,
    Network,
    Rejected,
    NotSent,
}

/// A stub `ExecutionOps` whose `place_order` fails with a chosen mapped
/// `BrokerageError`, and whose `orders_since` returns a caller-supplied set of
/// broker orders (the "live order at the venue" a retained-intent reconcile pass
/// must adopt). `place_order` + `orders_since` are the only meaningful methods;
/// the rest are inert stubs (the pins never track, never read positions).
struct PlaceFailBroker {
    fail: PlaceFail,
    orders: Vec<OrderSnapshot>,
}

impl ExecutionOps for PlaceFailBroker {
    fn broker_id(&self) -> &'static str {
        "sim"
    }
    fn capabilities(&self) -> CapabilityMatrix {
        CapabilityMatrix::default()
    }
    // Models the SimBroker convention (`ref_id = intent_id.to_string()`, per
    // the honesty note on `retention_then_reconcile_adopts`): the retained live
    // order echoes this, so reconcile Phase A adopts it by exact match.
    fn expected_ref(&self, intent: &OrderIntent) -> Option<String> {
        Some(intent.intent_id.to_string())
    }
    fn place_order(
        &self,
        _token: &str,
        _intent: &OrderIntent,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        let err = match &self.fail {
            PlaceFail::Provider => {
                BrokerageError::Provider("stub: Provider (venue holds it)".into())
            }
            PlaceFail::Network => {
                BrokerageError::Network("stub: Ambiguous -> Network (may be live)".into())
            }
            PlaceFail::Rejected => {
                BrokerageError::OrderRejected("stub: DefinitiveReject -> OrderRejected".into())
            }
            PlaceFail::NotSent => BrokerageError::NotSent(
                "stub: the token fetch failed -- NO ORDER WAS PLACED".into(),
            ),
        };
        Box::pin(async move { Err(err) })
    }
    fn order_status(
        &self,
        _token: &str,
        _order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        Box::pin(async {
            Err(BrokerageError::Unsupported(
                "PlaceFailBroker: order_status unused (place fails before tracking)".into(),
            ))
        })
    }
    fn orders_since(
        &self,
        _token: &str,
        _account: &str,
        _since: jiff::Timestamp,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>> {
        let orders = self.orders.clone();
        Box::pin(async move { Ok(orders) })
    }
    fn positions(
        &self,
        _token: &str,
        _account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>>
    {
        Box::pin(async { Ok(vec![]) })
    }
    fn cancel_order(
        &self,
        _token: &str,
        _order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
        Box::pin(async { Ok(()) })
    }
}

/// Shared body for t1/t2: a `Provider` (Duplicate) or `Network` (Ambiguous)
/// `place_order` error must RETAIN the intent -- NO `OrderTerminated`, NO halt,
/// the `IntentReceived`-without-ack stays visible to reconcile Phase A -- and a
/// subsequent `reconcile_pass` ADOPTS the live order by exact ref_id/intent_id
/// match.
///
/// HONESTY SCOPE: this stub echoes
/// `ref_id = intent_id.to_string()`, modeling the SimBroker / ref-staking-adapter
/// contract (`SimBroker`'s `ref_convention`). It proves the stadium-side
/// retain-not-halt + reconcile-Phase-A adoption mechanism GIVEN a matching ref.
/// It does NOT exercise a real coid-echoing adapter, which echoes
/// `ref_id = coid`
/// -- a value derived from session_date+leg+symbol, NOT `intent_id` (a
/// seat may set `intent_id` to a minted id). That live ref shape and its
/// reconcile handling are a SEPARATE path this test does not verify.
async fn retention_then_reconcile_adopts(fail: PlaceFail) {
    let account = "5RH00000";
    let vc = Arc::new(VirtualClock::new("2026-07-06T14:30:00Z".parse().unwrap()));
    let clock = Clock::Virtual(vc);
    let journal = Arc::new(MemJournal::new());
    let intent = alpha_moc_intent_for(account, &clock);
    // The live venue order the reconcile pass will discover: a stub echoing
    // OUR intent_id as its `ref_id` (the SimBroker contract, sim.rs:160),
    // NOT the real adapter's coid shape -- see the honesty
    // scope note on `retention_then_reconcile_adopts` above.
    let live_order = OrderSnapshot {
        native_id: None,
        order_id: "venue-ord-1".into(),
        ref_id: Some(intent.intent_id.to_string()),
        state: "confirmed".into(),
        cancelable: true,
        legs: vec![],
        asked: None,
        why: None,
    };
    let broker = Arc::new(PlaceFailBroker {
        fail,
        orders: vec![live_order],
    });
    let ops: Arc<dyn ExecutionOps> = broker.clone();
    let dir = std::env::temp_dir().join(format!(
        "stadium_m5d_fc_retain_{}",
        taji_brokerage::ids::mint("test")
    ));
    let halt = Arc::new(HaltController::new(journal.clone(), dir, clock.clone()));
    // No pass loop: the test runs the one pass itself, after the retention check.
    let handle = AccountActor::spawn(
        account,
        journal.clone(),
        RiskGate::new(alpha_equity_gate_cfg_for(account)),
        ops.clone(),
        "tok",
        clock.clone(),
        halt.clone(),
        AccountSignals::new(),
    );

    // The error propagates retained, not terminal: `Provider` and `Network` (the venue may
    // have acted) both as AmbiguousSubmit.
    let res = handle.submit(intent.clone()).await;
    assert!(
        matches!(res, Err(StadiumError::AmbiguousSubmit { .. })),
        "a Provider/Network place error must propagate retained: {res:?}"
    );

    // Retention: IntentReceived present, NO OrderAcked, NO OrderTerminated.
    let evs = journal.events_since(account, None).await.unwrap();
    assert!(
        evs.iter().any(|e| matches!(
            &e.kind,
            EventKind::IntentReceived { intent: i } if i.intent_id == intent.intent_id
        )),
        "the intent is retained as IntentReceived-without-ack"
    );
    assert!(
        !evs.iter()
            .any(|e| matches!(e.kind, EventKind::OrderAcked { .. })),
        "place failed -- no ack"
    );
    assert!(
        !evs.iter()
            .any(|e| matches!(e.kind, EventKind::OrderTerminated { .. })),
        "a Provider/Network error must NOT journal a terminal (retention, not termination)"
    );

    // No halt: a Brokerage error never halts the actor loop (actor.rs:98).
    assert!(
        !halt.is_halted(&HaltScope::Global),
        "a Brokerage error must not halt globally"
    );
    assert!(
        !halt.is_halted(&HaltScope::Source("seat:alpha".into())),
        "a Brokerage error must not halt the source"
    );

    // reconcile Phase A adopts the live order by exact ref/intent match.
    // Reconcile_pass takes the QUERY-ONLY view; this test also spawns an
    // actor with the full `ops`, so wrap a separate reconcile view for the pass.
    let recon_ops: Arc<dyn ReconcileOps> = Arc::new(ReconcileView::new(ops.clone()));
    let outcome = listed_pass(
        account,
        &journal,
        &recon_ops,
        None,
        "tok",
        "2026-07-06T15:00:00Z".parse().unwrap(),
        &halt,
    )
    .await
    .unwrap();
    assert!(
        matches!(outcome.findings, PassFindings::Compared { patches_applied, .. } if patches_applied >= 1),
        "reconcile Phase A must adopt the retained intent's live order: {outcome:?}"
    );
    let after = journal.events_since(account, None).await.unwrap();
    assert!(
        after.iter().any(|e| matches!(
            &e.kind,
            EventKind::OrderAcked { intent_id, broker, .. }
                if *intent_id == intent.intent_id && broker == "reconciler"
        )),
        "adoption journals a reconciler OrderAcked bound to the intent_id -- proves the \
         stadium mechanism GIVEN a ref that already matches intent_id (SimBroker \
         contract); does NOT prove a real adapter's coid reaches Phase A"
    );
}

/// t1: a `Provider` error on a place the venue holds is RETAINED and adopted
/// by reconcile Phase A.
#[tokio::test]
async fn place_provider_error_retains_intent_and_reconcile_adopts() {
    retention_then_reconcile_adopts(PlaceFail::Provider).await;
}

/// t2: `Ambiguous -> Network` ("may be live") gets the SAME
/// retention + Phase-A adoption as t1.
#[tokio::test]
async fn place_network_error_retains_intent_and_reconcile_adopts() {
    retention_then_reconcile_adopts(PlaceFail::Network).await;
}

/// t3: `DefinitiveReject -> OrderRejected` is a NORMAL
/// non-halting terminal -- the actor journals `OrderTerminated{Rejected,
/// BrokerWire}`, returns `Ok(WireRejected)`, does
/// NOT halt, and RETAINS nothing (a subsequent reconcile finds the intent already
/// terminated and adopts nothing EVEN WHEN a broker order with a ref_id matching
/// the terminated intent_id is present -- so this leg proves Phase A's
/// terminated-skip runs before the
/// ref_id match, rather than merely observing that no broker order was ever
/// supplied).
///
/// This is the ACTOR half. The routing half -- that the reply reaches
/// `HostSeat::on_intent_rejected` -- belongs to a host, which cannot live here:
/// this crate has no dispatch seam.
#[tokio::test]
async fn place_rejected_error_journals_terminal_no_halt_no_retention() {
    let account = "5RH00000";
    let vc = Arc::new(VirtualClock::new("2026-07-06T14:30:00Z".parse().unwrap()));
    let clock = Clock::Virtual(vc);
    let journal = Arc::new(MemJournal::new());
    let intent = alpha_moc_intent_for(account, &clock);
    // Supply a broker order whose ref_id
    // MATCHES the terminated intent's intent_id, so the "no retention" leg
    // below is non-vacuous -- it must prove Phase A skips it BECAUSE the
    // intent is terminated (reconcile.rs:194-196), not merely because no
    // broker order was ever supplied (an empty `orders: vec![]` would pass
    // this assertion even if the terminated-skip check regressed).
    let live_order_matching_terminated_intent = OrderSnapshot {
        native_id: None,
        order_id: "venue-ord-rejected-1".into(),
        ref_id: Some(intent.intent_id.to_string()),
        state: "confirmed".into(),
        cancelable: true,
        legs: vec![],
        asked: None,
        why: None,
    };
    let broker = Arc::new(PlaceFailBroker {
        fail: PlaceFail::Rejected,
        orders: vec![live_order_matching_terminated_intent],
    });
    let ops: Arc<dyn ExecutionOps> = broker.clone();
    let dir = std::env::temp_dir().join(format!(
        "stadium_m5d_fc_reject_{}",
        taji_brokerage::ids::mint("test")
    ));
    let halt = Arc::new(HaltController::new(journal.clone(), dir, clock.clone()));
    let handle = support::spawn_with_passes(
        account,
        journal.clone(),
        RiskGate::new(alpha_equity_gate_cfg_for(account)),
        ops.clone(),
        "tok",
        clock.clone(),
        halt.clone(),
    );

    // OrderRejected is a normal non-halting terminal -> `Ok(WireRejected)`.
    //
    // Not `Accepted`: the dispatch seam routes `Accepted` to `on_submit_accepted`
    // (typically log-only), so a seat would keep a speculatively-booked mirror row
    // for an order that does not exist -- from which the next bar's safety net
    // could emit a REAL flatten against a FLAT account.
    let res = handle.submit(intent.clone()).await.unwrap();
    let SubmitOutcome::WireRejected { intent_id, reason } = &res else {
        panic!(
            "an OrderRejected place is a normal non-halting terminal -> Ok(WireRejected), NOT \
             Accepted and NOT Rejected (which means 'refused above the POST'): {res:?}"
        );
    };
    assert_eq!(
        *intent_id, intent.intent_id,
        "the reply must name this intent"
    );
    assert!(
        matches!(reason, RejectReason::VenueRefused { .. }),
        "the reply must carry the one RejectReason variant the pre-wire gate never mints, so a \
         seat can tell 'the venue refused it' from 'the gate refused it': {reason:?}"
    );

    let evs = journal.events_since(account, None).await.unwrap();
    assert!(
        evs.iter().any(|e| matches!(
            &e.kind,
            EventKind::OrderTerminated {
                intent_id,
                state: TerminalState::Rejected,
                terminal_source: TerminalSource::BrokerWire,
                ..
            } if *intent_id == intent.intent_id
        )),
        "OrderRejected journals OrderTerminated{{Rejected, BrokerWire}}"
    );
    assert!(
        !evs.iter()
            .any(|e| matches!(e.kind, EventKind::OrderAcked { .. })),
        "rejected -> no ack"
    );

    // No halt.
    assert!(!halt.is_halted(&HaltScope::Global));
    assert!(!halt.is_halted(&HaltScope::Source("seat:alpha".into())));

    // No retention: reconcile Phase A skips a terminated intent -> adopts
    // nothing, EVEN THOUGH a broker order with a matching ref_id exists above
    // (reconcile.rs:194-196 checks the terminated-set before the ref_id
    // match) -- this leg is non-vacuous and would fail if the
    // terminated-skip regressed.
    // Wrap a separate QUERY-ONLY view for the pass (the actor above holds
    // the full `ops`).
    let recon_ops: Arc<dyn ReconcileOps> = Arc::new(ReconcileView::new(ops.clone()));
    let outcome = listed_pass(
        account,
        &journal,
        &recon_ops,
        None,
        "tok",
        "2026-07-06T15:00:00Z".parse().unwrap(),
        &halt,
    )
    .await
    .unwrap();
    let after = journal.events_since(account, None).await.unwrap();
    assert!(
        !after.iter().any(|e| matches!(
            &e.kind,
            EventKind::OrderAcked { broker, .. } if broker == "reconciler"
        )),
        "a terminated intent is NOT retained -- reconcile Phase A must skip it even with a \
         ref_id-matching broker order present (reconcile.rs:194-196): {outcome:?}"
    );
}

/// A place that failed before the request left (`NotSent`) is a definite
/// reject, never the `AmbiguousSubmit` a `Network` after it answers.
#[tokio::test]
async fn place_not_sent_is_rejected_never_ambiguous() {
    let account = "5RH00000";
    let clock = Clock::Virtual(Arc::new(VirtualClock::new(
        "2026-07-06T14:30:00Z".parse().unwrap(),
    )));
    let journal = Arc::new(MemJournal::new());
    let intent = alpha_moc_intent_for(account, &clock);
    let ops: Arc<dyn ExecutionOps> = Arc::new(PlaceFailBroker {
        fail: PlaceFail::NotSent,
        orders: vec![],
    });
    let dir = std::env::temp_dir().join(format!(
        "stadium_not_sent_{}",
        taji_brokerage::ids::mint("test")
    ));
    let halt = Arc::new(HaltController::new(journal.clone(), dir, clock.clone()));
    let handle = support::spawn_with_passes(
        account,
        journal.clone(),
        RiskGate::new(alpha_equity_gate_cfg_for(account)),
        ops,
        "tok",
        clock.clone(),
        halt.clone(),
    );

    let res = handle.submit(intent.clone()).await;
    assert!(
        matches!(res, Ok(SubmitOutcome::Rejected(_))),
        "a NotSent place is a definite reject: {res:?}"
    );
    let evs = journal.events_since(account, None).await.unwrap();
    assert!(
        evs.iter().any(|e| matches!(
            &e.kind,
            EventKind::IntentRejected { intent_id, .. } if *intent_id == intent.intent_id
        )),
        "{evs:?}"
    );
    assert!(!halt.is_halted(&HaltScope::Global));
}

// ── full-lifecycle regression trap + ack-time echo assert ──

/// Regression trap: a convention-divergent broker
/// -- `SimBroker::with_ref_convention` echoing a HARDCODED coid literal
/// `"alpha-20260629-cls-DELL"` (never derived from intent_id, never imported
/// from an adapter; stadium does not depend on one) -- runs the FULL
/// place -> ack-assert -> poll -> fill -> terminal lifecycle GREEN under the
/// guards. This exact test FAILS on the earlier guard at the first poll, because the
/// old guard compares the echoed coid against `intent_id.to_string()` and halts
/// the track loudly. Proof the guards catch the defect class rather than passing
/// by self-round-trip.
#[tokio::test]
async fn convention_divergent_broker_full_lifecycle_is_green() {
    let journal = Arc::new(MemJournal::new());
    // A coid-shaped constant convention (ref != intent_id) -- the coid-echoing adapter
    // shape modeled with a literal, so this test would have CAUGHT the defect.
    let sim = Arc::new(SimBroker::with_ref_convention(|_intent| {
        "alpha-20260629-cls-DELL".to_string()
    }));
    let handle = support::spawn_with_passes(
        "5RH00000",
        journal.clone(),
        RiskGate::new(future_gate_cfg_for("5RH00000")),
        sim.clone(),
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    // No script: `with_ref_convention` keeps FillAfterPolls(1), so the order
    // fills on the first poll -- but only AFTER the guard accepts the coid echo.
    let intent = future_market_intent_for("5RH00000");
    let out = handle.submit(intent.clone()).await.unwrap();
    assert!(matches!(out, SubmitOutcome::Accepted { .. }));
    let evs = journal.events_since("5RH00000", None).await.unwrap();
    assert!(
        evs.iter()
            .any(|e| matches!(e.kind, EventKind::OrderAcked { .. })),
        "the coid echo passes the ack-time assert -> OrderAcked journaled"
    );
    assert!(
        evs.iter()
            .any(|e| matches!(e.kind, EventKind::LegFilled { .. })),
        "the coid echo passes D1 -> the fill is journaled"
    );
    assert!(
        evs.iter().any(|e| matches!(
            &e.kind,
            EventKind::OrderTerminated {
                state: TerminalState::Filled,
                ..
            }
        )),
        "the full lifecycle is GREEN under the C1 guards (this FAILS at D1 on pre-C1 code)"
    );
}

/// A broker whose `place_order` echoes a ref that DISAGREES with what it stakes
/// via `expected_ref` -- the exact shape the ack-time echo assert
/// must refuse. Only `place_order` + `expected_ref` are meaningful; the reads are
/// inert (the assert fires before any tracking).
struct LyingEchoBroker;

impl ExecutionOps for LyingEchoBroker {
    fn broker_id(&self) -> &'static str {
        "sim"
    }
    fn capabilities(&self) -> CapabilityMatrix {
        CapabilityMatrix::default()
    }
    fn expected_ref(&self, _intent: &OrderIntent) -> Option<String> {
        Some("alpha-20260629-cls-DELL".to_string())
    }
    fn place_order(
        &self,
        _token: &str,
        _intent: &OrderIntent,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        Box::pin(async {
            Ok(OrderSnapshot {
                native_id: None,
                order_id: "venue-1".into(),
                ref_id: Some("WRONG-ECHO".into()), // != expected_ref -> ack assert must refuse
                state: "confirmed".into(),
                cancelable: true,
                legs: vec![],
                asked: None,
                why: None,
            })
        })
    }
    fn order_status(
        &self,
        _token: &str,
        _order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        Box::pin(async {
            Err(BrokerageError::Unsupported(
                "LyingEchoBroker: order_status unused (ack assert fires before tracking)".into(),
            ))
        })
    }
    fn orders_since(
        &self,
        _token: &str,
        _account: &str,
        _since: jiff::Timestamp,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>> {
        Box::pin(async { Ok(vec![]) })
    }
    fn positions(
        &self,
        _token: &str,
        _account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>>
    {
        Box::pin(async { Ok(vec![]) })
    }
    fn cancel_order(
        &self,
        _token: &str,
        _order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
        Box::pin(async { Ok(()) })
    }
}

/// t7: a `place_order` echo that disagrees with `expected_ref`
/// journals NO `OrderAcked` and fails loudly (`Brokerage`) -- disowning is the
/// money-safe direction. The intent is left as IntentReceived-without-ack for
/// reconcile Phase A; a `Brokerage` error does not halt the actor loop.
#[tokio::test]
async fn ack_time_echo_mismatch_journals_no_ack() {
    let journal = Arc::new(MemJournal::new());
    let ops: Arc<dyn ExecutionOps> = Arc::new(LyingEchoBroker);
    let halt = test_halt(journal.clone());
    let handle = support::spawn_with_passes(
        "5RH00000",
        journal.clone(),
        RiskGate::new(future_gate_cfg_for("5RH00000")),
        ops,
        "tok",
        Clock::Wall,
        halt.clone(),
    );
    let intent = future_market_intent_for("5RH00000");
    let res = handle.submit(intent.clone()).await;
    assert!(
        matches!(res, Err(StadiumError::Brokerage(_))),
        "an ack-time echo mismatch propagates as StadiumError::Brokerage: {res:?}"
    );
    let evs = journal.events_since("5RH00000", None).await.unwrap();
    assert!(
        evs.iter().any(|e| matches!(
            &e.kind,
            EventKind::IntentReceived { intent: i } if i.intent_id == intent.intent_id
        )),
        "the intent is retained as IntentReceived-without-ack"
    );
    assert!(
        !evs.iter()
            .any(|e| matches!(e.kind, EventKind::OrderAcked { .. })),
        "the mismatched echo journals NO OrderAcked"
    );
    assert!(
        !halt.is_halted(&HaltScope::Global),
        "a Brokerage error must not halt globally"
    );
}

/// The coverage the Global-scope flip exists for: after a
/// terminal protocol contradiction latches its GLOBAL `ProtocolContradiction`
/// halt, a subsequent seat submit through the SAME node's actor is REFUSED
/// at admission (`Rejected(Halted { Global, ProtocolContradiction })`) with
/// zero wire activity — the fail-closed property a `Source(broker)` scope
/// could not deliver (admission gates on source keys, never venue tags).
#[tokio::test]
async fn protocol_contradiction_halt_blocks_subsequent_admission() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let halt = test_halt(journal.clone());
    let ts: jiff::Timestamp = "2026-07-06T14:30:00Z".parse().unwrap();

    // A Canceled terminal is on file for order o-b1 ...
    let prior_iid = taji_brokerage::ids::mint("intent");
    journal
        .append_money(&[NewEvent::new(
            account,
            ts,
            EventKind::OrderTerminated {
                intent_id: prior_iid,
                order_id: "o-b1".into(),
                state: TerminalState::Canceled,
                terminal_source: TerminalSource::BrokerWire,
                broker: "sim".into(),
                why: None,
            },
        )])
        .await
        .unwrap();
    // ... and a writer attempts the CONTRADICTING Filled: the standard writer
    // sequence (report-append + shared escalation) latches the Global halt.
    let attempt = [NewEvent::new(
        account,
        ts,
        EventKind::OrderTerminated {
            intent_id: prior_iid,
            order_id: "o-b1".into(),
            state: TerminalState::Filled,
            terminal_source: TerminalSource::ReconcilerCorrection,
            broker: "sim".into(),
            why: None,
        },
    )];
    let outcomes = journal.append_money_reporting(&attempt).await.unwrap();
    escalate_terminal_contradictions(&halt, &attempt, &outcomes).await;
    assert!(halt.is_halted(&HaltScope::Global), "Global halt latched");

    // A fresh seat submit is now refused AT ADMISSION.
    let sim = Arc::new(SimBroker::new());
    let handle = support::spawn_with_passes(
        account,
        journal.clone(),
        RiskGate::new(gate_cfg()),
        sim.clone(),
        "tok",
        Clock::Wall,
        halt,
    );
    let intent = condor_intent();
    let out = handle.submit(intent.clone()).await.unwrap();
    match out {
        SubmitOutcome::Rejected(RejectReason::Halted { scope, taxonomy }) => {
            assert_eq!(scope, HaltScope::Global);
            assert_eq!(taxonomy, HaltTaxonomy::ProtocolContradiction);
        }
        other => {
            panic!("expected Rejected(Halted{{Global, ProtocolContradiction}}), got {other:?}")
        }
    }
    // Zero wire activity for the refused intent: no IntentReceived (admission
    // refuses BEFORE the pre-wire commit), no ack — only the IntentRejected row.
    let evs = journal.events_since(account, None).await.unwrap();
    assert!(
        !evs.iter().any(|e| matches!(&e.kind,
            EventKind::IntentReceived { intent: i } if i.intent_id == intent.intent_id)),
        "admission refusal happens before the pre-wire intent commit"
    );
    assert!(
        !evs.iter()
            .any(|e| matches!(e.kind, EventKind::OrderAcked { .. })),
        "no wire POST after the halt"
    );
    assert!(
        evs.iter().any(|e| matches!(&e.kind,
            EventKind::IntentRejected { intent_id, .. } if *intent_id == intent.intent_id)),
        "the refusal is journaled as IntentRejected"
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// The journaled cancel seam (cancel_and_resolve / submit_working).
// ─────────────────────────────────────────────────────────────────────────────

use stadium::actor::CancelOutcome;
use std::sync::atomic::{AtomicU32, Ordering};

/// A broker double that COUNTS `cancel_order` + `order_status` wire calls and
/// otherwise delegates to a real `SimBroker`. Used to prove ZERO wire calls on
/// the cancel replay path and a FRESH POST on re-issue.
struct CancelCountingBroker {
    inner: Arc<SimBroker>,
    cancels: Arc<AtomicU32>,
    statuses: Arc<AtomicU32>,
}

impl ExecutionOps for CancelCountingBroker {
    fn broker_id(&self) -> &'static str {
        self.inner.broker_id()
    }
    fn capabilities(&self) -> CapabilityMatrix {
        self.inner.capabilities()
    }
    fn expected_ref(&self, intent: &OrderIntent) -> Option<String> {
        self.inner.expected_ref(intent)
    }
    fn place_order(
        &self,
        token: &str,
        intent: &OrderIntent,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        self.inner.place_order(token, intent)
    }
    fn order_status(
        &self,
        token: &str,
        order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        self.statuses.fetch_add(1, Ordering::SeqCst);
        self.inner.order_status(token, order_id)
    }
    fn orders_since(
        &self,
        token: &str,
        account: &str,
        since: jiff::Timestamp,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>> {
        self.inner.orders_since(token, account, since)
    }
    fn positions(
        &self,
        token: &str,
        account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>>
    {
        self.inner.positions(token, account)
    }
    fn cancel_order(
        &self,
        token: &str,
        order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
        self.cancels.fetch_add(1, Ordering::SeqCst);
        self.inner.cancel_order(token, order_id)
    }
}

fn count_kind(evs: &[stadium::event::Event], pred: impl Fn(&EventKind) -> bool) -> usize {
    evs.iter().filter(|e| pred(&e.kind)).count()
}

/// Replay guard: a cancel of an already-terminal intent replies
/// `AlreadyTerminal` with ZERO cancel-path wire calls (counting broker double).
#[tokio::test]
async fn cancel_of_already_terminal_intent_is_idempotent_zero_wire() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let sim = Arc::new(SimBroker::new());
    let cancels = Arc::new(AtomicU32::new(0));
    let statuses = Arc::new(AtomicU32::new(0));
    let broker: Arc<dyn ExecutionOps> = Arc::new(CancelCountingBroker {
        inner: sim.clone(),
        cancels: cancels.clone(),
        statuses: statuses.clone(),
    });
    let handle = support::spawn_with_passes(
        account,
        journal.clone(),
        RiskGate::new(gate_cfg()),
        broker,
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    let intent = condor_intent();
    sim.script(&intent.intent_id.to_string(), Script::FillAfterPolls(1));
    // Submit-to-terminal: the order fills and terminalizes.
    handle.submit(intent.clone()).await.unwrap();
    let statuses_after_submit = statuses.load(Ordering::SeqCst);
    assert_eq!(
        cancels.load(Ordering::SeqCst),
        0,
        "submit issues no cancels"
    );

    // Cancel an ALREADY-terminal intent -> AlreadyTerminal, no wire.
    let out = handle
        .cancel_and_resolve(intent.intent_id, "late cancel")
        .await
        .unwrap();
    assert_eq!(out, CancelOutcome::AlreadyTerminal(TerminalState::Filled));
    assert_eq!(
        cancels.load(Ordering::SeqCst),
        0,
        "cancel of a terminal intent issues ZERO cancel_order wire calls"
    );
    assert_eq!(
        statuses.load(Ordering::SeqCst),
        statuses_after_submit,
        "cancel of a terminal intent issues ZERO order_status wire calls"
    );
    // No CancelRequested was committed either (the replay guard precedes step 2).
    let evs = journal.events_since(account, None).await.unwrap();
    assert_eq!(
        count_kind(&evs, |k| matches!(k, EventKind::CancelRequested { .. })),
        0
    );
}

/// Re-issue after crash-mid-cancel: a first CancelRequested is
/// journaled but the process crashed before resolve; the re-issue fires a FRESH
/// wire POST and DEDUPES the journal row (the `cancel:` key retains the first).
#[tokio::test]
async fn reissued_cancel_after_crash_mid_cancel_fresh_post_deduped_row() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let sim = Arc::new(SimBroker::new());
    let cancels = Arc::new(AtomicU32::new(0));
    let statuses = Arc::new(AtomicU32::new(0));
    let broker: Arc<dyn ExecutionOps> = Arc::new(CancelCountingBroker {
        inner: sim.clone(),
        cancels: cancels.clone(),
        statuses: statuses.clone(),
    });
    let handle = support::spawn_with_passes(
        account,
        journal.clone(),
        RiskGate::new(gate_cfg()),
        broker,
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    // Resting condor (no fill script): acked + open, never fills.
    let intent = condor_intent();
    handle.submit_working(intent.clone()).await.unwrap();
    // Recover the venue order_id + broker from the ack.
    let evs = journal.events_since(account, None).await.unwrap();
    let (order_id, tag) = evs
        .iter()
        .find_map(|e| match &e.kind {
            EventKind::OrderAcked {
                order_id, broker, ..
            } => Some((order_id.clone(), broker.clone())),
            _ => None,
        })
        .expect("the resting rung is acked");
    // Simulate the FIRST cancel's pre-wire commit, then a crash (no resolve).
    journal
        .append_money(&[NewEvent::new(
            account,
            Clock::Wall.now(),
            EventKind::CancelRequested {
                intent_id: intent.intent_id,
                order_id: order_id.clone(),
                broker: tag,
                reason: "walk rung 1 timeout".into(),
            },
        )])
        .await
        .unwrap();
    assert_eq!(
        cancels.load(Ordering::SeqCst),
        0,
        "no wire POST yet (crashed)"
    );

    // Re-issue (boot disposal): fresh POST fires; the journal row dedupes.
    let out = handle
        .cancel_and_resolve(intent.intent_id, "boot disposal")
        .await
        .unwrap();
    assert_eq!(
        out,
        CancelOutcome::Canceled,
        "the re-issued cancel resolves"
    );
    assert_eq!(
        cancels.load(Ordering::SeqCst),
        1,
        "the re-issue fired a FRESH cancel_order POST despite the journal dedupe"
    );
    let evs = journal.events_since(account, None).await.unwrap();
    assert_eq!(
        count_kind(&evs, |k| matches!(k, EventKind::CancelRequested { .. })),
        1,
        "the re-issued CancelRequested deduped to the FIRST row"
    );
}

/// Reply-after-commit, Canceled: when `cancel_and_resolve`
/// replies `Canceled`, the `Canceled` terminal is ALREADY durably journaled
/// (the sequential actor writes the terminal in step 4 before the reply).
#[tokio::test]
async fn cancel_and_resolve_canceled_journals_terminal_before_reply() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let sim = Arc::new(SimBroker::new());
    let handle = support::spawn_with_passes(
        account,
        journal.clone(),
        RiskGate::new(gate_cfg()),
        sim.clone(),
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    let intent = condor_intent();
    handle.submit_working(intent.clone()).await.unwrap();
    let out = handle
        .cancel_and_resolve(intent.intent_id, "walk rung 3 timeout")
        .await
        .unwrap();
    assert_eq!(out, CancelOutcome::Canceled);
    // At reply time the Canceled terminal is already durable.
    let evs = journal.events_since(account, None).await.unwrap();
    assert_eq!(
        count_kind(&evs, |k| matches!(
            k,
            EventKind::OrderTerminated {
                state: TerminalState::Canceled,
                ..
            }
        )),
        1,
        "the Canceled terminal is journaled before the Canceled reply (the journal-before-reply barrier)"
    );
    assert_eq!(
        count_kind(&evs, |k| matches!(k, EventKind::CancelRequested { .. })),
        1,
        "the CancelRequested was committed before the wire"
    );
}

/// CancelVsFillRace and FilledInstead reply-after-
/// commit: a cancel that races a fill loses -> `FilledInstead` with fills +
/// Filled terminal already journaled, and the four leg fills journaled once.
#[tokio::test]
async fn cancel_vs_fill_race_replies_filled_instead_fills_once() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let sim = Arc::new(SimBroker::new());
    let handle = support::spawn_with_passes(
        account,
        journal.clone(),
        RiskGate::new(gate_cfg()),
        sim.clone(),
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    let intent = condor_intent();
    sim.script(&intent.intent_id.to_string(), Script::CancelVsFillRace);
    handle.submit_working(intent.clone()).await.unwrap();
    let out = handle
        .cancel_and_resolve(intent.intent_id, "walk rung 2 timeout")
        .await
        .unwrap();
    assert_eq!(out, CancelOutcome::FilledInstead);
    let evs = journal.events_since(account, None).await.unwrap();
    // The Filled terminal is journaled before the reply.
    assert_eq!(
        count_kind(&evs, |k| matches!(
            k,
            EventKind::OrderTerminated {
                state: TerminalState::Filled,
                ..
            }
        )),
        1,
        "Filled terminal journaled before the FilledInstead reply"
    );
    // Four leg fills, each execution_id journaled ONCE (structural dedupe).
    let fills: Vec<_> = evs
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::LegFilled { execution_id, .. } => Some(execution_id.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(fills.len(), 4, "four leg fills");
    let mut uniq = fills.clone();
    uniq.sort();
    uniq.dedup();
    assert_eq!(uniq.len(), 4, "each execution_id journaled exactly once");
}

/// CancelPostFails: the cancel POST errors and no terminal lands
/// in the record within the wait -> `Unresolved`, with ZERO synthesized
/// terminals and the pinned "the cancel request errored" reason.
/// `start_paused` + `Clock::Wall`: the 8 s wait auto-advances, while
/// `Clock::Wall` keeps `ref_price_asof` staleness ~0 so the resting rung admits.
#[tokio::test(start_paused = true)]
async fn cancel_post_fails_and_unreachable_status_is_unresolved_zero_terminals() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let sim = Arc::new(SimBroker::new());
    let handle = support::spawn_with_passes(
        account,
        journal.clone(),
        RiskGate::new(gate_cfg()),
        sim.clone(),
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    let intent = condor_intent();
    sim.script(&intent.intent_id.to_string(), Script::CancelPostFails);
    handle.submit_working(intent.clone()).await.unwrap();
    let out = handle
        .cancel_and_resolve(intent.intent_id, "walk rung 4 timeout")
        .await
        .unwrap();
    match out {
        CancelOutcome::Unresolved { reason } => {
            assert!(
                reason.contains("the cancel request errored")
                    && reason.contains("the venue's record shows no final state"),
                "pinned reason distinguishes the POST-errored ambiguity: {reason}"
            );
        }
        other => panic!("expected Unresolved, got {other:?}"),
    }
    let evs = journal.events_since(account, None).await.unwrap();
    assert_eq!(
        count_kind(&evs, |k| matches!(k, EventKind::OrderTerminated { .. })),
        0,
        "ZERO synthesized terminals on an Unresolved abort"
    );
    assert_eq!(
        count_kind(&evs, |k| matches!(k, EventKind::CancelRequested { .. })),
        1,
        "the pre-wire CancelRequested is the only cancel-side row"
    );
}

/// A cancel the venue answers 429 is not acted on: `Refused`
/// at once, naming the retry, never `Unresolved` after the wait; nothing but
/// the pre-wire `CancelRequested` journaled, the order working, and the
/// user's next cancel lands.
#[tokio::test(start_paused = true)]
async fn a_cancel_answered_429_is_refused_and_the_order_still_works() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let sim = Arc::new(SimBroker::new());
    let handle = support::spawn_with_passes(
        account,
        journal.clone(),
        RiskGate::new(gate_cfg()),
        sim.clone(),
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    let intent = condor_intent();
    sim.script(&intent.intent_id.to_string(), Script::CancelRateLimited);
    handle.submit_working(intent.clone()).await.unwrap();
    let asked = tokio::time::Instant::now();
    let out = handle
        .cancel_and_resolve(intent.intent_id, "cancel")
        .await
        .unwrap();
    assert_eq!(
        out,
        CancelOutcome::Refused {
            reason: "rate limited, retry after 30 s".into()
        }
    );
    assert!(
        asked.elapsed() < std::time::Duration::from_secs(1),
        "no wait on the record"
    );
    let evs = journal.events_since(account, None).await.unwrap();
    assert_eq!(
        count_kind(&evs, |k| matches!(k, EventKind::OrderTerminated { .. })),
        0,
        "the order still works"
    );
    assert_eq!(
        handle
            .cancel_and_resolve(intent.intent_id, "cancel again")
            .await
            .unwrap(),
        CancelOutcome::Canceled,
        "the retry lands"
    );
}

/// Backstop / never-two-live-rungs layer 3: with
/// `position_limits` = combo qty, a second same-underlying open rung is REJECTED
/// `PositionLimit` with no wire POST while rung N is acked-non-terminal; after
/// rung N's `Canceled` terminal folds, the same submit is ADMITTED.
#[tokio::test]
async fn position_limit_backstop_rejects_second_rung_then_admits_after_cancel() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let sim = Arc::new(SimBroker::new());
    // gate: allow SPX options, position_limits[5RH00000/SPX] = 1 (one condor).
    // The position-limit key is `account/underlying` off intent.underlying,
    // so it moves with the condor's SPX relabel; a stale
    // `/XSP` key would return None and vacuously SKIP the limit check.
    let gate: GateConfig = toml::from_str(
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
        "5RH00000/SPX" = "1"
    "#,
    )
    .unwrap();
    let handle = support::spawn_with_passes(
        account,
        journal.clone(),
        RiskGate::new(gate),
        sim.clone(),
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    // Rung N: acked, open, non-terminal (resting).
    let rung_n = condor_intent();
    let out_n = handle.submit_working(rung_n.clone()).await.unwrap();
    assert!(matches!(out_n, SubmitOutcome::Accepted { .. }));

    // Rung N+1 (same underlying) while N is open -> PositionLimit reject, no wire.
    let rung_n1 = condor_intent();
    let out_n1 = handle.submit(rung_n1.clone()).await.unwrap();
    assert!(
        matches!(
            out_n1,
            SubmitOutcome::Rejected(RejectReason::PositionLimit { .. })
        ),
        "a second open rung projects 2 > 1 -> PositionLimit: {out_n1:?}"
    );
    let evs = journal.events_since(account, None).await.unwrap();
    assert!(
        !evs.iter().any(|e| matches!(&e.kind,
            EventKind::OrderAcked { intent_id, .. } if *intent_id == rung_n1.intent_id)),
        "the rejected rung never reached the wire (no OrderAcked)"
    );

    // Cancel rung N -> Canceled terminal folds, removing it from the open set.
    let cancel = handle
        .cancel_and_resolve(rung_n.intent_id, "walk rung 1 timeout")
        .await
        .unwrap();
    assert_eq!(cancel, CancelOutcome::Canceled);

    // The same rung N+1 submit is now ADMITTED (projected 0 + 1 <= 1).
    let rung_n1b = condor_intent();
    let out_n1b = handle.submit_working(rung_n1b.clone()).await.unwrap();
    assert!(
        matches!(out_n1b, SubmitOutcome::Accepted { .. }),
        "after rung N's Canceled terminal folds, the next rung is admitted: {out_n1b:?}"
    );
}

/// A place replies on the venue's answer: the ack is journaled and nothing
/// else. The fill lands only when a refresh pass lists the order.
#[tokio::test]
async fn a_place_replies_on_the_venues_answer_and_the_fill_lands_from_the_pass() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let sim = Arc::new(SimBroker::new());
    let halt = test_halt(journal.clone());
    let handle = AccountActor::spawn(
        account,
        journal.clone(),
        RiskGate::new(gate_cfg()),
        sim.clone(),
        "tok",
        Clock::Wall,
        halt.clone(),
        AccountSignals::new(),
    );
    let intent = condor_intent();
    sim.script(&intent.intent_id.to_string(), Script::FillAfterPolls(1));
    handle.submit_working(intent.clone()).await.unwrap();
    let evs = journal.events_since(account, None).await.unwrap();
    assert_eq!(
        count_kind(&evs, |k| matches!(k, EventKind::OrderAcked { .. })),
        1
    );
    assert_eq!(
        count_kind(&evs, |k| matches!(
            k,
            EventKind::LegFilled { .. } | EventKind::OrderTerminated { .. }
        )),
        0,
        "the place journals no fill and no terminal"
    );

    let view: Arc<dyn ReconcileOps> = Arc::new(ReconcileView::new(sim.clone()));
    let now = Clock::Wall.now() + jiff::SignedDuration::from_millis(1);
    listed_pass(account, &journal, &view, None, "tok", now, &halt)
        .await
        .unwrap();
    let evs = journal.events_since(account, None).await.unwrap();
    assert_eq!(
        count_kind(&evs, |k| matches!(k, EventKind::LegFilled { .. })),
        4,
        "the pass books the four leg fills"
    );
    assert_eq!(
        count_kind(&evs, |k| matches!(
            k,
            EventKind::OrderTerminated {
                state: TerminalState::Filled,
                ..
            }
        )),
        1
    );
}

/// `submit` waits on the record, which the pass writes: the venue is never
/// asked for the order's status.
#[tokio::test]
async fn submit_waits_on_the_record_not_the_venue() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let sim = Arc::new(SimBroker::new());
    let statuses = Arc::new(AtomicU32::new(0));
    let broker: Arc<dyn ExecutionOps> = Arc::new(CancelCountingBroker {
        inner: sim.clone(),
        cancels: Arc::new(AtomicU32::new(0)),
        statuses: statuses.clone(),
    });
    let handle = support::spawn_with_passes(
        account,
        journal.clone(),
        RiskGate::new(gate_cfg()),
        broker,
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    let intent = condor_intent();
    sim.script(&intent.intent_id.to_string(), Script::FillAfterPolls(1));
    let out = handle.submit(intent.clone()).await.unwrap();
    assert!(matches!(out, SubmitOutcome::Accepted { .. }), "{out:?}");
    let evs = journal.events_since(account, None).await.unwrap();
    assert_eq!(
        count_kind(&evs, |k| matches!(
            k,
            EventKind::OrderTerminated {
                state: TerminalState::Filled,
                ..
            }
        )),
        1,
        "the Filled terminal is on file at the reply"
    );
    assert_eq!(
        statuses.load(Ordering::SeqCst),
        0,
        "zero order_status calls"
    );
}

/// `cancel_and_resolve` answers from the record: a resting order's terminal is
/// `Canceled`, one that fills ahead of the cancel `FilledInstead`, and one with
/// no terminal after 8 s `Unresolved`.
#[tokio::test(start_paused = true)]
async fn cancel_and_resolve_answers_from_the_record() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let sim = Arc::new(SimBroker::new());
    let handle = support::spawn_with_passes(
        account,
        journal.clone(),
        RiskGate::new(gate_cfg()),
        sim.clone(),
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    let mut answers = Vec::new();
    for script in [
        None,
        Some(Script::CancelVsFillRace),
        Some(Script::CancelPostFails),
    ] {
        let intent = condor_intent();
        if let Some(script) = script {
            sim.script(&intent.intent_id.to_string(), script);
        }
        handle.submit_working(intent.clone()).await.unwrap();
        let started = tokio::time::Instant::now();
        let out = handle
            .cancel_and_resolve(intent.intent_id, "walk")
            .await
            .unwrap();
        answers.push((out, started.elapsed()));
        // One rung at a time: the position limit admits the next once this
        // one's terminal folds, so the unresolved last one is the end.
    }
    assert_eq!(answers[0].0, CancelOutcome::Canceled);
    assert_eq!(answers[1].0, CancelOutcome::FilledInstead);
    assert!(
        matches!(&answers[2].0, CancelOutcome::Unresolved { .. }),
        "{:?}",
        answers[2]
    );
    assert!(answers[0].1 < Duration::from_secs(8), "{answers:?}");
    assert!(answers[1].1 < Duration::from_secs(8), "{answers:?}");
    assert!(
        answers[2].1 >= Duration::from_secs(8),
        "the wait is 8 s: {answers:?}"
    );
}

/// A venue that answers a cancel POST at once and carries it out `late` after:
/// a paper venue's, about 60 s.
struct LateCancelBroker {
    inner: Arc<SimBroker>,
    late: Duration,
}

impl ExecutionOps for LateCancelBroker {
    fn broker_id(&self) -> &'static str {
        self.inner.broker_id()
    }
    fn capabilities(&self) -> CapabilityMatrix {
        self.inner.capabilities()
    }
    fn expected_ref(&self, intent: &OrderIntent) -> Option<String> {
        self.inner.expected_ref(intent)
    }
    fn place_order(
        &self,
        token: &str,
        intent: &OrderIntent,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        self.inner.place_order(token, intent)
    }
    fn order_status(
        &self,
        token: &str,
        order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        self.inner.order_status(token, order_id)
    }
    fn orders_since(
        &self,
        token: &str,
        account: &str,
        since: jiff::Timestamp,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>> {
        self.inner.orders_since(token, account, since)
    }
    fn positions(
        &self,
        token: &str,
        account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>>
    {
        self.inner.positions(token, account)
    }
    fn cancel_order(
        &self,
        token: &str,
        order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
        let (inner, late) = (self.inner.clone(), self.late);
        let (token, order_id) = (token.to_string(), order_id.to_string());
        tokio::spawn(async move {
            tokio::time::sleep(late).await;
            let _ = inner.cancel_order(&token, &order_id).await;
        });
        Box::pin(async { Ok(()) })
    }
}

/// A cancel the venue carries out after the wait is `Unresolved`, and its
/// terminal still lands once the venue does: nothing in between is
/// synthesized.
#[tokio::test(start_paused = true)]
async fn a_cancel_landing_after_the_wait_is_unresolved_then_lands() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let sim = Arc::new(SimBroker::new());
    let handle = support::spawn_with_passes(
        account,
        journal.clone(),
        RiskGate::new(gate_cfg()),
        Arc::new(LateCancelBroker {
            inner: sim,
            late: Duration::from_secs(60),
        }),
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    let intent = condor_intent();
    handle.submit_working(intent.clone()).await.unwrap();

    let out = handle
        .cancel_and_resolve(intent.intent_id, "modify")
        .await
        .unwrap();

    match out {
        CancelOutcome::Unresolved { reason } => {
            assert_eq!(
                reason,
                "the venue has the request; its record shows no final state yet"
            );
        }
        other => panic!("expected Unresolved, got {other:?}"),
    }
    let terminals = |evs: &[stadium::event::Event]| {
        count_kind(evs, |k| {
            matches!(
                k,
                EventKind::OrderTerminated {
                    state: TerminalState::Canceled,
                    ..
                }
            )
        })
    };
    let evs = journal.events_since(account, None).await.unwrap();
    assert_eq!(terminals(&evs), 0, "nothing synthesized at the wait");
    tokio::time::sleep(Duration::from_secs(61)).await;
    let mut evs = journal.events_since(account, None).await.unwrap();
    for _ in 0..50 {
        if terminals(&evs) == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
        evs = journal.events_since(account, None).await.unwrap();
    }
    assert_eq!(terminals(&evs), 1, "the venue's cancel lands");
}

// =================================================================================================
// The actor BRANCHES on the journal's dedupe report
// =================================================================================================

/// A broker double that COUNTS every `place_order` and otherwise delegates to a real `SimBroker`.
///
/// The count is the whole measurement: the point is an order NOT being POSTed,
/// and the only honest way to assert a POST did not happen is to count POSTs.
struct PlaceCountingBroker {
    inner: Arc<SimBroker>,
    places: Arc<AtomicU32>,
}

impl ExecutionOps for PlaceCountingBroker {
    fn broker_id(&self) -> &'static str {
        self.inner.broker_id()
    }
    fn capabilities(&self) -> CapabilityMatrix {
        self.inner.capabilities()
    }
    fn expected_ref(&self, intent: &OrderIntent) -> Option<String> {
        self.inner.expected_ref(intent)
    }
    fn place_order(
        &self,
        token: &str,
        intent: &OrderIntent,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        self.places.fetch_add(1, Ordering::SeqCst);
        self.inner.place_order(token, intent)
    }
    fn order_status(
        &self,
        token: &str,
        order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        self.inner.order_status(token, order_id)
    }
    fn orders_since(
        &self,
        token: &str,
        account: &str,
        since: jiff::Timestamp,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>> {
        self.inner.orders_since(token, account, since)
    }
    fn positions(
        &self,
        token: &str,
        account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>>
    {
        self.inner.positions(token, account)
    }
    fn cancel_order(
        &self,
        token: &str,
        order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
        self.inner.cancel_order(token, order_id)
    }
}

/// **It would FAIL if the dedupe branch were removed.**
///
/// The setup is the crash-mid-POST window, seeded directly: an `IntentReceived` row for this
/// `intent_id` is committed, with NO `OrderAcked` and NO `OrderTerminated`. That is precisely the
/// state `handle`'s existing replay guard does NOT cover — it short-circuits only on an ack or a
/// terminal — so without the dedupe branch the submit fell through to `ops.place_order` and the account got a
/// SECOND REAL ORDER for one journaled intent.
///
/// Three assertions, and each fails on a different removal:
///   1. ZERO `place_order` calls. Delete the branch and this is 1.
///   2. the reply is an `Err`, not `Accepted`/`Rejected` — neither of those is true here, because
///      whether an order exists is UNKNOWN, and a seat told "no order exists" would unwind a
///      position that might be real.
///   3. the journal grew NO new row: the dedupe means no second `IntentReceived`, and the branch
///      deliberately writes no `IntentRejected` (that would be a claim no order exists).
#[tokio::test]
async fn a_duplicate_intent_skips_the_post_and_routes_to_reconcile() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let sim = Arc::new(SimBroker::new());
    let places = Arc::new(AtomicU32::new(0));
    let broker: Arc<dyn ExecutionOps> = Arc::new(PlaceCountingBroker {
        inner: sim.clone(),
        places: places.clone(),
    });
    let handle = support::spawn_with_passes(
        account,
        journal.clone(),
        RiskGate::new(gate_cfg()),
        broker,
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    let intent = condor_intent();

    // The crash-mid-POST state: committed, never acked, never terminated.
    journal
        .append_money(&[NewEvent::new(
            account,
            Clock::Wall.now(),
            EventKind::IntentReceived {
                intent: intent.clone(),
            },
        )])
        .await
        .unwrap();
    let rows_before = journal.events_since(account, None).await.unwrap().len();
    assert_eq!(rows_before, 1, "exactly the seeded IntentReceived");

    let out = handle.submit(intent.clone()).await;

    assert_eq!(
        places.load(Ordering::SeqCst),
        0,
        "a duplicate intent_id must NOT reach the broker. A non-zero count here is the \
         double-place defect: one journaled intent, two real orders."
    );
    match out {
        Err(StadiumError::AmbiguousSubmit { intent_id, detail }) => {
            assert_eq!(
                intent_id, intent.intent_id,
                "the ambiguity must name the intent an operator has to reconcile"
            );
            assert!(
                detail.contains("already committed"),
                "and must say WHY it placed nothing, not merely that it failed: {detail}"
            );
        }
        other => panic!(
            "a duplicate must answer with the typed AMBIGUOUS-submit shape. `Accepted` \
             would tell a seat a position exists and `Rejected` would tell it none does; \
             neither is established here. The variant is TYPED rather than a `Brokerage` string \
             so the venue seam can tell it from a dead actor. Got {other:?}"
        ),
    }
    let evs = journal.events_since(account, None).await.unwrap();
    assert_eq!(
        evs.len(),
        rows_before,
        "the duplicate append deduped (no second IntentReceived) and the branch journaled nothing \
         else -- an IntentRejected here would assert 'no order exists', which is the one thing \
         this path does not know. Got {:?}",
        evs.iter().map(|e| &e.kind).collect::<Vec<_>>()
    );

    // ANTI-VACUITY: the same actor, same broker, a FRESH intent_id -> exactly one POST. Without
    // this, a harness that never places anything would pass the assertions above. Other strikes:
    // the same condor waits for reconcile (`IntentUnconfirmed`) while the first is unacked.
    let mut fresh = condor_intent();
    if let OrderKind::Spread { legs, .. } = &mut fresh.kind {
        for leg in legs {
            if let Instrument::Option { strike, .. } = &mut leg.instrument {
                *strike += Decimal::new(100, 0);
            }
        }
    }
    let out = handle.submit_working(fresh.clone()).await.unwrap();
    assert!(
        matches!(out, SubmitOutcome::Accepted { .. }),
        "a fresh intent must still be placed: {out:?}"
    );
    assert_eq!(
        places.load(Ordering::SeqCst),
        1,
        "exactly one POST, and it was the fresh intent's"
    );
}

/// A source's resubmit of its own committed, unacked intent is answered by the dedupe, never
/// judged: its journaled `ref_price_asof`, past the row's age bound by now, would be refused
/// `StaleRefPrice` and an `IntentRejected` would close an order that may be live at the venue.
#[tokio::test]
async fn a_stale_stamped_resubmit_of_an_unacked_intent_is_ambiguous_and_journals_nothing() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let places = Arc::new(AtomicU32::new(0));
    let broker: Arc<dyn ExecutionOps> = Arc::new(PlaceCountingBroker {
        inner: Arc::new(SimBroker::new()),
        places: places.clone(),
    });
    let handle = support::spawn_with_passes(
        account,
        journal.clone(),
        RiskGate::new(gate_cfg()),
        broker,
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    let mut intent = condor_intent();
    // Twice `gate_cfg`'s 60 s `max_ref_price_age_ms`.
    intent.ref_price_asof = Clock::Wall.now() - jiff::SignedDuration::from_secs(120);
    journal
        .append_money(&[NewEvent::new(
            account,
            Clock::Wall.now(),
            EventKind::IntentReceived {
                intent: intent.clone(),
            },
        )])
        .await
        .unwrap();

    let out = handle.submit(intent.clone()).await;

    assert!(
        matches!(&out, Err(StadiumError::AmbiguousSubmit { intent_id, .. })
            if *intent_id == intent.intent_id),
        "{out:?}"
    );
    assert_eq!(places.load(Ordering::SeqCst), 0);
    let evs = journal.events_since(account, None).await.unwrap();
    assert_eq!(
        evs.len(),
        1,
        "{:?}",
        evs.iter().map(|e| &e.kind).collect::<Vec<_>>()
    );
}

/// The dedupe branch must not shadow the guard ABOVE it: an intent that already ACKED replies
/// `Accepted` (the pre-existing replay guard) rather than the ambiguity, because there the
/// order's existence IS established. Two adjacent guards, two different answers, and conflating
/// them would either page on a benign replay or stay silent on a real ambiguity.
#[tokio::test]
async fn an_already_acked_intent_still_replays_as_accepted_not_as_a_duplicate() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let sim = Arc::new(SimBroker::new());
    let places = Arc::new(AtomicU32::new(0));
    let broker: Arc<dyn ExecutionOps> = Arc::new(PlaceCountingBroker {
        inner: sim.clone(),
        places: places.clone(),
    });
    let handle = support::spawn_with_passes(
        account,
        journal.clone(),
        RiskGate::new(gate_cfg()),
        broker,
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    let intent = condor_intent();
    sim.script(&intent.intent_id.to_string(), Script::FillAfterPolls(1));
    handle.submit(intent.clone()).await.unwrap();
    assert_eq!(places.load(Ordering::SeqCst), 1);

    let out = handle.submit(intent.clone()).await.unwrap();
    assert!(
        matches!(out, SubmitOutcome::Accepted { intent_id } if intent_id == intent.intent_id),
        "an acked/terminated intent replays as Accepted -- its order's existence is journaled, so \
         nothing is ambiguous. Got {out:?}"
    );
    assert_eq!(
        places.load(Ordering::SeqCst),
        1,
        "and still exactly one POST: the replay guard returns above the wire"
    );
}

/// **The LOST-resubmit drill.**
///
/// The chain, seeded exactly as reconcile Phase A leaves it: an `IntentReceived` is committed, the
/// process dies mid-POST, boot reconcile finds no broker order echoing the ref and writes
/// `OrderTerminated { state: Unknown, terminal_source: ReconcilerLostIntent }` under the SAME
/// `intent_id` (`stadium/src/reconcile.rs`'s unadoptable arm). Then the alert re-dispatches and
/// the fresh seat re-derives THAT id.
///
/// A replay guard that saw a terminal and answered `Accepted` would have the venue seam
/// forward `IntentAccepted`: nothing placed, nothing paged, and a flatten leg on that path
/// confirmed while the position stays open overnight.
///
/// Three assertions, each failing on a different regression:
///   1. ZERO `place_order` — a re-POST could double-fill an order that DID land.
///   2. the reply is `AmbiguousSubmit`, not `Accepted` — the caller must not be told a position
///      exists when reconcile has positively established that it does not know.
///   3. no new journal row — this path establishes nothing, so it records nothing.
#[tokio::test]
async fn a_resubmit_of_a_lost_intent_is_ambiguous_not_accepted() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let sim = Arc::new(SimBroker::new());
    let places = Arc::new(AtomicU32::new(0));
    let broker: Arc<dyn ExecutionOps> = Arc::new(PlaceCountingBroker {
        inner: sim.clone(),
        places: places.clone(),
    });
    let handle = support::spawn_with_passes(
        account,
        journal.clone(),
        RiskGate::new(gate_cfg()),
        broker,
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    let intent = condor_intent();
    let now = Clock::Wall.now();
    journal
        .append_money(&[
            NewEvent::new(
                account,
                now,
                EventKind::IntentReceived {
                    intent: intent.clone(),
                },
            ),
            // Verbatim the shape reconcile.rs's unadoptable arm writes.
            NewEvent::new(
                account,
                now,
                EventKind::OrderTerminated {
                    intent_id: intent.intent_id,
                    order_id: intent.intent_id.to_string(),
                    state: TerminalState::Unknown,
                    terminal_source: TerminalSource::ReconcilerLostIntent,
                    broker: "sim".into(),
                    why: None,
                },
            ),
        ])
        .await
        .unwrap();
    let rows_before = journal.events_since(account, None).await.unwrap().len();

    let out = handle.submit(intent.clone()).await;

    assert_eq!(
        places.load(Ordering::SeqCst),
        0,
        "a LOST intent must not be re-POSTed: `Unknown` means the first POST MAY have landed, and \
         a re-place under any id could double-fill it"
    );
    match out {
        Err(StadiumError::AmbiguousSubmit { intent_id, detail }) => {
            assert_eq!(intent_id, intent.intent_id);
            assert!(
                detail.contains("ReconcilerLostIntent"),
                "the page must name WHICH terminal made this ambiguous: {detail}"
            );
        }
        Ok(SubmitOutcome::Accepted { .. }) => panic!(
            "REGRESSION: a LOST intent answered `Accepted`. Nothing was placed, so \
             this confirms an order that does not exist -- for a flatten leg that is \
             a position riding overnight under a green answer."
        ),
        other => panic!("expected AmbiguousSubmit, got {other:?}"),
    }
    assert_eq!(
        journal.events_since(account, None).await.unwrap().len(),
        rows_before,
        "the ambiguous path establishes nothing, so it journals nothing"
    );

    // ANTI-VACUITY: the same actor still places a fresh intent.
    let fresh = condor_intent();
    assert!(matches!(
        handle.submit_working(fresh).await.unwrap(),
        SubmitOutcome::Accepted { .. }
    ));
    assert_eq!(places.load(Ordering::SeqCst), 1);
}

/// The sibling class: a terminal that positively establishes NO order exists.
///
/// `Accepted` here would route the dispatch seam to `on_submit_accepted`, which a seat
/// typically implements LOG-ONLY, so a speculatively
/// booked mirror row survives an order that does not exist and the next safety net can flatten
/// against a flat account. `WireRejected` routes to `on_intent_rejected`, the hook written for
/// exactly this precondition.
#[tokio::test]
async fn a_resubmit_of_a_rejected_intent_is_refused_not_accepted() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let sim = Arc::new(SimBroker::new());
    let places = Arc::new(AtomicU32::new(0));
    let broker: Arc<dyn ExecutionOps> = Arc::new(PlaceCountingBroker {
        inner: sim.clone(),
        places: places.clone(),
    });
    let handle = support::spawn_with_passes(
        account,
        journal.clone(),
        RiskGate::new(gate_cfg()),
        broker,
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    let intent = condor_intent();
    let now = Clock::Wall.now();
    journal
        .append_money(&[
            NewEvent::new(
                account,
                now,
                EventKind::IntentReceived {
                    intent: intent.clone(),
                },
            ),
            NewEvent::new(
                account,
                now,
                EventKind::OrderTerminated {
                    intent_id: intent.intent_id,
                    order_id: intent.intent_id.to_string(),
                    state: TerminalState::Rejected,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "sim".into(),
                    why: None,
                },
            ),
        ])
        .await
        .unwrap();

    let out = handle.submit(intent.clone()).await.unwrap();
    assert_eq!(
        places.load(Ordering::SeqCst),
        0,
        "a refused intent is not retried on the wire"
    );
    // `Rejected`, not `WireRejected`: no POST happens on this path, and
    // `WireRejected` is minted only BELOW the POST.
    // Both route to `on_intent_rejected`, so the seat behaviour is the same either way.
    assert!(
        matches!(
            &out,
            SubmitOutcome::Rejected(RejectReason::AlreadyTerminal { state, .. }) if state == "Rejected"
        ),
        "a journaled Rejected terminal means NO order exists; the seat must be told so it can \
         unwind a speculatively-booked row, not told `Accepted`. Got {out:?}"
    );
}

/// A terminal that DOES establish the order's fate still replays as `Accepted` — the pre-existing
/// behaviour, pinned so the finding-1 fix cannot be over-applied into a refusal for every replay.
#[tokio::test]
async fn a_resubmit_of_a_filled_intent_still_replays_as_accepted() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let sim = Arc::new(SimBroker::new());
    let places = Arc::new(AtomicU32::new(0));
    let broker: Arc<dyn ExecutionOps> = Arc::new(PlaceCountingBroker {
        inner: sim.clone(),
        places: places.clone(),
    });
    let handle = support::spawn_with_passes(
        account,
        journal.clone(),
        RiskGate::new(gate_cfg()),
        broker,
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    let intent = condor_intent();
    sim.script(&intent.intent_id.to_string(), Script::FillAfterPolls(1));
    handle.submit(intent.clone()).await.unwrap();
    assert_eq!(places.load(Ordering::SeqCst), 1);

    let out = handle.submit(intent.clone()).await.unwrap();
    assert!(
        matches!(out, SubmitOutcome::Accepted { intent_id } if intent_id == intent.intent_id),
        "an order that reached the venue and a journaled terminal is fully accounted for; its \
         replay stays `Accepted`. Got {out:?}"
    );
    assert_eq!(
        places.load(Ordering::SeqCst),
        1,
        "and still exactly one POST"
    );
}

/// The replay guard's `Accepted` is for the source that placed the order, re-deriving its own id.
/// A seat derives its ids deterministically, so a caller that placed first
/// under one would, before this, make the seat's real order vanish: told `Accepted`, nothing sent.
fn under(intent: &OrderIntent, source: OrderSource) -> OrderIntent {
    OrderIntent {
        source,
        ..intent.clone()
    }
}

#[tokio::test]
async fn an_acked_intent_resubmitted_under_another_source_is_refused_not_accepted() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let sim = Arc::new(SimBroker::new());
    let places = Arc::new(AtomicU32::new(0));
    let broker: Arc<dyn ExecutionOps> = Arc::new(PlaceCountingBroker {
        inner: sim.clone(),
        places: places.clone(),
    });
    let handle = support::spawn_with_passes(
        account,
        journal.clone(),
        RiskGate::new(gate_cfg()),
        broker,
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    let intent = condor_intent();
    sim.script(&intent.intent_id.to_string(), Script::FillAfterPolls(1));
    handle.submit(intent.clone()).await.unwrap();
    assert_eq!(places.load(Ordering::SeqCst), 1);
    let rows_before = journal.events_since(account, None).await.unwrap().len();

    // A seat's own id, a different seat's submit; then an exit of the very owner, whose
    // source KEY is the owner's: the comparison is of the source itself, not its key.
    for (source, submitted) in [
        (OrderSource::Seat("desk/seat".into()), "seat:desk/seat"),
        (
            OrderSource::Exit(Box::new(OrderSource::Seat("demo".into()))),
            "exit of seat:demo",
        ),
    ] {
        let out = handle.submit(under(&intent, source)).await.unwrap();
        assert_eq!(
            out,
            SubmitOutcome::Rejected(RejectReason::IntentIdTaken {
                intent_id: intent.intent_id,
                journaled_source: Some("seat:demo".into()),
                submitted_source: submitted.into(),
            }),
            "an id acked under seat:demo is not {submitted}'s order"
        );
    }
    assert_eq!(
        places.load(Ordering::SeqCst),
        1,
        "the refusal places nothing"
    );
    assert_eq!(
        journal.events_since(account, None).await.unwrap().len(),
        rows_before,
        "and journals nothing under the journaled source's id"
    );

    // The source that placed it still replays as `Accepted`, with no second POST.
    let out = handle.submit(intent.clone()).await.unwrap();
    assert_eq!(
        out,
        SubmitOutcome::Accepted {
            intent_id: intent.intent_id
        }
    );
    assert_eq!(places.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_terminal_intent_resubmitted_under_another_source_is_refused_not_accepted() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let sim = Arc::new(SimBroker::new());
    let places = Arc::new(AtomicU32::new(0));
    let broker: Arc<dyn ExecutionOps> = Arc::new(PlaceCountingBroker {
        inner: sim.clone(),
        places: places.clone(),
    });
    let handle = support::spawn_with_passes(
        account,
        journal.clone(),
        RiskGate::new(gate_cfg()),
        broker,
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    let intent = condor_intent();
    let now = Clock::Wall.now();
    // A definite terminal and no ack row: the guard's second `Accepted` arm alone.
    journal
        .append_money(&[
            NewEvent::new(
                account,
                now,
                EventKind::IntentReceived {
                    intent: intent.clone(),
                },
            ),
            NewEvent::new(
                account,
                now,
                EventKind::OrderTerminated {
                    intent_id: intent.intent_id,
                    order_id: intent.intent_id.to_string(),
                    state: TerminalState::Canceled,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "sim".into(),
                    why: None,
                },
            ),
        ])
        .await
        .unwrap();
    let rows_before = journal.events_since(account, None).await.unwrap().len();

    let out = handle
        .submit(under(&intent, OrderSource::Human))
        .await
        .unwrap();
    assert_eq!(
        out,
        SubmitOutcome::Rejected(RejectReason::IntentIdTaken {
            intent_id: intent.intent_id,
            journaled_source: Some("seat:demo".into()),
            submitted_source: "human".into(),
        }),
        "an id ended Canceled under seat:demo is not human's order"
    );
    assert_eq!(
        places.load(Ordering::SeqCst),
        0,
        "the refusal places nothing"
    );
    assert_eq!(
        journal.events_since(account, None).await.unwrap().len(),
        rows_before,
        "and journals nothing under the journaled source's id"
    );

    // The source that placed it still replays as `Accepted`, with no POST.
    let out = handle.submit(intent.clone()).await.unwrap();
    assert_eq!(
        out,
        SubmitOutcome::Accepted {
            intent_id: intent.intent_id
        }
    );
    assert_eq!(places.load(Ordering::SeqCst), 0);
}

/// The replay guard's `Accepted` is also for the order its source placed, not for any order under
/// the id. A seat derives the id from the order's position in the seat's out list, so after a
/// restart a seat emitting a different order in the same slot re-derives the same id; before
/// this the guard answered it `Accepted` and the new order was never placed.
fn resized(intent: &OrderIntent, kind: impl FnOnce(&mut OrderKind)) -> OrderIntent {
    let mut next = intent.clone();
    kind(&mut next.kind);
    next
}

fn spread_legs(kind: &mut OrderKind) -> &mut Vec<taji_brokerage::intent::Leg> {
    match kind {
        OrderKind::Spread { legs, .. } => legs,
        OrderKind::Order { .. } => panic!("a spread"),
    }
}

/// An actor over a journal seeded with `rows` (no wire call made), and its place count.
async fn seeded(
    account: &str,
    rows: Vec<EventKind>,
) -> (
    Arc<MemJournal>,
    Arc<AtomicU32>,
    stadium::actor::StadiumHandle,
) {
    let journal = Arc::new(MemJournal::new());
    let places = Arc::new(AtomicU32::new(0));
    let broker: Arc<dyn ExecutionOps> = Arc::new(PlaceCountingBroker {
        inner: Arc::new(SimBroker::new()),
        places: places.clone(),
    });
    let now = Clock::Wall.now();
    let rows: Vec<_> = rows
        .into_iter()
        .map(|kind| NewEvent::new(account, now, kind))
        .collect();
    journal.append_money(&rows).await.unwrap();
    let handle = support::spawn_with_passes(
        account,
        journal.clone(),
        RiskGate::new(gate_cfg()),
        broker,
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    (journal, places, handle)
}

#[tokio::test]
async fn an_acked_intent_resubmitted_as_another_order_is_refused_not_accepted() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let sim = Arc::new(SimBroker::new());
    let places = Arc::new(AtomicU32::new(0));
    let broker: Arc<dyn ExecutionOps> = Arc::new(PlaceCountingBroker {
        inner: sim.clone(),
        places: places.clone(),
    });
    let handle = support::spawn_with_passes(
        account,
        journal.clone(),
        RiskGate::new(gate_cfg()),
        broker,
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    let intent = condor_intent();
    sim.script(&intent.intent_id.to_string(), Script::FillAfterPolls(1));
    handle.submit(intent.clone()).await.unwrap();
    assert_eq!(places.load(Ordering::SeqCst), 1);
    let rows_before = journal.events_since(account, None).await.unwrap().len();

    // Another contract in one leg: another order.
    let moved = resized(&intent, |k| {
        spread_legs(k)[0].instrument = Instrument::Option {
            root: "SPX".into(),
            expiry: jiff::civil::date(2026, 7, 6),
            strike: Decimal::new(470, 0),
            right: OptionRight::Put,
        };
    });
    let out = handle.submit(moved).await.unwrap();
    assert!(
        matches!(
            &out,
            SubmitOutcome::Rejected(RejectReason::IntentIdReused { intent_id, journaled, submitted })
                if *intent_id == intent.intent_id
                    && journaled.contains("buy SPX260706P00480000")
                    && submitted.contains("buy SPX260706P00470000")
        ),
        "a leg on another contract is another order: {out:?}"
    );

    // Every leg's side flipped: the condor bought back, not sold.
    let flipped = resized(&intent, |k| {
        for leg in spread_legs(k) {
            leg.side = match leg.side {
                Side::Buy => Side::Sell,
                Side::Sell => Side::Buy,
            };
        }
    });
    let out = handle.submit(flipped).await.unwrap();
    assert_eq!(
        out,
        SubmitOutcome::Rejected(RejectReason::IntentIdReused {
            intent_id: intent.intent_id,
            journaled: "buy SPX260706P00480000 / sell SPX260706P00481000 / \
                        sell SPX260706C00482000 / buy SPX260706C00483000"
                .into(),
            submitted: "sell SPX260706P00480000 / buy SPX260706P00481000 / \
                        buy SPX260706C00482000 / sell SPX260706C00483000"
                .into(),
        }),
        "the same legs on the other sides are another order"
    );
    assert_eq!(
        places.load(Ordering::SeqCst),
        1,
        "the refusals place nothing"
    );
    assert_eq!(
        journal.events_since(account, None).await.unwrap().len(),
        rows_before,
        "and journal nothing under the placed order's id"
    );

    // Re-sized, re-priced and its legs listed in another order: the same order, `Accepted`.
    let mut same = resized(&intent, |k| {
        if let OrderKind::Spread { legs, qty, net, .. } = k {
            legs.reverse();
            *qty = Decimal::TWO;
            *net = NetPrice::Credit(Decimal::new(90, 2));
        }
    });
    same.ref_price = Decimal::new(400, 0);
    let out = handle.submit(same).await.unwrap();
    assert_eq!(
        out,
        SubmitOutcome::Accepted {
            intent_id: intent.intent_id
        }
    );
    assert_eq!(places.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn an_acked_order_resubmitted_on_another_symbol_or_side_is_refused_not_accepted() {
    let account = "5RH00000";
    let intent = alpha_moc_intent_for(account, &Clock::Wall);
    let (journal, places, handle) = seeded(
        account,
        vec![
            EventKind::IntentReceived {
                intent: intent.clone(),
            },
            EventKind::OrderAcked {
                intent_id: intent.intent_id,
                broker: "sim".into(),
                order_id: intent.intent_id.to_string(),
                native_id: None,
            },
        ],
    )
    .await;
    let rows_before = journal.events_since(account, None).await.unwrap().len();

    for (next, submitted) in [
        (
            resized(&intent, |k| {
                if let OrderKind::Order { instrument, .. } = k {
                    *instrument = Instrument::Equity {
                        symbol: "QQQ".into(),
                    };
                }
            }),
            "buy QQQ",
        ),
        (
            resized(&intent, |k| {
                if let OrderKind::Order { side, .. } = k {
                    *side = Side::Sell;
                }
            }),
            "sell SPY",
        ),
    ] {
        let out = handle.submit(next).await.unwrap();
        assert_eq!(
            out,
            SubmitOutcome::Rejected(RejectReason::IntentIdReused {
                intent_id: intent.intent_id,
                journaled: "buy SPY".into(),
                submitted: submitted.into(),
            }),
            "an id acked as buy SPY is not {submitted}"
        );
    }
    assert_eq!(places.load(Ordering::SeqCst), 0);
    assert_eq!(
        journal.events_since(account, None).await.unwrap().len(),
        rows_before
    );

    // Another quantity, entry and reference price on the same symbol and side: the same order.
    let mut same = resized(&intent, |k| {
        if let OrderKind::Order { qty, entry, .. } = k {
            *qty = Decimal::new(3, 0);
            *entry = Some(Exec::Market);
        }
    });
    same.ref_price = Decimal::new(10100, 2);
    let out = handle.submit(same).await.unwrap();
    assert_eq!(
        out,
        SubmitOutcome::Accepted {
            intent_id: intent.intent_id
        }
    );
    assert_eq!(places.load(Ordering::SeqCst), 0);
}

/// Committed, not acked: the earlier POST's fate is unknown. Its own source still gets the
/// fail-closed `AmbiguousSubmit`; another source is told the id is taken, and another order under
/// it that it is reused, each refused before the gate with nothing journaled.
#[tokio::test]
async fn a_committed_unacked_id_resubmitted_by_another_source_or_as_another_order_is_refused() {
    let account = "5RH00000";
    let intent = condor_intent();
    let (journal, places, handle) = seeded(
        account,
        vec![EventKind::IntentReceived {
            intent: intent.clone(),
        }],
    )
    .await;
    let rows_before = journal.events_since(account, None).await.unwrap().len();

    let out = handle
        .submit(under(&intent, OrderSource::Human))
        .await
        .unwrap();
    assert_eq!(
        out,
        SubmitOutcome::Rejected(RejectReason::IntentIdTaken {
            intent_id: intent.intent_id,
            journaled_source: Some("seat:demo".into()),
            submitted_source: "human".into(),
        })
    );
    let other = resized(&intent, |k| spread_legs(k).truncate(2));
    let out = handle.submit(other).await.unwrap();
    assert!(
        matches!(
            &out,
            SubmitOutcome::Rejected(RejectReason::IntentIdReused { .. })
        ),
        "a put spread under the condor's id: {out:?}"
    );
    assert_eq!(places.load(Ordering::SeqCst), 0);
    assert_eq!(
        journal.events_since(account, None).await.unwrap().len(),
        rows_before,
        "nothing journaled under the committed intent's id"
    );

    let out = handle.submit(intent.clone()).await;
    assert!(
        matches!(out, Err(StadiumError::AmbiguousSubmit { .. })),
        "its own source stays fail-closed: {out:?}"
    );
    assert_eq!(places.load(Ordering::SeqCst), 0);
}

/// A journaled `Rejected` (no order exists) and a LOST `Unknown` (the order may exist): another
/// source is told the id is taken, another order under it that it is reused, before either arm's
/// own answer, which its own order still gets.
#[tokio::test]
async fn a_rejected_or_lost_id_resubmitted_by_another_source_or_as_another_order_is_refused() {
    let account = "5RH00000";
    for (state, terminal_source) in [
        (TerminalState::Rejected, TerminalSource::BrokerWire),
        (TerminalState::Unknown, TerminalSource::ReconcilerLostIntent),
    ] {
        let intent = condor_intent();
        let (journal, places, handle) = seeded(
            account,
            vec![
                EventKind::IntentReceived {
                    intent: intent.clone(),
                },
                EventKind::OrderTerminated {
                    intent_id: intent.intent_id,
                    order_id: intent.intent_id.to_string(),
                    state,
                    terminal_source,
                    broker: "sim".into(),
                    why: None,
                },
            ],
        )
        .await;
        let rows_before = journal.events_since(account, None).await.unwrap().len();

        let out = handle
            .submit(under(&intent, OrderSource::Human))
            .await
            .unwrap();
        assert_eq!(
            out,
            SubmitOutcome::Rejected(RejectReason::IntentIdTaken {
                intent_id: intent.intent_id,
                journaled_source: Some("seat:demo".into()),
                submitted_source: "human".into(),
            }),
            "{state:?}: another source"
        );
        let flipped = resized(&intent, |k| {
            for leg in spread_legs(k) {
                leg.side = match leg.side {
                    Side::Buy => Side::Sell,
                    Side::Sell => Side::Buy,
                };
            }
        });
        let out = handle.submit(flipped).await.unwrap();
        assert!(
            matches!(
                &out,
                SubmitOutcome::Rejected(RejectReason::IntentIdReused { .. })
            ),
            "{state:?}: the condor bought back under its id: {out:?}"
        );
        assert_eq!(places.load(Ordering::SeqCst), 0, "{state:?}");
        assert_eq!(
            journal.events_since(account, None).await.unwrap().len(),
            rows_before,
            "{state:?}: nothing journaled"
        );

        let out = handle.submit(intent.clone()).await;
        match state {
            TerminalState::Rejected => assert!(
                matches!(
                    out,
                    Ok(SubmitOutcome::Rejected(
                        RejectReason::AlreadyTerminal { .. }
                    ))
                ),
                "{out:?}"
            ),
            _ => assert!(
                matches!(out, Err(StadiumError::AmbiguousSubmit { .. })),
                "{out:?}"
            ),
        }
        assert_eq!(places.load(Ordering::SeqCst), 0, "{state:?}");
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// The replace seam (`replace_and_resolve`): admission, request-before-wire, and
// the risk-direction halt asymmetry (a risk-REDUCING amend is admitted
// under a halt that refuses a widening one).
// ─────────────────────────────────────────────────────────────────────────────

use stadium::actor::ReplaceOutcome;
use std::sync::Mutex;
use taji_brokerage::InstrumentClass;
use taji_brokerage::amend::{ReplaceAck, ReplaceRequest};
use taji_brokerage::capabilities::Tri;
use taji_brokerage::order::Leg;

/// A broker that ACCEPTS the PATCH and, at the instant the wire is entered,
/// snapshots the journal. That snapshot is the request-before-wire proof: the
/// `ReplaceRequested` row has to be durable already, not merely ordered ahead
/// of the ack in the finished stream.
/// How the PATCH fails when the knob is set. The KIND is the point of the knob:
/// a determinate 4xx and an error the venue may have acted on take different
/// arms below the wire, and nothing above the trait can tell them apart from a
/// message alone.
#[derive(Clone, Copy)]
enum PatchFailure {
    /// Ambiguous -- the venue may have acted.
    Rejected,
    /// Determinate -- a 4xx, so the venue did nothing.
    Refused(u16),
}

struct ReplacingBroker {
    inner: Arc<SimBroker>,
    journal: Arc<MemJournal>,
    account: String,
    seen_at_wire: Arc<Mutex<Vec<EventKind>>>,
    patches: Arc<AtomicU32>,
    /// Makes the PATCH fail AFTER it is counted, so the `Err` arm can be read
    /// without losing the evidence that the wire was reached.
    fail_patch: Arc<Mutex<Option<PatchFailure>>>,
    /// `order_status` calls, so a test can assert the resolve was never entered.
    polls: Arc<AtomicU32>,
}

impl ExecutionOps for ReplacingBroker {
    fn broker_id(&self) -> &'static str {
        self.inner.broker_id()
    }
    fn capabilities(&self) -> CapabilityMatrix {
        self.inner.capabilities()
    }
    fn expected_ref(&self, intent: &OrderIntent) -> Option<String> {
        self.inner.expected_ref(intent)
    }
    fn place_order(
        &self,
        token: &str,
        intent: &OrderIntent,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        self.inner.place_order(token, intent)
    }
    fn order_status(
        &self,
        token: &str,
        order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        self.polls.fetch_add(1, Ordering::SeqCst);
        self.inner.order_status(token, order_id)
    }
    fn orders_since(
        &self,
        token: &str,
        account: &str,
        since: jiff::Timestamp,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>> {
        self.inner.orders_since(token, account, since)
    }
    fn positions(
        &self,
        token: &str,
        account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>>
    {
        self.inner.positions(token, account)
    }
    fn cancel_order(
        &self,
        token: &str,
        order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
        self.inner.cancel_order(token, order_id)
    }
    fn supports_replace(&self, _class: InstrumentClass) -> Tri {
        Tri::Yes
    }
    fn replace_order(
        &self,
        _token: &str,
        order_id: &str,
        req: &ReplaceRequest,
    ) -> Pin<Box<dyn Future<Output = Result<ReplaceAck, BrokerageError>> + Send + '_>> {
        // A leg ask retires the venue's own CHILD, an id the caller never named:
        // the adapter resolves it below the trait boundary.
        let old = match req.leg {
            Some(_) => "venue-child-tp".to_string(),
            None => order_id.to_string(),
        };
        let journal = self.journal.clone();
        let account = self.account.clone();
        let seen = self.seen_at_wire.clone();
        let fail = *self.fail_patch.lock().unwrap();
        self.patches.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            let evs = journal.events_since(&account, None).await.unwrap();
            *seen.lock().unwrap() = evs.into_iter().map(|e| e.kind).collect();
            match fail {
                Some(PatchFailure::Rejected) => {
                    return Err(BrokerageError::OrderRejected("venue refused".into()));
                }
                Some(PatchFailure::Refused(status)) => {
                    return Err(BrokerageError::Refused {
                        status,
                        body: r#"{"message":"order is not open"}"#.into(),
                    });
                }
                None => {}
            }
            Ok(ReplaceAck {
                replaced_order_id: old,
                new_order_id: "venue-new-1".into(),
                new_ref: Some("venue-ref-1".into()),
                state: "new".into(),
            })
        })
    }
}

/// A long SPY position protected by a resting SELL stop: the shape whose
/// position side is the FLIP of the order's own side, so "tighter" means a
/// HIGHER stop. Journal-seeded rather than placed, because `SimBroker` refuses
/// equity stops by design (YAGNI) and this seam reads the fold, not the wire.
fn alpha_stop_intent_for(account: &str, stop: Decimal) -> OrderIntent {
    OrderIntent {
        hedge_ref: None,
        intent_id: taji_brokerage::ids::mint("intent"),
        account: account.into(),
        source: OrderSource::Seat("alpha".into()),
        ref_price: Decimal::new(10000, 2),
        ref_price_asof: Clock::Wall.now(),
        kind: OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "SPY".into(),
            },
            side: Side::Sell,
            qty: Decimal::ONE,
            entry: Some(Exec::Stop(stop)),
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

/// Seeds `IntentReceived` + `OrderAcked` for a working order, the state every
/// replace guard below starts from.
async fn seed_working(journal: &Arc<MemJournal>, intent: &OrderIntent, order_id: &str) {
    let ts = Clock::Wall.now();
    journal
        .append_money(&[
            NewEvent::new(
                &intent.account,
                ts,
                EventKind::IntentReceived {
                    intent: intent.clone(),
                },
            ),
            NewEvent::new(
                &intent.account,
                ts,
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: intent.intent_id,
                    broker: "sim".into(),
                    order_id: order_id.into(),
                },
            ),
        ])
        .await
        .unwrap();
}

/// Spawns an actor over `ReplacingBroker`, returning the handle plus the
/// wire-time journal probe, the PATCH counter, the PATCH-failure knob and the
/// `order_status` counter.
#[allow(clippy::type_complexity)] // four independent probes, one rig
fn spawn_replacing(
    account: &str,
    journal: Arc<MemJournal>,
    halt: Arc<HaltController<MemJournal>>,
) -> (
    stadium::actor::StadiumHandle,
    Arc<Mutex<Vec<EventKind>>>,
    Arc<AtomicU32>,
    Arc<Mutex<Option<PatchFailure>>>,
    Arc<AtomicU32>,
) {
    spawn_replacing_on(account, journal, halt, alpha_equity_gate_cfg_for(account))
}

/// [`spawn_replacing`] over `gate`.
#[allow(clippy::type_complexity)] // four independent probes, one rig
fn spawn_replacing_on(
    account: &str,
    journal: Arc<MemJournal>,
    halt: Arc<HaltController<MemJournal>>,
    gate: GateConfig,
) -> (
    stadium::actor::StadiumHandle,
    Arc<Mutex<Vec<EventKind>>>,
    Arc<AtomicU32>,
    Arc<Mutex<Option<PatchFailure>>>,
    Arc<AtomicU32>,
) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let patches = Arc::new(AtomicU32::new(0));
    let fail_patch = Arc::new(Mutex::new(None));
    let polls = Arc::new(AtomicU32::new(0));
    let broker: Arc<dyn ExecutionOps> = Arc::new(ReplacingBroker {
        // Every order in this rig is JOURNAL-seeded, so the sim never placed it
        // and echoes the empty ref for it. Staking that same empty ref keeps the
        // forgery guard CONSISTENT on a resolve rather than tripping it on an
        // order this sim was never told about; the guard still compares, it just
        // has nothing to catch here (the rig's subject is the replace verb).
        inner: Arc::new(SimBroker::with_ref_convention(|_intent| String::new())),
        journal: journal.clone(),
        account: account.to_string(),
        seen_at_wire: seen.clone(),
        patches: patches.clone(),
        fail_patch: fail_patch.clone(),
        polls: polls.clone(),
    });
    let handle = support::spawn_with_passes(
        account,
        journal,
        RiskGate::new(gate),
        broker,
        "tok",
        Clock::Wall,
        halt,
    );
    (handle, seen, patches, fail_patch, polls)
}

/// An intent nobody ever received is an ERROR, not an outcome: replying
/// `NotReplaced` would assert a venue order rests somewhere, and there is none.
#[tokio::test]
async fn replace_of_an_unknown_intent_is_an_error_not_an_outcome() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let halt = test_halt(journal.clone());
    let (handle, _seen, patches, _fail, _polls) = spawn_replacing(account, journal, halt);

    let err = handle
        .replace_and_resolve(
            taji_brokerage::ids::mint("intent"),
            ReplaceRequest::new(None, None, Some(Decimal::new(9600, 2))).unwrap(),
            "tighten",
        )
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("no IntentReceived on file"),
        "{err}"
    );
    assert_eq!(patches.load(Ordering::SeqCst), 0, "no PATCH was attempted");
}

/// The replay guard: a terminal intent answers from the fold with ZERO wire.
#[tokio::test]
async fn replace_of_an_already_terminal_intent_is_idempotent_zero_wire() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let halt = test_halt(journal.clone());
    let intent = alpha_stop_intent_for(account, Decimal::new(9500, 2));
    seed_working(&journal, &intent, "o-1").await;
    journal
        .append_money(&[NewEvent::new(
            account,
            Clock::Wall.now(),
            EventKind::OrderTerminated {
                intent_id: intent.intent_id,
                order_id: "o-1".into(),
                state: TerminalState::Canceled,
                terminal_source: TerminalSource::BrokerWire,
                broker: "sim".into(),
                why: None,
            },
        )])
        .await
        .unwrap();
    let (handle, _seen, patches, _fail, _polls) = spawn_replacing(account, journal.clone(), halt);

    let out = handle
        .replace_and_resolve(
            intent.intent_id,
            ReplaceRequest::new(None, None, Some(Decimal::new(9600, 2))).unwrap(),
            "tighten",
        )
        .await
        .unwrap();
    assert_eq!(
        out,
        ReplaceOutcome::AlreadyTerminal(TerminalState::Canceled)
    );
    assert_eq!(patches.load(Ordering::SeqCst), 0);
    let evs = journal.events_since(account, None).await.unwrap();
    assert_eq!(
        count_kind(&evs, |k| matches!(k, EventKind::ReplaceRequested { .. })),
        0,
        "the replay guard precedes the request commit"
    );
}

/// A received-but-unacked intent has no venue order to address. `Unresolved`
/// rather than an error: the POST may be in flight, so the honest answer is
/// "unknown, go reconcile", not "nothing happened".
#[tokio::test]
async fn replace_before_any_ack_is_unresolved_and_touches_no_wire() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let halt = test_halt(journal.clone());
    let intent = alpha_stop_intent_for(account, Decimal::new(9500, 2));
    journal
        .append_money(&[NewEvent::new(
            account,
            Clock::Wall.now(),
            EventKind::IntentReceived {
                intent: intent.clone(),
            },
        )])
        .await
        .unwrap();
    let (handle, _seen, patches, _fail, _polls) = spawn_replacing(account, journal.clone(), halt);

    let out = handle
        .replace_and_resolve(
            intent.intent_id,
            ReplaceRequest::new(None, None, Some(Decimal::new(9600, 2))).unwrap(),
            "tighten",
        )
        .await
        .unwrap();
    match out {
        ReplaceOutcome::Unresolved { reason } => assert_eq!(reason, "no ack on file"),
        other => panic!("expected Unresolved, got {other:?}"),
    }
    assert_eq!(patches.load(Ordering::SeqCst), 0);
    let evs = journal.events_since(account, None).await.unwrap();
    assert_eq!(
        count_kind(&evs, |k| matches!(k, EventKind::ReplaceRequested { .. })),
        0
    );
}

/// Request-before-wire, proved from INSIDE the wire call: the broker double
/// reads the journal as the PATCH is entered and finds `ReplaceRequested`
/// already durable — and `OrderReplaced` not yet written.
#[tokio::test]
async fn the_replace_request_is_durable_before_the_patch_is_entered() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let halt = test_halt(journal.clone());
    let intent = alpha_stop_intent_for(account, Decimal::new(9500, 2));
    seed_working(&journal, &intent, "o-1").await;
    let (handle, seen, patches, _fail, _polls) = spawn_replacing(account, journal.clone(), halt);

    let out = handle
        .replace_and_resolve(
            intent.intent_id,
            ReplaceRequest::new(None, None, Some(Decimal::new(9600, 2))).unwrap(),
            "walk the stop up",
        )
        .await
        .unwrap();
    assert_eq!(
        out,
        ReplaceOutcome::Replaced {
            new_order_id: "venue-new-1".into()
        }
    );
    assert_eq!(patches.load(Ordering::SeqCst), 1);

    let at_wire = seen.lock().unwrap().clone();
    assert!(
        at_wire.iter().any(|k| matches!(k,
            EventKind::ReplaceRequested { intent_id, order_id, stop_price, .. }
                if *intent_id == intent.intent_id
                    && order_id == "o-1"
                    && *stop_price == Some(Decimal::new(9600, 2)))),
        "the request was durable before the PATCH: {at_wire:?}"
    );
    assert!(
        !at_wire
            .iter()
            .any(|k| matches!(k, EventKind::OrderReplaced { .. })),
        "the swap row cannot precede the answer it records"
    );

    // And the swap row lands before the reply (the barrier), carrying the
    // venue's own minted ref rather than the adapter's place-time prediction.
    let evs = journal.events_since(account, None).await.unwrap();
    let swap = evs
        .iter()
        .find_map(|e| match &e.kind {
            EventKind::OrderReplaced {
                old_order_id,
                new_order_id,
                new_ref,
                ..
            } => Some((old_order_id.clone(), new_order_id.clone(), new_ref.clone())),
            _ => None,
        })
        .expect("OrderReplaced journaled before the reply");
    assert_eq!(
        swap,
        (
            "o-1".to_string(),
            "venue-new-1".to_string(),
            Some("venue-ref-1".to_string())
        )
    );
}

/// The widening half: under a halt, an amend that LOOSENS protection is
/// refused ABOVE the wire — no `ReplaceRequested`, no PATCH, and the reason
/// says the order still rests at its old terms.
#[tokio::test]
async fn a_widening_replace_under_a_halt_is_refused_above_the_wire() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let halt = test_halt(journal.clone());
    let intent = alpha_stop_intent_for(account, Decimal::new(9500, 2));
    seed_working(&journal, &intent, "o-1").await;
    halt.halt(
        HaltScope::Source("seat:alpha".into()),
        HaltTaxonomy::ProtocolContradiction,
        "test",
    )
    .await;
    let (handle, _seen, patches, _fail, _polls) = spawn_replacing(account, journal.clone(), halt);

    // A long's stop moved DOWN widens the loss it admits.
    let out = handle
        .replace_and_resolve(
            intent.intent_id,
            ReplaceRequest::new(None, None, Some(Decimal::new(9000, 2))).unwrap(),
            "loosen",
        )
        .await
        .unwrap();
    match out {
        ReplaceOutcome::NotReplaced { reason } => {
            assert!(reason.contains("refused at admission"), "{reason}");
            assert!(reason.contains("rests at its old terms"), "{reason}");
        }
        other => panic!("expected NotReplaced, got {other:?}"),
    }
    assert_eq!(patches.load(Ordering::SeqCst), 0);
    let evs = journal.events_since(account, None).await.unwrap();
    assert_eq!(
        count_kind(&evs, |k| matches!(k, EventKind::ReplaceRequested { .. })),
        0,
        "the admission refusal precedes the request commit"
    );
}

/// The tightening half: the SAME halt admits a risk-REDUCING amend.
/// Halting a desk must never trap it in an exposure it is trying to shrink.
#[tokio::test]
async fn a_tightening_replace_is_admitted_under_the_same_halt() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let halt = test_halt(journal.clone());
    let intent = alpha_stop_intent_for(account, Decimal::new(9500, 2));
    seed_working(&journal, &intent, "o-1").await;
    halt.halt(
        HaltScope::Source("seat:alpha".into()),
        HaltTaxonomy::ProtocolContradiction,
        "test",
    )
    .await;
    let (handle, _seen, patches, _fail, _polls) = spawn_replacing(account, journal.clone(), halt);

    let out = handle
        .replace_and_resolve(
            intent.intent_id,
            ReplaceRequest::new(None, None, Some(Decimal::new(9600, 2))).unwrap(),
            "tighten under halt",
        )
        .await
        .unwrap();
    assert_eq!(
        out,
        ReplaceOutcome::Replaced {
            new_order_id: "venue-new-1".into()
        },
        "a halt refuses new exposure, never the reduction of an existing one"
    );
    assert_eq!(patches.load(Ordering::SeqCst), 1);
}

/// A long's stop moved DOWN, from 95 to 90, widens the loss it admits.
fn loosen() -> ReplaceRequest {
    ReplaceRequest::new(None, None, Some(Decimal::new(9000, 2))).unwrap()
}

#[tokio::test]
async fn a_widening_replace_under_a_hold_is_not_replaced() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let halt = test_halt(journal.clone());
    let intent = alpha_stop_intent_for(account, Decimal::new(9500, 2));
    seed_working(&journal, &intent, "o-1").await;
    assert!(halt.hold("alpha", Holder::Person, "stop it").await.unwrap());
    let (handle, _seen, patches, _fail, _polls) = spawn_replacing(account, journal.clone(), halt);

    let out = handle
        .replace_and_resolve(intent.intent_id, loosen(), "loosen")
        .await
        .unwrap();
    match out {
        ReplaceOutcome::NotReplaced { reason } => {
            assert!(reason.contains("refused at admission"), "{reason}");
            assert!(reason.contains("Requested"), "{reason}");
        }
        other => panic!("expected NotReplaced, got {other:?}"),
    }
    assert_eq!(patches.load(Ordering::SeqCst), 0);
    let evs = journal.events_since(account, None).await.unwrap();
    assert_eq!(
        count_kind(&evs, |k| matches!(k, EventKind::ReplaceRequested { .. })),
        0
    );
}

#[tokio::test]
async fn a_widening_replace_of_a_held_exit_under_a_hold_is_replaced() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let halt = test_halt(journal.clone());
    let own = alpha_stop_intent_for(account, Decimal::new(9500, 2));
    let exit = OrderIntent {
        intent_id: taji_brokerage::ids::mint("intent"),
        source: OrderSource::Exit(Box::new(OrderSource::Seat("alpha".into()))),
        ..own.clone()
    };
    seed_working(&journal, &own, "o-1").await;
    seed_working(&journal, &exit, "o-2").await;
    assert!(halt.hold("alpha", Holder::Person, "stop it").await.unwrap());
    let (handle, _seen, patches, _fail, _polls) = spawn_replacing(account, journal.clone(), halt);

    let out = handle
        .replace_and_resolve(own.intent_id, loosen(), "loosen")
        .await
        .unwrap();
    assert!(matches!(out, ReplaceOutcome::NotReplaced { .. }), "{out:?}");
    let out = handle
        .replace_and_resolve(exit.intent_id, loosen(), "loosen the held stop")
        .await
        .unwrap();
    assert_eq!(
        out,
        ReplaceOutcome::Replaced {
            new_order_id: "venue-new-1".into()
        },
        "a hold never judges the exit Taji holds for its source"
    );
    assert_eq!(patches.load(Ordering::SeqCst), 1);
}

/// `seat:alpha`'s row, changed by `change`.
fn alpha_row(account: &str, change: impl FnOnce(&mut stadium::gate::SourceConfig)) -> GateConfig {
    let mut gate = alpha_equity_gate_cfg_for(account);
    change(gate.sources.get_mut("seat:alpha").expect("alpha's row"));
    gate
}

/// A long's stop moved UP, from 95 to 96, narrows the loss it admits.
fn tighten() -> ReplaceRequest {
    ReplaceRequest::new(None, None, Some(Decimal::new(9600, 2))).unwrap()
}

/// `alpha`'s own replace of its resting stop under `gate`, `ask`ed: the outcome, the
/// PATCHes sent and the `ReplaceRequested` rows journaled.
async fn alpha_replaces(gate: GateConfig, ask: ReplaceRequest) -> (ReplaceOutcome, u32, usize) {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let halt = test_halt(journal.clone());
    let intent = alpha_stop_intent_for(account, Decimal::new(9500, 2));
    seed_working(&journal, &intent, "o-1").await;
    let (handle, _seen, patches, _fail, _polls) =
        spawn_replacing_on(account, journal.clone(), halt, gate);
    let out = handle
        .replace_as_seat("alpha", intent.intent_id, ask, "seat reprice")
        .await
        .unwrap();
    let evs = journal.events_since(account, None).await.unwrap();
    let requested = count_kind(&evs, |k| matches!(k, EventKind::ReplaceRequested { .. }));
    (out, patches.load(Ordering::SeqCst), requested)
}

/// Refused above the wire, nothing journaled, its reason holding `why`.
fn refused_unsent((out, patches, requested): (ReplaceOutcome, u32, usize), why: &str) {
    match out {
        ReplaceOutcome::NotReplaced { reason } => {
            assert!(reason.contains(why), "{reason}");
            assert!(reason.contains("rests at its old terms"), "{reason}");
        }
        other => panic!("expected NotReplaced, got {other:?}"),
    }
    assert_eq!((patches, requested), (0, 0), "no PATCH and no request row");
}

fn replaced((out, patches, _): (ReplaceOutcome, u32, usize)) {
    assert_eq!(
        out,
        ReplaceOutcome::Replaced {
            new_order_id: "venue-new-1".into()
        }
    );
    assert_eq!(patches, 1);
}

#[tokio::test]
async fn a_killed_seat_cannot_widen() {
    let killed = alpha_row("5RH00000", |row| row.kill = true);
    refused_unsent(
        alpha_replaces(killed, loosen()).await,
        "seat:alpha is switched off",
    );
}

#[tokio::test]
async fn an_expired_seat_cannot_widen() {
    let expired = alpha_row("5RH00000", |row| {
        row.expires = Some(Clock::Wall.now() - jiff::SignedDuration::from_secs(1));
    });
    refused_unsent(
        alpha_replaces(expired, loosen()).await,
        "seat:alpha's row expired",
    );
}

#[tokio::test]
async fn a_rowless_seat_cannot_widen() {
    let rowless = GateConfig {
        sources: Default::default(),
    };
    refused_unsent(
        alpha_replaces(rowless, loosen()).await,
        "seat:alpha may not trade",
    );
}

/// A dead seat may still narrow what it risks: its stop moved toward the market passes.
#[tokio::test]
async fn a_killed_seats_tightening_replace_passes() {
    let killed = alpha_row("5RH00000", |row| row.kill = true);
    replaced(alpha_replaces(killed, tighten()).await);
}

/// One share stamped at 100 is over a cap lowered to 50 since it was placed: a widening
/// reprice is refused on it.
#[tokio::test]
async fn a_seats_widening_reprice_past_its_notional_cap_is_refused() {
    let lowered = alpha_row("5RH00000", |row| row.notional_cap = Decimal::new(50, 0));
    refused_unsent(alpha_replaces(lowered, loosen()).await, "over the 50 cap");
}

#[tokio::test]
async fn a_seats_tightening_reprice_is_not_held_to_a_lowered_cap() {
    let lowered = alpha_row("5RH00000", |row| row.notional_cap = Decimal::new(50, 0));
    replaced(alpha_replaces(lowered, tighten()).await);
}

#[tokio::test]
async fn a_seats_widening_reprice_inside_its_row_passes() {
    replaced(alpha_replaces(alpha_equity_gate_cfg_for("5RH00000"), loosen()).await);
}

/// The gate judges a seat's replace of its own order alone.
#[tokio::test]
async fn a_seat_cannot_replace_another_sources_order() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let halt = test_halt(journal.clone());
    let intent = alpha_stop_intent_for(account, Decimal::new(9500, 2));
    seed_working(&journal, &intent, "o-1").await;
    let (handle, _seen, patches, _fail, _polls) = spawn_replacing(account, journal, halt);
    let out = handle
        .replace_as_seat("beta", intent.intent_id, tighten(), "not mine")
        .await
        .unwrap();
    assert!(
        matches!(&out, ReplaceOutcome::NotReplaced { reason } if reason.contains("not seat:beta's")),
        "{out:?}"
    );
    assert_eq!(patches.load(Ordering::SeqCst), 0);
}

/// A person's replace of a killed seat's order is judged as it always was: no row binds it.
#[tokio::test]
async fn a_persons_replace_is_ungated_as_before() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let halt = test_halt(journal.clone());
    let intent = alpha_stop_intent_for(account, Decimal::new(9500, 2));
    seed_working(&journal, &intent, "o-1").await;
    let killed = alpha_row(account, |row| {
        row.kill = true;
        row.notional_cap = Decimal::new(50, 0);
    });
    let (handle, _seen, patches, _fail, _polls) =
        spawn_replacing_on(account, journal, halt, killed);
    let out = handle
        .replace_and_resolve(intent.intent_id, loosen(), "the person's drag")
        .await
        .unwrap();
    assert_eq!(
        out,
        ReplaceOutcome::Replaced {
            new_order_id: "venue-new-1".into()
        }
    );
    assert_eq!(patches.load(Ordering::SeqCst), 1);
}

/// What stops a seat when it re-derives its ids after a restart: its hold, or a halt its
/// controller restored.
#[derive(Clone)]
enum Stopped {
    Hold,
    Halt(HaltScope),
}

/// A stopped seat re-deriving its ids after a restart resubmits a journaled intent: the replay
/// table answers it, and nothing is journaled under the id of an order that may be live.
async fn resubmitted_under(
    stop: Stopped,
    seed: impl Fn(&OrderIntent) -> Vec<EventKind>,
) -> (
    Result<SubmitOutcome, StadiumError>,
    OrderIntent,
    usize,
    Vec<stadium::event::Event>,
) {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let halt = test_halt(journal.clone());
    let intent = alpha_stop_intent_for(account, Decimal::new(9500, 2));
    let ts = Clock::Wall.now();
    let rows: Vec<_> = seed(&intent)
        .into_iter()
        .map(|kind| NewEvent::new(account, ts, kind))
        .collect();
    journal.append_money(&rows).await.unwrap();
    match stop {
        Stopped::Hold => assert!(halt.hold("alpha", Holder::Person, "stop it").await.unwrap()),
        Stopped::Halt(scope) => {
            halt.halt(scope, HaltTaxonomy::JournalUnavailable, "stop it")
                .await
        }
    }
    let handle = support::spawn_with_passes(
        account,
        journal.clone(),
        RiskGate::new(alpha_equity_gate_cfg_for(account)),
        Arc::new(SimBroker::new()),
        "tok",
        Clock::Wall,
        halt,
    );
    let out = handle.submit_working(intent.clone()).await;
    let evs = journal.events_since(account, None).await.unwrap();
    (out, intent, rows.len(), evs)
}

#[tokio::test]
async fn a_held_seats_working_order_resubmitted_replays_as_accepted() {
    let (out, intent, seeded, evs) = resubmitted_under(Stopped::Hold, |intent| {
        vec![
            EventKind::IntentReceived {
                intent: intent.clone(),
            },
            EventKind::OrderAcked {
                native_id: None,
                intent_id: intent.intent_id,
                broker: "sim".into(),
                order_id: "o-1".into(),
            },
        ]
    })
    .await;
    assert!(
        matches!(out, Ok(SubmitOutcome::Accepted { intent_id }) if intent_id == intent.intent_id),
        "{out:?}"
    );
    assert_eq!(
        evs.len(),
        seeded,
        "nothing journaled under a live order's id"
    );
    let proj = stadium::projection::Projections::from_events(&evs);
    assert_eq!(
        proj.claims("5RH00000"),
        vec![("SPY".to_string(), "seat:alpha".to_string())],
        "the held seat keeps its working order's claim"
    );
}

#[tokio::test]
async fn a_held_seats_unacked_intent_resubmitted_stays_ambiguous() {
    let (out, _intent, seeded, evs) = resubmitted_under(Stopped::Hold, |intent| {
        vec![EventKind::IntentReceived {
            intent: intent.clone(),
        }]
    })
    .await;
    assert!(
        matches!(out, Err(StadiumError::AmbiguousSubmit { .. })),
        "{out:?}"
    );
    assert_eq!(
        evs.len(),
        seeded,
        "no refusal claims an order whose POST is unknown does not exist"
    );
}

/// The scopes a restored halt stops `seat:alpha` at.
fn alpha_halts() -> [Stopped; 2] {
    [
        Stopped::Halt(HaltScope::Global),
        Stopped::Halt(HaltScope::Source("seat:alpha".into())),
    ]
}

/// The acked, working order a halted seat re-derives after a restart still answers `Accepted`,
/// and no refusal row drops it from the seat's live intents or frees its claim.
#[tokio::test]
async fn a_halted_resubmit_of_an_acked_intent_journals_no_rejection() {
    for stop in alpha_halts() {
        let (out, intent, seeded, evs) = resubmitted_under(stop, |intent| {
            vec![
                EventKind::IntentReceived {
                    intent: intent.clone(),
                },
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: intent.intent_id,
                    broker: "sim".into(),
                    order_id: "o-1".into(),
                },
            ]
        })
        .await;
        assert!(
            matches!(out, Ok(SubmitOutcome::Accepted { intent_id }) if intent_id == intent.intent_id),
            "{out:?}"
        );
        assert_eq!(
            evs.len(),
            seeded,
            "nothing journaled under a live order's id"
        );
        let proj = stadium::projection::Projections::from_events(&evs);
        assert_eq!(
            proj.claims("5RH00000"),
            vec![("SPY".to_string(), "seat:alpha".to_string())],
            "the halted seat keeps its working order's claim"
        );
    }
}

#[tokio::test]
async fn a_halted_resubmit_of_an_unacked_intent_stays_ambiguous() {
    for stop in alpha_halts() {
        let (out, _intent, seeded, evs) = resubmitted_under(stop, |intent| {
            vec![EventKind::IntentReceived {
                intent: intent.clone(),
            }]
        })
        .await;
        assert!(
            matches!(out, Err(StadiumError::AmbiguousSubmit { .. })),
            "{out:?}"
        );
        assert_eq!(
            evs.len(),
            seeded,
            "no refusal claims an order whose POST is unknown does not exist"
        );
    }
}

/// An id this account holds only a refusal for names no order: a halt refuses it again, and
/// nothing is committed under it.
#[tokio::test]
async fn a_halted_resubmit_of_a_refused_id_is_refused_and_commits_nothing() {
    for stop in alpha_halts() {
        let (out, intent, _seeded, evs) = resubmitted_under(stop, |intent| {
            vec![EventKind::IntentRejected {
                intent_id: intent.intent_id,
                reason: RejectReason::Halted {
                    scope: HaltScope::Global,
                    taxonomy: HaltTaxonomy::JournalUnavailable,
                },
            }]
        })
        .await;
        assert!(
            matches!(
                out,
                Ok(SubmitOutcome::Rejected(RejectReason::Halted { .. }))
            ),
            "{out:?}"
        );
        assert!(
            !evs.iter().any(|e| matches!(&e.kind,
                EventKind::IntentReceived { intent: i } if i.intent_id == intent.intent_id)),
            "refused before the commit"
        );
    }
}

/// A venue that keeps the id across a replace (the sim's spread; TradeStation's
/// options and equities, IBKR, Tradovate): a reprice back to a price the order
/// held earlier is a new ask and a new swap, so the journal ends at it.
#[tokio::test]
async fn a_kept_id_reprice_back_to_an_earlier_price_is_journaled() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let handle = support::spawn_with_passes(
        account,
        journal.clone(),
        RiskGate::new(gate_cfg()),
        Arc::new(SimBroker::new()),
        "tok",
        Clock::Wall,
        test_halt(journal.clone()),
    );
    let intent = condor_intent();
    let out = handle.submit_working(intent.clone()).await.unwrap();
    assert!(matches!(out, SubmitOutcome::Accepted { .. }), "{out:?}");
    for net in [-100, -105, -100] {
        let out = handle
            .replace_and_resolve(
                intent.intent_id,
                ReplaceRequest::new(None, Some(Decimal::new(net, 2)), None).unwrap(),
                "chase",
            )
            .await
            .unwrap();
        assert!(matches!(out, ReplaceOutcome::Replaced { .. }), "{out:?}");
    }
    let evs = journal.events_since(account, None).await.unwrap();
    let asks: Vec<_> = evs
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::ReplaceRequested { limit_price, .. } => *limit_price,
            _ => None,
        })
        .collect();
    let swaps: Vec<_> = evs
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::OrderReplaced {
                old_order_id,
                new_order_id,
                limit_price,
                ..
            } => {
                assert_eq!(old_order_id, new_order_id, "the sim's spread keeps its id");
                *limit_price
            }
            _ => None,
        })
        .collect();
    let walked = [-100, -105, -100].map(|c| Decimal::new(c, 2)).to_vec();
    assert_eq!(asks, walked, "every ask journals");
    assert_eq!(swaps, walked, "the last swap is the price the venue holds");
}

// ─────────────────────────────────────────────────────────────────────────────
// The group-parent terminal rule: a bracket's `Filled` terminal is the ENTRY's,
// not the group's, so a LEG-addressed replace is admitted past it while a
// whole-order one is not.
// ─────────────────────────────────────────────────────────────────────────────

/// A long bracket: a market entry, a take-profit above and a stop below --
/// shaped as `amend_tightening` reads it (the `side` is the ENTRY's).
fn bracket_intent_for(account: &str) -> OrderIntent {
    OrderIntent {
        hedge_ref: None,
        intent_id: taji_brokerage::ids::mint("intent"),
        account: account.into(),
        source: OrderSource::Seat("alpha".into()),
        ref_price: Decimal::new(10000, 2),
        ref_price_asof: Clock::Wall.now(),
        kind: OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "SPY".into(),
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Market),
            exits: vec![Tranche {
                qty: Decimal::ONE,
                take: Some(Decimal::new(11000, 2)),
                stop: Stop {
                    price: Decimal::new(9000, 2),
                    limit: None,
                    adjust: None,
                },
                oca: Default::default(),
            }],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        },
    }
}

/// Seeds a bracket whose ENTRY reached `state`: the parent is acked and
/// terminal, and the protective children appear nowhere -- the journal never
/// names them, which is the whole reason this rule is needed.
async fn seed_filled_bracket(
    journal: &Arc<MemJournal>,
    intent: &OrderIntent,
    parent_id: &str,
    state: TerminalState,
) {
    seed_working(journal, intent, parent_id).await;
    journal
        .append_money(&[NewEvent::new(
            &intent.account,
            Clock::Wall.now(),
            EventKind::OrderTerminated {
                intent_id: intent.intent_id,
                order_id: parent_id.into(),
                state,
                terminal_source: TerminalSource::BrokerWire,
                broker: "sim".into(),
                why: None,
            },
        )])
        .await
        .unwrap();
}

/// Seeds a bracket whose ENTRY filled: acked, the entry's fill on file, no
/// terminal while its exits work at the venue.
async fn seed_filled_entry(journal: &Arc<MemJournal>, intent: &OrderIntent, parent_id: &str) {
    seed_working(journal, intent, parent_id).await;
    journal
        .append_money(&[NewEvent::new(
            &intent.account,
            Clock::Wall.now(),
            EventKind::LegFilled {
                intent_id: intent.intent_id,
                broker: "sim".into(),
                order_id: parent_id.into(),
                instrument_id: "SPY".into(),
                side: Side::Buy,
                price: Decimal::new(10000, 2),
                quantity: Decimal::ONE,
                fee: None,
                fee_in_kind: None,
                execution_id: format!("{parent_id}-entry"),
                fill_source: taji_brokerage::FillSource::BrokerWire,
                role: Some(taji_brokerage::execution::LegRole::Entry),
                tranche: None,
            },
        )])
        .await
        .unwrap();
}

fn replace_requests(evs: &[stadium::event::Event]) -> Vec<(String, Option<Leg>)> {
    evs.iter()
        .filter_map(|e| match &e.kind {
            EventKind::ReplaceRequested { order_id, leg, .. } => Some((order_id.clone(), *leg)),
            _ => None,
        })
        .collect()
}

fn order_swaps(evs: &[stadium::event::Event]) -> Vec<(String, String)> {
    evs.iter()
        .filter_map(|e| match &e.kind {
            EventKind::OrderReplaced {
                old_order_id,
                new_order_id,
                ..
            } => Some((old_order_id.clone(), new_order_id.clone())),
            _ => None,
        })
        .collect()
}

/// The rule itself: the entry filled, the take-profit is still working at the
/// venue, and the ask for it reaches the wire.
#[tokio::test]
async fn a_leg_replace_on_a_filled_bracket_reaches_the_wire() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let halt = test_halt(journal.clone());
    let intent = bracket_intent_for(account);
    seed_filled_entry(&journal, &intent, "o-parent").await;
    let (handle, _seen, patches, _fail, _polls) = spawn_replacing(account, journal.clone(), halt);

    let out = handle
        .replace_and_resolve(
            intent.intent_id,
            ReplaceRequest::new(Some(Leg::Take), Some(Decimal::new(11500, 2)), None).unwrap(),
            "walk the target up",
        )
        .await
        .unwrap();
    assert_eq!(
        out,
        ReplaceOutcome::Replaced {
            new_order_id: "venue-new-1".into()
        },
        "the entry filled and no terminal is on file while the exits work; the legs are the venue's to answer for"
    );
    assert_eq!(patches.load(Ordering::SeqCst), 1);

    let evs = journal.events_since(account, None).await.unwrap();
    assert_eq!(
        replace_requests(&evs),
        vec![("o-parent".to_string(), Some(Leg::Take))],
        "the ask addresses the GROUP PARENT and names the leg"
    );
    assert_eq!(
        order_swaps(&evs),
        vec![("venue-child-tp".to_string(), "venue-new-1".to_string())],
        "the swap retires the CHILD the adapter resolved, not the parent"
    );
    let current =
        stadium::event::current_order(evs.iter().map(|e| &e.kind), intent.intent_id).unwrap();
    assert_eq!(
        current.order_id, "o-parent",
        "the parent is still the lineage"
    );
    assert_eq!(
        current.ref_expectation,
        stadium::event::RefExpectation::Placed
    );
    assert_eq!(
        count_kind(&evs, |k| matches!(
            k,
            EventKind::OrderTerminated { intent_id, .. } if *intent_id == intent.intent_id
        )),
        0,
        "a leg replace writes no terminal"
    );
}

/// The other half of the rule: a NON-fill terminal retires the whole group --
/// a venue cancels the legs with the parent, and a rejected entry never
/// activated them.
#[tokio::test]
async fn a_leg_replace_on_a_canceled_bracket_is_refused_with_zero_wire() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let halt = test_halt(journal.clone());
    let intent = bracket_intent_for(account);
    seed_filled_bracket(&journal, &intent, "o-parent", TerminalState::Canceled).await;
    let (handle, _seen, patches, _fail, _polls) = spawn_replacing(account, journal.clone(), halt);

    let out = handle
        .replace_and_resolve(
            intent.intent_id,
            ReplaceRequest::new(Some(Leg::Take), Some(Decimal::new(11500, 2)), None).unwrap(),
            "walk the target up",
        )
        .await
        .unwrap();
    assert_eq!(
        out,
        ReplaceOutcome::AlreadyTerminal(TerminalState::Canceled)
    );
    assert_eq!(patches.load(Ordering::SeqCst), 0);
    let evs = journal.events_since(account, None).await.unwrap();
    assert!(replace_requests(&evs).is_empty());
}

/// The admission widens for LEG asks ONLY: the entry itself is done, and a
/// replace of it is still the same idempotent refusal it was.
#[tokio::test]
async fn a_whole_order_replace_on_a_filled_bracket_is_still_refused() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let halt = test_halt(journal.clone());
    let intent = bracket_intent_for(account);
    seed_filled_bracket(&journal, &intent, "o-parent", TerminalState::Filled).await;
    let (handle, _seen, patches, _fail, _polls) = spawn_replacing(account, journal.clone(), halt);

    let out = handle
        .replace_and_resolve(
            intent.intent_id,
            ReplaceRequest::new(None, Some(Decimal::new(11500, 2)), None).unwrap(),
            "reprice the entry",
        )
        .await
        .unwrap();
    assert_eq!(out, ReplaceOutcome::AlreadyTerminal(TerminalState::Filled));
    assert_eq!(patches.load(Ordering::SeqCst), 0);
}

/// The honest-error half: past a filled entry, re-resolving the PARENT could
/// only re-say the parent's own terminal, so `FilledInstead` would misname the
/// leg's fate. The resolve is not entered at all.
#[tokio::test]
async fn a_refused_leg_patch_past_a_filled_entry_is_unresolved_not_filled_instead() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let halt = test_halt(journal.clone());
    let intent = bracket_intent_for(account);
    seed_filled_entry(&journal, &intent, "o-parent").await;
    let (handle, _seen, patches, fail, polls) = spawn_replacing(account, journal.clone(), halt);
    *fail.lock().unwrap() = Some(PatchFailure::Rejected);

    let out = handle
        .replace_and_resolve(
            intent.intent_id,
            ReplaceRequest::new(Some(Leg::Take), Some(Decimal::new(11500, 2)), None).unwrap(),
            "walk the target up",
        )
        .await
        .unwrap();
    match out {
        ReplaceOutcome::Unresolved { reason } => {
            assert!(reason.contains("not journal-resolvable"), "{reason}")
        }
        other => panic!("expected Unresolved, got {other:?}"),
    }
    assert_eq!(patches.load(Ordering::SeqCst), 1, "the wire WAS reached");
    assert_eq!(
        polls.load(Ordering::SeqCst),
        0,
        "the parent is not re-resolved: the entry filled, and no terminal is on file while the exits work"
    );

    let evs = journal.events_since(account, None).await.unwrap();
    assert_eq!(replace_requests(&evs).len(), 1);
    assert!(order_swaps(&evs).is_empty());
    assert_eq!(
        count_kind(&evs, |k| matches!(
            k,
            EventKind::OrderTerminated { intent_id, .. } if *intent_id == intent.intent_id
        )),
        0
    );
}

/// The determinate half of the wire-error split: a 4xx says the venue did
/// NOTHING, so the old order rests at its old terms and the answer is final
/// without a status read. It refused the new terms, not the order's state, so
/// nothing licenses a cancel-then-place: it is `NotReplaced`.
#[tokio::test]
async fn a_determinately_refused_patch_reads_as_not_replaced() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let halt = test_halt(journal.clone());
    let intent = alpha_stop_intent_for(account, Decimal::new(9500, 2));
    seed_working(&journal, &intent, "o-1").await;
    let (handle, _seen, patches, fail, polls) = spawn_replacing(account, journal.clone(), halt);
    *fail.lock().unwrap() = Some(PatchFailure::Refused(422));

    let out = handle
        .replace_and_resolve(
            intent.intent_id,
            ReplaceRequest::new(None, None, Some(Decimal::new(9800, 2))).unwrap(),
            "tighten",
        )
        .await
        .unwrap();
    match out {
        ReplaceOutcome::NotReplaced { reason } => {
            assert!(reason.contains("422"), "{reason}");
            assert!(reason.contains("rests at its old terms"), "{reason}");
        }
        other => panic!("expected NotReplaced, got {other:?}"),
    }
    assert_eq!(patches.load(Ordering::SeqCst), 1, "the wire WAS reached");
    assert_eq!(polls.load(Ordering::SeqCst), 0, "no status read");
}

/// The control: the SAME shape failing with an error the venue may have acted
/// on is `Unresolved`, left to the next pass. Determinacy selects the name.
#[tokio::test]
async fn an_ambiguous_patch_failure_is_unresolved() {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let halt = test_halt(journal.clone());
    let intent = alpha_stop_intent_for(account, Decimal::new(9500, 2));
    seed_working(&journal, &intent, "o-1").await;
    let (handle, _seen, patches, fail, polls) = spawn_replacing(account, journal.clone(), halt);
    *fail.lock().unwrap() = Some(PatchFailure::Rejected);

    let out = handle
        .replace_and_resolve(
            intent.intent_id,
            ReplaceRequest::new(None, None, Some(Decimal::new(9800, 2))).unwrap(),
            "tighten",
        )
        .await
        .unwrap();
    match out {
        ReplaceOutcome::Unresolved { reason } => {
            assert!(reason.contains("the next pass resolves it"), "{reason}");
        }
        other => panic!("expected Unresolved, got {other:?}"),
    }
    assert_eq!(patches.load(Ordering::SeqCst), 1, "the wire WAS reached");
    assert_eq!(polls.load(Ordering::SeqCst), 0, "no status read");
}

/// `scope` halted by a controller over a fresh dir and restored by the next one over it, as a
/// restart restores it, sharing `journal`.
async fn restored_halt(
    journal: Arc<MemJournal>,
    scope: HaltScope,
) -> Arc<HaltController<MemJournal>> {
    let dir = std::env::temp_dir().join(format!(
        "stadium_actor_e2e_halt_{}",
        taji_brokerage::ids::mint("test")
    ));
    HaltController::new(Arc::new(MemJournal::new()), dir.clone(), Clock::Wall)
        .halt(scope, HaltTaxonomy::JournalUnavailable, "stop it")
        .await;
    Arc::new(HaltController::new(journal, dir, Clock::Wall))
}

/// The scopes a restored halt stops `seat:demo`, [`condor_intent`]'s source, at.
fn demo_halts() -> [HaltScope; 2] {
    [HaltScope::Global, HaltScope::Source("seat:demo".into())]
}

/// `seed`'s rows under a condor's id, then that condor resubmitted to an actor under a restored
/// halt on `scope`: its answer, the intent, the seeded row count and the journal after.
async fn resubmitted_under_a_restored_halt(
    scope: HaltScope,
    seed: impl Fn(&OrderIntent) -> Vec<EventKind>,
) -> (
    Result<SubmitOutcome, StadiumError>,
    OrderIntent,
    usize,
    Vec<stadium::event::Event>,
) {
    let account = "5RH00000";
    let journal = Arc::new(MemJournal::new());
    let intent = condor_intent();
    let ts = Clock::Wall.now();
    let rows: Vec<_> = seed(&intent)
        .into_iter()
        .map(|kind| NewEvent::new(account, ts, kind))
        .collect();
    journal.append_money(&rows).await.unwrap();
    let halt = restored_halt(journal.clone(), scope).await;
    let handle = support::spawn_with_passes(
        account,
        journal.clone(),
        RiskGate::new(gate_cfg()),
        Arc::new(SimBroker::new()),
        "tok",
        Clock::Wall,
        halt,
    );
    let out = handle.submit_working(intent.clone()).await;
    let evs = journal.events_since(account, None).await.unwrap();
    (out, intent, rows.len(), evs)
}

/// The acked order a halted seat re-derives after a restart answers `Accepted`, and no refusal
/// row under its id says no order stands there.
#[tokio::test]
async fn a_restored_halts_resubmit_of_an_acked_intent_replays_and_journals_nothing() {
    for scope in demo_halts() {
        let (out, intent, seeded, evs) = resubmitted_under_a_restored_halt(scope, |intent| {
            vec![
                EventKind::IntentReceived {
                    intent: intent.clone(),
                },
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: intent.intent_id,
                    broker: "sim".into(),
                    order_id: "o-1".into(),
                },
            ]
        })
        .await;
        assert!(
            matches!(out, Ok(SubmitOutcome::Accepted { intent_id }) if intent_id == intent.intent_id),
            "{out:?}"
        );
        assert_eq!(
            evs.len(),
            seeded,
            "nothing journaled under a live order's id"
        );
    }
}

/// A committed, unacked intent resubmitted under a restored halt stays ambiguous: its POST may
/// have landed, so no refusal row claims no order exists.
#[tokio::test]
async fn a_restored_halts_resubmit_of_an_unacked_intent_stays_ambiguous() {
    for scope in demo_halts() {
        let (out, _intent, seeded, evs) = resubmitted_under_a_restored_halt(scope, |intent| {
            vec![EventKind::IntentReceived {
                intent: intent.clone(),
            }]
        })
        .await;
        assert!(
            matches!(out, Err(StadiumError::AmbiguousSubmit { .. })),
            "{out:?}"
        );
        assert_eq!(evs.len(), seeded, "nothing journaled under the id");
    }
}

/// An id this account holds only a refusal for names no order: the halt refuses it again, and
/// nothing is committed under it.
#[tokio::test]
async fn a_restored_halts_resubmit_of_a_refused_id_is_refused_uncommitted() {
    for scope in demo_halts() {
        let (out, intent, _seeded, evs) =
            resubmitted_under_a_restored_halt(scope.clone(), |intent| {
                vec![EventKind::IntentRejected {
                    intent_id: intent.intent_id,
                    reason: RejectReason::Halted {
                        scope: HaltScope::Global,
                        taxonomy: HaltTaxonomy::JournalUnavailable,
                    },
                }]
            })
            .await;
        assert_eq!(
            out.unwrap(),
            SubmitOutcome::Rejected(RejectReason::Halted {
                scope,
                taxonomy: HaltTaxonomy::JournalUnavailable,
            })
        );
        assert!(
            !evs.iter().any(|e| matches!(&e.kind,
                EventKind::IntentReceived { intent: i } if i.intent_id == intent.intent_id)),
            "refused before the commit"
        );
    }
}

/// A new id under a restored halt is refused and the refusal journaled under it.
#[tokio::test]
async fn a_restored_halt_refuses_and_journals_a_new_id() {
    for scope in demo_halts() {
        let (out, intent, _seeded, evs) =
            resubmitted_under_a_restored_halt(scope.clone(), |_| vec![]).await;
        let reason = RejectReason::Halted {
            scope,
            taxonomy: HaltTaxonomy::JournalUnavailable,
        };
        assert_eq!(out.unwrap(), SubmitOutcome::Rejected(reason.clone()));
        let kinds: Vec<_> = evs.into_iter().map(|e| e.kind).collect();
        assert_eq!(
            kinds,
            [EventKind::IntentRejected {
                intent_id: intent.intent_id,
                reason,
            }]
        );
    }
}
