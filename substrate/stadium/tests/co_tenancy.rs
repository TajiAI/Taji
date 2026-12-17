//! Two seats, ONE account: the capability co-tenancy needs, driven end to end.
//!
//! # Why this file exists
//!
//! Every ownership mechanism in this crate was BUILT multi-source and RUN single-source. Gate
//! rule 6, `owner_of_instrument` and the by-source fold all take a source key
//! and have always been handed exactly one per account, because the venue registry refused two
//! ENABLED seats naming one account. That refusal is a stopgap, and "designed for it" is
//! not evidence: a mechanism that has only ever seen one source cannot have been wrong about the
//! second, and cannot have been right about it either.
//!
//! So these drive TWO `Seat` sources through ONE `AccountActor` on ONE account over ONE
//! `SimBroker` -- the exact topology the venue will compose -- and assert the four claims the
//! model makes about it: disjoint books reconcile clean, a co-tenant cannot open on a key another
//! source owns, an unjournaled venue leg is classified rather than swallowed, and a halt latched
//! on one source does not block the other's flatten.

use std::collections::BTreeMap;
use std::sync::Arc;

use rust_decimal::Decimal;
use stadium::actor::{AccountActor, AccountSignals, SubmitOutcome};
use stadium::boot::{AccountBindings, AccountSources, fold_and_reconcile};
use stadium::clock::Clock;
use stadium::event::{EventKind, Owner};
use stadium::gate::{GateConfig, RejectReason, RiskGate};
use stadium::halt::{HaltController, HaltScope, HaltTaxonomy};
use stadium::journal::Journal;
use stadium::journal::mem::MemJournal;
use stadium::projection::Projections;
use stadium::reconcile::listed_pass;
use stadium::reconcile_ops::{ReconcileOps, ReconcileView};
use stadium::sim::{Script, SimBroker};
use taji_brokerage::EquitySession;
use taji_brokerage::execution::InstrumentPosition;
use taji_brokerage::intent::{Exec, Instrument, OrderIntent, OrderKind, OrderSource, Side, Tif};
use taji_brokerage::traits::ExecutionOps;

const ACCOUNT: &str = "ACCT-SHARED";
const A: &str = "seat:alpha";
const B: &str = "seat:beta";

/// One gate config admitting BOTH sources on this one account.
fn gate_cfg() -> GateConfig {
    let toml_str = format!(
        r#"
        [sources."{A}"]
        kill = false
        max_ref_price_age_ms = 600000000
        capped_only = false
        max_intents_per_minute = 100
        notional_cap = "250000"
        max_contracts = "1000000"
        max_future_contracts = "1000000"
        allow = ["{ACCOUNT}/Equity"]
        [sources."{A}".position_limits]
        [sources."{B}"]
        kill = false
        max_ref_price_age_ms = 600000000
        capped_only = false
        max_intents_per_minute = 100
        notional_cap = "250000"
        max_contracts = "1000000"
        max_future_contracts = "1000000"
        allow = ["{ACCOUNT}/Equity"]
        [sources."{B}".position_limits]
    "#
    );
    toml::from_str(&toml_str).unwrap()
}

/// A fresh halt-plane directory per test: the controller writes its latch history there and the
/// tests read the latches back through the controller, so the path only has to be unshared.
fn halt_dir(tag: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "co_tenancy_{tag}_{}",
        taji_brokerage::ids::mint("test")
    ))
}

