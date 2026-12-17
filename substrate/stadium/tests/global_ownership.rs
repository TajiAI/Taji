//! One seat owns a claim key across every account of a venue. Two `AccountActor`s on ONE
//! `MemJournal`, one `SimBroker` each: the gate sees only its own account, so the cross-account
//! refusal is the journal's claim step (`stadium::journal::claim`), surfaced by the actor as a
//! reject, and a `claims` row the fold contradicts is a global halt.

use std::sync::Arc;

use rust_decimal::Decimal;
mod support;

use stadium::actor::{StadiumHandle, SubmitOutcome};
use stadium::clock::Clock;
use stadium::event::EventKind;
use stadium::gate::{GateConfig, RejectReason, RiskGate};
use stadium::halt::{HaltController, HaltScope, HaltTaxonomy};
use stadium::journal::Journal;
use stadium::journal::mem::MemJournal;
use stadium::sim::{Script, SimBroker};
use taji_brokerage::EquitySession;
use taji_brokerage::intent::{Exec, Instrument, OrderIntent, OrderKind, OrderSource, Side, Tif};
use taji_brokerage::traits::ExecutionOps;

const ACCT_A: &str = "A";
const ACCT_B: &str = "B";
const ALPHA: &str = "seat:alpha";
const BETA: &str = "seat:beta";

/// Both sources admitted on both accounts, so every refusal below is the journal's, not the gate's.
fn gate_cfg() -> GateConfig {
    let source = |s: &str| {
        format!(
            r#"
        [sources."{s}"]
        kill = false
        max_ref_price_age_ms = 600000000
        capped_only = false
        max_intents_per_minute = 100
        notional_cap = "250000"
        max_contracts = "1000000"
        max_future_contracts = "1000000"
        allow = ["{ACCT_A}/Equity", "{ACCT_B}/Equity"]
        [sources."{s}".position_limits]
    "#
        )
    };
    toml::from_str(&format!("{}{}", source(ALPHA), source(BETA))).unwrap()
}

fn equity_intent(seat: &str, account: &str, symbol: &str) -> OrderIntent {
    OrderIntent {
        hedge_ref: None,
        intent_id: taji_brokerage::ids::mint("intent"),
        account: account.to_string(),
        source: OrderSource::Seat(seat.into()),
        ref_price: Decimal::new(500, 0),
        ref_price_asof: stadium::clock::Clock::Wall.now(),
        kind: OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: symbol.into(),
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
    }
}

struct Rig {
    journal: Arc<MemJournal>,
    sim_a: Arc<SimBroker>,
    sim_b: Arc<SimBroker>,
    halt: Arc<HaltController<MemJournal>>,
    a: StadiumHandle,
    b: StadiumHandle,
}

fn rig() -> Rig {
    let journal = Arc::new(MemJournal::new());
    let halt = Arc::new(HaltController::new(
        journal.clone(),
        std::env::temp_dir().join(format!(
            "global_ownership_{}",
            taji_brokerage::ids::mint("test")
        )),
        Clock::Wall,
    ));
    let (sim_a, sim_b) = (Arc::new(SimBroker::new()), Arc::new(SimBroker::new()));
    let spawn = |account: &str, sim: &Arc<SimBroker>| {
        support::spawn_with_passes(
            account,
            journal.clone(),
            RiskGate::new(gate_cfg()),
            sim.clone(),
            "tok",
            Clock::Wall,
            halt.clone(),
        )
    };
    let (a, b) = (spawn(ACCT_A, &sim_a), spawn(ACCT_B, &sim_b));
    Rig {
        journal,
        sim_a,
        sim_b,
        halt,
        a,
        b,
    }
}

fn is_conflict(out: &SubmitOutcome, key: &str, owner: &str) -> bool {
    matches!(out, SubmitOutcome::Rejected(RejectReason::OwnershipConflict { claim_key, owner: o })
        if claim_key == key && o.as_deref() == Some(owner))
}

