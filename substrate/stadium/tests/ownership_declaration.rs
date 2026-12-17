//! The reconciler DECLARES who owns each position, once per change.
//!
//! The journal declares which seat owns each position; a fill no seat claims (a manual buy in
//! the account) is owned by UNKNOWN. Ownership itself is decided -- per `(account, claim_key)`,
//! by the fold -- but in memory, rebuilt on every replay and readable by nothing that reads the
//! journal. `EventKind::OwnershipDeclared` is the record of that answer.
//!
//! `projection.rs`'s unit tests pin WHAT a declaration says. This file pins WHEN one is written,
//! and it drives the real `fold_and_reconcile` to do it, because the write rule -- append iff the
//! recomputed declaration differs from the last one on file -- is a property of the pass and not
//! of the type. A per-pass row would grow a durable journal without bound on a quiet account;
//! a row that never re-fires would let a real ownership change go unrecorded.
//!
//! # It is a RECORD, and this file does not test it as an input
//!
//! Nothing here asserts that a declaration changes any decision, because nothing reads one back:
//! the gate asks the projection, the relay asks the projection, and a seat is served the fold. A
//! test that made the declaration load-bearing would be pinning the design that was rejected.

use std::collections::BTreeMap;
use std::sync::Arc;

use rust_decimal::Decimal;
use stadium::boot::{AccountBindings, AccountSources, fold_and_reconcile};
use stadium::clock::Clock;
use stadium::event::{DeclaredPosition, EventKind, NewEvent, Owner, TerminalSource, TerminalState};
use stadium::halt::HaltController;
use stadium::journal::Journal;
use stadium::journal::mem::MemJournal;
use stadium::sim::SimBroker;
use taji_brokerage::EquitySession;
use taji_brokerage::FillSource;
use taji_brokerage::execution::InstrumentPosition;
use taji_brokerage::intent::{Exec, Instrument, OrderIntent, OrderKind, OrderSource, Side, Tif};
use taji_brokerage::traits::ExecutionOps;

const ACCOUNT: &str = "ACCT-DECL";
const SOURCE: &str = "seat:alpha";

fn halt_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "ownership_decl_{tag}_{}",
        taji_brokerage::ids::mint("test")
    ));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn bindings() -> AccountBindings {
    BTreeMap::from([(ACCOUNT.to_string(), "sim".to_string())])
}

fn sources() -> AccountSources {
    AccountSources::from_pairs([(ACCOUNT.to_string(), SOURCE.to_string())])
}

/// A fully terminal equity buy of `qty` `symbol` by `alpha`.
async fn seed_fill(journal: &Arc<MemJournal>, symbol: &str, qty: i64, at: jiff::Timestamp) {
    let iid = taji_brokerage::ids::mint("intent");
    let order_id = format!("sim-ord-1-{symbol}");
    journal
        .append_money(&[
            NewEvent::new(
                ACCOUNT,
                at,
                EventKind::IntentReceived {
                    intent: OrderIntent {
                        hedge_ref: None,
                        intent_id: iid,
                        account: ACCOUNT.to_string(),
                        source: OrderSource::Seat("alpha".into()),
                        ref_price: Decimal::new(50000, 2),
                        ref_price_asof: at,
                        kind: OrderKind::Order {
                            instrument: Instrument::Equity {
                                symbol: symbol.to_string(),
                            },
                            side: Side::Buy,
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
                    },
                },
            ),
            NewEvent::new(
                ACCOUNT,
                at,
                EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "sim".into(),
                    order_id: order_id.clone(),
                },
            ),
            NewEvent::new(
                ACCOUNT,
                at,
                EventKind::LegFilled {
                    intent_id: iid,
                    broker: "sim".into(),
                    order_id: order_id.clone(),
                    instrument_id: symbol.to_string(),
                    side: Side::Buy,
                    price: Decimal::new(500, 0),
                    quantity: Decimal::new(qty, 0),
                    fee: None,
                    fee_in_kind: None,
                    execution_id: format!("e-{symbol}"),
                    fill_source: FillSource::BrokerWire,
                    role: None,
                    tranche: None,
                },
            ),
            NewEvent::new(
                ACCOUNT,
                at,
                EventKind::OrderTerminated {
                    intent_id: iid,
                    order_id,
                    state: TerminalState::Filled,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "sim".into(),
                    why: None,
                },
            ),
        ])
        .await
        .expect("seed a fill");
}