fn equity_intent(seat: &str, symbol: &str, side: Side, qty: i64) -> OrderIntent {
    OrderIntent {
        hedge_ref: None,
        intent_id: taji_brokerage::ids::mint("intent"),
        account: ACCOUNT.to_string(),
        source: OrderSource::Seat(seat.into()),
        ref_price: Decimal::new(500, 0),
        ref_price_asof: stadium::clock::Clock::Wall.now(),
        kind: OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: symbol.into(),
            },
            side,
            qty: Decimal::new(qty, 0),
            entry: Some(Exec::Market),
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

struct Rig {
    journal: Arc<MemJournal>,
    sim: Arc<SimBroker>,
    halt: Arc<HaltController<MemJournal>>,
    handle: stadium::actor::StadiumHandle,
}

fn rig(tag: &str) -> Rig {
    let journal = Arc::new(MemJournal::new());
    let sim = Arc::new(SimBroker::new());
    let halt = Arc::new(HaltController::new(
        journal.clone(),
        halt_dir(tag),
        Clock::Wall,
    ));
    // ONE actor for the account, which is the point: co-tenants are multi-producer into one
    // per-account writer task (`stadium::actor`), not a task apiece. No pass loop: `fill` runs
    // the one pass that books it, so a test's boot passes are the only others.
    let handle = AccountActor::spawn(
        ACCOUNT,
        journal.clone(),
        RiskGate::new(gate_cfg()),
        sim.clone(),
        "tok",
        Clock::Wall,
        halt.clone(),
        AccountSignals::new(),
    );
    Rig {
        journal,
        sim,
        halt,
        handle,
    }
}

async fn fill(rig: &Rig, seat: &str, symbol: &str, side: Side, qty: i64) -> uuid::Uuid {
    let intent = equity_intent(seat, symbol, side, qty);
    rig.sim
        .script(&intent.intent_id.to_string(), Script::FillAfterPolls(0));
    let intent_id = match rig.handle.submit_working(intent.clone()).await.unwrap() {
        SubmitOutcome::Accepted { intent_id } => intent_id,
        other => panic!("{seat} on {symbol} must be accepted; got {other:?}"),
    };
    let view: Arc<dyn ReconcileOps> = Arc::new(ReconcileView::new(rig.sim.clone()));
    let now = stadium::clock::Clock::Wall.now();
    listed_pass(ACCOUNT, &rig.journal, &view, None, "tok", now, &rig.halt)
        .await
        .unwrap();
    intent_id
}

/// Run the real boot reconcile over this account with BOTH sources bound to it, latching onto
/// the rig's OWN halt controller so a halt the pass raises is visible to the assertions.
async fn boot_pass(rig: &Rig) -> &'static str {
    let brokers: BTreeMap<String, Arc<dyn ExecutionOps>> =
        BTreeMap::from([("sim".to_string(), rig.sim.clone() as Arc<dyn ExecutionOps>)]);
    let bindings: AccountBindings = BTreeMap::from([(ACCOUNT.to_string(), "sim".to_string())]);
    let sources = AccountSources::from_pairs([
        (ACCOUNT.to_string(), A.to_string()),
        (ACCOUNT.to_string(), B.to_string()),
    ]);
    let mut reason = None;
    let prepared = fold_and_reconcile(
        &bindings,
        &sources,
        &rig.journal,
        &brokers,
        &BTreeMap::new(),
        &BTreeMap::new(),
        "tok",
        &Clock::Wall,
        &rig.halt,
        &mut reason,
    )
    .await
    .expect("the pass runs");
    prepared.outcomes[0].1
}

/// Two sources trading DISJOINT keys on one account reconcile CLEAN, and neither
/// one's position is reported as out of scope.
///
/// `out_of_scope` is the multi-actor observability channel -- a venue-held instrument nothing of
/// ours names. A co-tenant's own position must never land in it, because that would report a
/// legitimately-held position as somebody else's every pass.
#[tokio::test]
async fn two_sources_on_one_account_trading_different_keys_reconcile_clean() {
    let r = rig("clean");
    fill(&r, "alpha", "QQQ", Side::Buy, 10).await;
    fill(&r, "beta", "SPY", Side::Buy, 5).await;

    let events = r.journal.events_since(ACCOUNT, None).await.unwrap();
    let p = Projections::from_events(&events);
    assert_eq!(p.owner_of("ACCT-SHARED", "QQQ"), Some(A));
    assert_eq!(p.owner_of("ACCT-SHARED", "SPY"), Some(B));

    assert_eq!(
        boot_pass(&r).await,
        "Reconciled",
        "two books on one account, both journaled, both held by the venue"
    );
    assert!(
        r.halt.halt_of(&HaltScope::Source(A.into())).is_none()
            && r.halt.halt_of(&HaltScope::Source(B.into())).is_none(),
        "a clean pass latches nothing on either tenant"
    );

    let after = r.journal.events_since(ACCOUNT, None).await.unwrap();
    let declared = after
        .iter()
        .rev()
        .find_map(|e| match &e.kind {
            EventKind::OwnershipDeclared { positions, .. } => Some(positions.clone()),
            _ => None,
        })
        .expect("the pass declares the book's ownership");
    assert!(
        declared.iter().all(|d| d.owner != Owner::Unknown),
        "neither co-tenant's own position is reported as somebody else's: {declared:?}"
    );
}

