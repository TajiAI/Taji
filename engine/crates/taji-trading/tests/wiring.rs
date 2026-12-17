//! A falsifiable exit, through the root's public surface only: it compiles,
//! links, boots and answers. A wiring check, not a behaviour suite — the
//! lifecycle drill is separate.

use std::time::Duration;

use rust_decimal::Decimal;
use stadium::actor::SubmitOutcome;
use taji_brokerage::EquitySession;
use taji_brokerage::intent::{Exec, Instrument, OrderIntent, OrderKind, OrderSource, Side, Tif};
use taji_trading::{
    AGENT_SOURCE, AccountConfig, AgentOrder, Arm, HumanOrder, TradingConfig, TradingRoot,
};
use uuid::Uuid;

/// A row id, as `<state_dir>/accounts/<id>.json` mints one.
const ACCOUNT: &str = "alpaca_paper_0000";

fn config(dir: &std::path::Path) -> TradingConfig {
    TradingConfig {
        carry: None,
        state_dir: dir.to_path_buf(),
        vault: None,
        egress: taji_brokerage::egress::Egress::new(),
        accounts: vec![AccountConfig {
            account: ACCOUNT.to_string(),
            arm: Arm::Sim,
            hash: String::new(),
            tail: String::new(),
        }],
        reconcile_cadence: Duration::from_secs(3600),
        seat_gates: Vec::new(),
        signed_holds: Vec::new(),
    }
}

fn human_equity_intent() -> OrderIntent {
    OrderIntent {
        hedge_ref: None,
        intent_id: taji_types::ids::mint("intent"),
        account: ACCOUNT.to_string(),
        source: OrderSource::Human,
        ref_price: Decimal::new(19000, 2),
        ref_price_asof: taji_types::clock::now(),
        kind: OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "AAPL".into(),
            },
            side: Side::Buy,
            qty: Decimal::new(10, 0),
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

/// The read model refolds off the append notification, so a query issued the
/// instant `submit` returns may race it. Bounded poll rather than a fixed sleep.
async fn await_order(root: &TradingRoot, intent_id: Uuid) -> Option<taji_trading::OrderView> {
    for _ in 0..100 {
        if let Some(view) = root.read_model().order(ACCOUNT, intent_id) {
            return Some(view);
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    None
}

#[tokio::test]
async fn a_human_intent_reaches_the_sim_wire_and_the_query_interface_answers() {
    let dir = tempfile::tempdir().unwrap();
    let root = TradingRoot::boot(&config(dir.path()))
        .await
        .expect("the root boots an account without panicking");

    let intent = human_equity_intent();
    let intent_id = intent.intent_id;
    let outcome = root
        .handle(ACCOUNT)
        .expect("the booted account has a submit surface")
        .submit(intent)
        .await
        .expect("the actor answered");

    assert_eq!(
        outcome,
        SubmitOutcome::Accepted { intent_id },
        "a Human intent must reach place_order on the sim arm"
    );

    let order = await_order(&root, intent_id)
        .await
        .expect("the query interface returns the order snapshot after the submit");
    assert_eq!(order.intent.intent_id, intent_id);
    assert_eq!(order.intent.source, OrderSource::Human);

    let fill_path = root
        .read_model()
        .fill_path(ACCOUNT)
        .expect("the account has a folded fill path");
    assert_eq!(fill_path.intents, 1);
    assert_eq!(fill_path.acked, 1);
}

/// The same wire, for an agent proposal the human approved. `AgentOrder` wraps
/// the ticket's own `HumanOrder`, so the only thing that differs downstream is
/// the source the journal folds — and it routes only because `gate_config`
/// seeds `agent:taji-agent` a row: the gate's `sources` map is deny-by-default,
/// and a source with no row is refused `NotAllowlisted` before any rule runs.
#[tokio::test]
async fn an_agent_sourced_intent_reaches_the_sim_wire_as_agent() {
    let dir = tempfile::tempdir().unwrap();
    let root = TradingRoot::boot(&config(dir.path())).await.expect("boot");

    let placed = root
        .place_market(
            AgentOrder {
                order: HumanOrder {
                    hedge_ref: None,
                    account: ACCOUNT.to_string(),
                    kind: human_equity_intent().kind,
                    ref_price: Decimal::new(19000, 2),
                    ref_price_asof: taji_types::clock::now(),
                },
            }
            .compose(),
        )
        .await
        .expect("the actor answered");

    assert_eq!(
        placed.outcome,
        SubmitOutcome::Accepted {
            intent_id: placed.intent_id
        },
        "an Agent intent must reach place_order on the sim arm"
    );

    let order = await_order(&root, placed.intent_id)
        .await
        .expect("the query interface returns the order snapshot after the submit");
    assert_eq!(
        order.intent.source,
        OrderSource::Agent(AGENT_SOURCE.to_string()),
        "the journal must be able to tell this from an order the human placed"
    );
}

/// The append notification is the read model's wake-up and the root's third
/// upward surface. It fires on the intent-before-wire commit.
#[tokio::test]
async fn the_append_notification_names_the_account_it_committed_on() {
    let dir = tempfile::tempdir().unwrap();
    let root = TradingRoot::boot(&config(dir.path())).await.expect("boot");
    let mut appends = root.subscribe();

    root.handle(ACCOUNT)
        .unwrap()
        .submit(human_equity_intent())
        .await
        .expect("the actor answered");

    let append = appends.recv().await.expect("an append was broadcast");
    assert_eq!(append.accounts, vec![ACCOUNT.to_string()]);
}