/// One boot pass over the account, against a `SimBroker` holding `venue_holds` so the pass
/// reconciles CLEAN rather than raising a finding.
async fn run_pass(journal: &Arc<MemJournal>, venue_holds: &[(&str, i64)], tag: &str) {
    let dir = halt_dir(tag);
    let sim = Arc::new(SimBroker::new());
    sim.reseed_from_journal(
        ACCOUNT,
        venue_holds
            .iter()
            .map(|(id, q)| InstrumentPosition {
                instrument_id: (*id).to_string(),
                side_quantity: Decimal::new(*q, 0),
                avg_entry_price: None,
                current_price: None,
            })
            .collect(),
        1,
    );
    let brokers: BTreeMap<String, Arc<dyn ExecutionOps>> =
        BTreeMap::from([("sim".to_string(), sim as Arc<dyn ExecutionOps>)]);
    let halt = Arc::new(HaltController::new(
        journal.clone(),
        dir.clone(),
        Clock::Wall,
    ));
    let mut boot_halt_reason = None;
    fold_and_reconcile(
        &bindings(),
        &sources(),
        journal,
        &brokers,
        &BTreeMap::new(),
        &BTreeMap::new(),
        "tok",
        &Clock::Wall,
        &halt,
        &mut boot_halt_reason,
    )
    .await
    .expect("the pass runs");
    let _ = std::fs::remove_dir_all(&dir);
}

async fn declarations(journal: &Arc<MemJournal>) -> Vec<Vec<DeclaredPosition>> {
    journal
        .events_since(ACCOUNT, None)
        .await
        .expect("read the stream")
        .into_iter()
        .filter_map(|e| match e.kind {
            EventKind::OwnershipDeclared { positions, .. } => Some(positions),
            _ => None,
        })
        .collect()
}

/// The write rule, both halves: a pass over a changed book declares, and a pass over an
/// unchanged one does not. The second half is the one that matters for a durable journal --
/// without it a quiet account writes a row a minute forever.
#[tokio::test]
async fn a_pass_declares_the_owner_once_and_a_second_pass_over_the_same_book_declares_nothing() {
    let journal = Arc::new(MemJournal::new());
    seed_fill(
        &journal,
        "QQQ",
        100,
        "2026-08-17T13:30:00Z".parse().unwrap(),
    )
    .await;

    run_pass(&journal, &[("QQQ", 100)], "first").await;
    let after_first = declarations(&journal).await;
    assert_eq!(
        after_first,
        vec![vec![DeclaredPosition {
            instrument_id: "QQQ".into(),
            net: Decimal::new(100, 0),
            owner: Owner::Seat {
                source_key: SOURCE.into()
            },
        }]],
        "one declaration, naming the seat whose intent claimed the key"
    );

    run_pass(&journal, &[("QQQ", 100)], "second").await;
    assert_eq!(
        declarations(&journal).await,
        after_first,
        "the book did not change, so no second row was written"
    );
}

/// A book that CHANGES declares again, and the new row states the new book. Without this the
/// rule above would be satisfied by never declaring twice at all.
#[tokio::test]
async fn a_changed_book_declares_again() {
    let journal = Arc::new(MemJournal::new());
    let at: jiff::Timestamp = "2026-08-17T13:30:00Z".parse().unwrap();
    seed_fill(&journal, "QQQ", 100, at).await;
    run_pass(&journal, &[("QQQ", 100)], "before").await;

    seed_fill(&journal, "SPY", 5, at).await;
    run_pass(&journal, &[("QQQ", 100), ("SPY", 5)], "after").await;

    let all = declarations(&journal).await;
    assert_eq!(all.len(), 2, "two books, two declarations");
    assert_eq!(
        all[1]
            .iter()
            .map(|p| p.instrument_id.as_str())
            .collect::<Vec<_>>(),
        vec!["QQQ", "SPY"],
        "the newest declaration states the whole book, sorted by instrument id"
    );
    assert!(
        all[1].iter().all(|p| p.owner
            == Owner::Seat {
                source_key: SOURCE.into()
            }),
        "alpha claimed both keys"
    );
}

/// An account holding nothing declares the EMPTY list -- once. "The reconciler looked and there
/// is nothing here" is a statement; a journal that simply says nothing is not.
#[tokio::test]
async fn an_empty_book_declares_an_empty_list_exactly_once() {
    let journal = Arc::new(MemJournal::new());
    // A stream that exists (so the account is real) and holds nothing: a fill, fully offset.
    seed_fill(
        &journal,
        "QQQ",
        100,
        "2026-08-17T13:30:00Z".parse().unwrap(),
    )
    .await;
    journal
        .append_money(&[NewEvent::new(
            ACCOUNT,
            "2026-08-17T13:31:00Z".parse().unwrap(),
            EventKind::PositionAdjusted {
                source: TerminalSource::HumanReported,
                reason: "flattened outside stadium".into(),
                adjustment_id: "adopt:QQQ:0".into(),
                body: stadium::event::AdjustmentBody::LegOffset {
                    instrument_id: "QQQ".into(),
                    instrument: taji_brokerage::intent::Instrument::Equity {
                        symbol: "QQQ".into(),
                    },
                    quantity_delta: Decimal::new(-100, 0),
                },
            },
        )])
        .await
        .expect("offset the leg");

    run_pass(&journal, &[], "empty-first").await;
    run_pass(&journal, &[], "empty-second").await;
    assert_eq!(
        declarations(&journal).await,
        vec![Vec::<DeclaredPosition>::new()],
        "the affirmative empty declaration, written once and not repeated"
    );
}