/// Gate rule 6 refuses a co-tenant's OPEN on a key another source owns, and refuses
/// it ABOVE the wire -- no order exists.
///
/// This is the whole of the ownership refusal on a shared account. The refusal names the owner, so the refused seat
/// can say WHY rather than retrying into the same wall.
#[tokio::test]
async fn a_co_tenant_may_not_open_on_a_key_another_source_owns() {
    let r = rig("conflict");
    fill(&r, "alpha", "QQQ", Side::Buy, 10).await;

    let intruder = equity_intent("beta", "QQQ", Side::Buy, 1);
    let before = r.journal.events_since(ACCOUNT, None).await.unwrap().len();
    let out = r.handle.submit(intruder.clone()).await.unwrap();
    match out {
        SubmitOutcome::Rejected(RejectReason::OwnershipConflict { claim_key, owner }) => {
            assert_eq!(claim_key, "QQQ");
            assert_eq!(
                owner.as_deref(),
                Some(A),
                "the refusal NAMES the owner, so the refused seat can say why"
            );
        }
        other => panic!("beta's open on alpha's key must be refused; got {other:?}"),
    }

    let after = r.journal.events_since(ACCOUNT, None).await.unwrap();
    assert!(
        !after[before..]
            .iter()
            .any(|e| matches!(e.kind, EventKind::OrderAcked { .. })),
        "refused ABOVE the wire: no order exists"
    );
    assert!(
        after[before..]
            .iter()
            .any(|e| matches!(e.kind, EventKind::IntentRejected { .. })),
        "and the refusal is journaled"
    );
}

/// An UNJOURNALED broker leg already sitting on the key a co-tenant then trades.
///
/// On a co-tenanted account the answer decides whether one seat's stale venue leg halts the
/// whole account or only its owner, so it is pinned here rather than reasoned about.
#[tokio::test]
async fn an_unjournaled_broker_leg_on_a_key_a_co_tenant_then_trades() {
    let r = rig("unjournaled");
    // A leg the venue already holds and no journal row of ours names.
    r.sim.set_positions(
        ACCOUNT,
        vec![InstrumentPosition {
            instrument_id: "QQQ".into(),
            side_quantity: Decimal::new(7, 0),
            avg_entry_price: None,
            current_price: None,
        }],
    );
    fill(&r, "alpha", "QQQ", Side::Buy, 10).await;
    fill(&r, "beta", "SPY", Side::Buy, 5).await;

    assert_eq!(
        boot_pass(&r).await,
        "Pending",
        "the first boot opens a break"
    );
    assert!(r.halt.halt_of(&HaltScope::Source(A.into())).is_none());
    let outcome = boot_pass(&r).await;
    let events = r.journal.events_since(ACCOUNT, None).await.unwrap();
    let adjusted = events
        .iter()
        .filter(|e| matches!(e.kind, EventKind::PositionAdjusted { .. }))
        .count();

    // The venue's 17 against our claimed 10 is a `QuantityExcess` on a leg we do own. The restart
    // sees it identical and confirms it, halting rather than adopting 7 shares nothing ordered.
    assert_eq!(outcome, "Confirmed");
    assert_eq!(adjusted, 0, "boot adopts nothing it cannot account for");

    // The co-tenancy claim, and the whole point: the finding names ONE leg, alpha owns
    // that leg, so ONLY alpha is halted, never beta, for a leg beta never touched.
    assert_eq!(
        r.halt
            .halt_of(&HaltScope::Source(A.into()))
            .map(|h| h.taxonomy),
        Some(HaltTaxonomy::ReconcileIrreconcilable),
        "the leg's owner is halted"
    );
    assert!(
        r.halt.halt_of(&HaltScope::Source(B.into())).is_none(),
        "and the co-tenant who never touched the leg keeps trading"
    );
}

/// A halt latched on ONE source does not block the OTHER source's trading on the same account,
/// and blocks the halted source's own orders.
#[tokio::test]
async fn a_halt_on_one_tenant_leaves_the_others_trading() {
    let r = rig("exempt");
    fill(&r, "alpha", "QQQ", Side::Buy, 10).await;
    fill(&r, "beta", "SPY", Side::Buy, 5).await;

    r.halt
        .halt(
            HaltScope::Source(A.into()),
            HaltTaxonomy::ReconcileIrreconcilable,
            "alpha's book is in trouble",
        )
        .await;

    // beta is untouched: its OPEN is still admitted.
    let open = equity_intent("beta", "SPY", Side::Buy, 1);
    r.sim
        .script(&open.intent_id.to_string(), Script::FillAfterPolls(0));
    assert!(
        matches!(
            r.handle.submit_working(open).await.unwrap(),
            SubmitOutcome::Accepted { .. }
        ),
        "a halt on alpha must not stop beta trading"
    );

    // alpha's own OPEN is refused.
    match r
        .handle
        .submit(equity_intent("alpha", "IWM", Side::Buy, 1))
        .await
        .unwrap()
    {
        SubmitOutcome::Rejected(RejectReason::Halted { scope, .. }) => {
            assert_eq!(scope, HaltScope::Source(A.into()));
        }
        other => panic!("a halted source may not OPEN; got {other:?}"),
    }
}