#[tokio::test]
async fn a_key_one_seat_holds_in_one_account_is_refused_to_another_in_another() {
    let r = rig();
    let buy = equity_intent("alpha", ACCT_A, "ALAB");
    r.sim_a
        .script(&buy.intent_id.to_string(), Script::FillAfterPolls(0));
    let out = r.a.submit(buy).await.unwrap();
    assert!(
        matches!(out, SubmitOutcome::Accepted { .. }),
        "alpha in A: {out:?}"
    );

    let out =
        r.b.submit(equity_intent("beta", ACCT_B, "ALAB"))
            .await
            .unwrap();
    assert!(is_conflict(&out, "ALAB", ALPHA), "beta in B: {out:?}");
    let b_rows = r.journal.events_since(ACCT_B, None).await.unwrap();
    assert!(
        matches!(&b_rows.last().unwrap().kind, EventKind::IntentRejected { reason: RejectReason::OwnershipConflict { claim_key, owner }, .. }
            if claim_key == "ALAB" && owner.as_deref() == Some(ALPHA)),
        "B's last row is the journaled reject: {b_rows:?}"
    );
    for acct in [ACCT_A, ACCT_B] {
        assert!(
            !r.journal
                .events_since(acct, None)
                .await
                .unwrap()
                .iter()
                .any(|e| matches!(e.kind, EventKind::Halted { .. })),
            "a conflict halts nothing"
        );
    }
    assert!(!r.halt.is_halted(&HaltScope::Global));
    let epoch = jiff::Timestamp::from_second(0).unwrap();
    assert!(
        r.sim_b
            .orders_since("tok", ACCT_B, epoch)
            .await
            .unwrap()
            .is_empty(),
        "B's broker received nothing"
    );

    // A `claims` row written outside the claiming transaction, naming beta while A's fold names
    // alpha: a global halt, then the reject.
    r.journal.set_claim_owner("ALAB", BETA);
    let out =
        r.a.submit(equity_intent("alpha", ACCT_A, "ALAB"))
            .await
            .unwrap();
    assert!(is_conflict(&out, "ALAB", BETA), "alpha in A: {out:?}");
    assert!(r.halt.is_halted(&HaltScope::Global));
    assert_eq!(
        r.halt.halt_of(&HaltScope::Global).map(|h| h.taxonomy),
        Some(HaltTaxonomy::ProtocolContradiction)
    );
}

/// One intent id sent to a second account is that account's refusal, not a dedupe against the
/// first's row: nothing reaches B's journal or its broker, and A keeps its order.
#[tokio::test]
async fn an_intent_id_one_account_holds_is_refused_on_another() {
    let r = rig();
    let buy = equity_intent("alpha", ACCT_A, "ALAB");
    r.sim_a
        .script(&buy.intent_id.to_string(), Script::FillAfterPolls(0));
    let out = r.a.submit(buy.clone()).await.unwrap();
    assert!(
        matches!(out, SubmitOutcome::Accepted { .. }),
        "alpha in A: {out:?}"
    );

    let again = OrderIntent {
        account: ACCT_B.to_string(),
        ..buy.clone()
    };
    let out = r.b.submit(again).await;
    assert!(
        matches!(&out, Ok(SubmitOutcome::Rejected(RejectReason::IntentIdOnAnotherAccount { intent_id, account }))
            if *intent_id == buy.intent_id && account == ACCT_A),
        "the same id in B: {out:?}"
    );
    assert!(
        r.journal
            .events_since(ACCT_B, None)
            .await
            .unwrap()
            .is_empty(),
        "B journals nothing"
    );
    let epoch = jiff::Timestamp::from_second(0).unwrap();
    assert!(
        r.sim_b
            .orders_since("tok", ACCT_B, epoch)
            .await
            .unwrap()
            .is_empty(),
        "B's broker received nothing"
    );
    assert!(
        r.journal
            .events_since(ACCT_A, None)
            .await
            .unwrap()
            .iter()
            .any(|e| matches!(&e.kind, EventKind::IntentReceived { intent } if intent.intent_id == buy.intent_id)),
        "A keeps its order"
    );
    assert!(!r.halt.is_halted(&HaltScope::Global));
}
