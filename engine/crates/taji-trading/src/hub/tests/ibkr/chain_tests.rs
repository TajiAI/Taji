//! IBKR's chain read keeps every Gateway call's answer and an open replays it.
//! `FakeTws` stands in for the Gateway; nothing dials.

use std::future::Ready;
use std::sync::Arc;

use bytes::Bytes;
use serde_json::{Value, json};
use taji_brokerage::{DataProduct, InstrumentClass, Subject};
use taji_ibkr::fake::{ChainRow, FakeTws};
use taji_ibkr::ibapi::contracts::{Contract, ContractDetails, OptionRight};
use taji_ibkr::raw::CHAINS_FORMAT;
use taji_ibkr::source::over;
use taji_ibkr::{Greeks, Snapshot};

use crate::error::TradingError;
use crate::hub::Hub;
use crate::hub::products::{self, Unit, serve_read};
use crate::hub::raw;
use crate::hub::store::{self, Store};
use crate::hub::tests::{FakeStream, alpaca, store as a_store};

const ACCOUNT: &str = "DU1234567";
const AAPL_CONID: i32 = 100_001;

/// The New York date `days` on from now.
fn expiry_in(days: i64) -> jiff::civil::Date {
    taji_types::clock::now()
        .checked_add(jiff::SignedDuration::from_hours(24 * days))
        .expect("a time")
        .in_tz("America/New_York")
        .expect("New York")
        .date()
}

fn aapl() -> Subject {
    "equity:AAPL".parse().expect("an item")
}

/// A quoted snapshot: bid 2.0, ask 2.2 and no model greeks.
fn quoted() -> Snapshot {
    Snapshot {
        ticks: vec![1, 2, 4],
        bid: Some(2.0),
        ask: Some(2.2),
        last: Some(2.1),
        volume: Some(3.0),
        at: time::OffsetDateTime::from(taji_types::clock::system_now()),
        ..Snapshot::default()
    }
}

/// `root`'s calls on `expiry`, one per strike, conids from `first`.
fn calls(
    root: &str,
    expiry: jiff::civil::Date,
    strikes: &[f64],
    first: i32,
) -> Vec<ContractDetails> {
    strikes
        .iter()
        .zip(first..)
        .map(|(&strike, conid)| {
            let mut contract = Contract::option(
                root,
                expiry.strftime("%Y%m%d").to_string().parse().unwrap(),
                strike,
                OptionRight::Call,
            );
            contract.contract_id = conid;
            contract.trading_class = root.into();
            contract.local_symbol = format!(
                "{root:<6}{}C{:08}",
                expiry.strftime("%y%m%d"),
                (strike * 1000.0) as u64
            );
            ContractDetails {
                contract,
                ..ContractDetails::default()
            }
        })
        .collect()
}

/// AAPL's SMART chain on `expiry` listing `strikes` as calls, the stock's last
/// 200 and every contract quoted, IB computing the greeks it was not given.
fn aapl_fake(expiry: jiff::civil::Date, strikes: &[f64]) -> Arc<FakeTws> {
    let fake = FakeTws::default();
    *fake.accounts.lock().unwrap() = vec![ACCOUNT.into()];
    let mut stock = ContractDetails {
        contract: Contract::stock("AAPL").build(),
        ..ContractDetails::default()
    };
    stock.contract.contract_id = AAPL_CONID;
    fake.details(vec![stock]);
    *fake.chains.lock().unwrap() = vec![ChainRow {
        trading_class: "AAPL".into(),
        multiplier: "100".into(),
        exchange: "SMART".into(),
        expirations: vec![expiry.strftime("%Y%m%d").to_string()],
        strikes: strikes.to_vec(),
    }];
    fake.snapshots.lock().unwrap().push((
        AAPL_CONID,
        Snapshot {
            ticks: vec![68],
            last: Some(200.0),
            ..Snapshot::default()
        },
    ));
    *fake.snapshot.lock().unwrap() = Some(quoted());
    *fake.computed.lock().unwrap() = Some(Greeks {
        iv: Some(0.31),
        delta: Some(0.5),
        gamma: Some(0.02),
        vega: Some(0.1),
        theta: Some(-0.05),
        option_price: None,
        underlying_price: None,
    });
    fake.option_details.lock().unwrap().push((
        format!("AAPL {} C", expiry.strftime("%Y%m%d")),
        calls("AAPL", expiry, strikes, 100),
    ));
    Arc::new(fake)
}

fn seated(rt: &tokio::runtime::Handle, store: &Store, fake: Arc<FakeTws>) -> Arc<Hub> {
    Hub::sourced(Vec::new(), over(fake), rt.clone(), store.clone())
}

fn chain_unit(item: &Subject, words: &[(&str, &str)]) -> Unit {
    Unit {
        product: DataProduct::Chains,
        class: InstrumentClass::Option,
        asked: Some(item.clone()),
        from: None,
        to: None,
        limit: None,
        words: words
            .iter()
            .map(|(w, v)| ((*w).to_string(), (*v).to_string()))
            .collect(),
        refresh: false,
    }
}

/// The chain's vendor pull: its only non-local one.
fn the_pull(store: &Store) -> store::PullRow {
    let mut pulls: Vec<_> = store
        .pull_rows()
        .expect("the log")
        .into_iter()
        .filter(|row| row.product == "chains" && row.ask["local"] != true)
        .collect();
    assert_eq!(pulls.len(), 1, "{pulls:?}");
    pulls.remove(0)
}

fn methods(pull: &store::PullRow) -> Vec<&str> {
    pull.request
        .as_array()
        .expect("calls")
        .iter()
        .map(|call| call["method"].as_str().expect("a method"))
        .collect()
}

fn stamped_at(body: &Value) -> i64 {
    serde_json::from_value::<jiff::Timestamp>(body["ts"].clone())
        .expect("a stamp")
        .as_second()
}

/// `live` re-read from `ask`'s stored body at the instant `at`, as a rebuild
/// reads it.
fn replayed(store: &Store, ask: &Unit, at: i64, live: &Value) -> Value {
    let mut replay = raw::parse(
        taji_ibkr::provider(),
        CHAINS_FORMAT,
        &[Bytes::from(the_pull(store).body.expect("a body"))],
        ask,
        at,
    )
    .expect("the parse");
    replay["source"] = live["source"].clone();
    replay["fetched_at_utc"] = live["fetched_at_utc"].clone();
    replay
}

fn policy() -> taji_brokerage::Policy {
    taji_brokerage::Policy {
        provider: Some(taji_ibkr::provider()),
        ..alpaca()
    }
}

/// The pull: `format`, a body as long as `body_len`, one `request` entry per
/// call in order, no account anywhere; the replay of that body is the live answer.
#[tokio::test(flavor = "multi_thread")]
async fn a_chain_pull_keeps_every_call_and_no_account() {
    let (_tmp, store) = a_store();
    let fake = aapl_fake(expiry_in(14), &[195.0, 200.0, 205.0]);
    let hub = seated(&tokio::runtime::Handle::current(), &store, fake);
    let ask = chain_unit(&aapl(), &[("strikes", "3"), ("right", "call")]);
    let live = hub
        .serve_product(taji_ibkr::provider(), &ask, &store)
        .await
        .expect("a chain");
    let pull = the_pull(&store);
    assert_eq!(pull.format.as_deref(), Some(CHAINS_FORMAT));
    assert_eq!(pull.status, "ok");
    let body = pull.body.as_deref().expect("a body");
    assert_eq!(pull.body_len, Some(i64::try_from(body.len()).unwrap()));
    assert_eq!(
        methods(&pull),
        [
            "reqContractDetails",
            "reqSecDefOptParams",
            "reqMktData",
            "reqContractDetails",
            "reqMktData",
            "reqMktData",
            "reqMktData",
            "calculateImpliedVolatility",
            "calculateImpliedVolatility",
            "calculateImpliedVolatility",
        ]
    );
    let (text, request) = (
        String::from_utf8(body.to_vec()).expect("text"),
        pull.request.to_string(),
    );
    for secret in [ACCOUNT, "account"] {
        assert!(
            !text.contains(secret) && !request.contains(secret),
            "{secret}"
        );
    }
    assert!(
        text.rfind("{\"chain_read\"").is_some(),
        "the trailer is last"
    );
    let rows = live["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 3, "{live}");
    assert!(rows.iter().all(|row| row["bid"].is_string()), "{live}");
    assert!(
        rows.iter().all(|row| row["iv"].is_string()),
        "computed: {live}"
    );
    assert_eq!(replayed(&store, &ask, stamped_at(&live), &live), live);
}

/// SPX's chain on `expiry`, one 5800 call quoted, its second root `SPXW` not
/// listed.
fn spx_fake(expiry: jiff::civil::Date) -> Arc<FakeTws> {
    let fake = FakeTws::default();
    let mut index = ContractDetails::default();
    index.contract.contract_id = 100_002;
    fake.details(vec![index]);
    *fake.chains.lock().unwrap() = vec![ChainRow {
        trading_class: "SPX".into(),
        multiplier: "100".into(),
        exchange: "SMART".into(),
        expirations: vec![expiry.strftime("%Y%m%d").to_string()],
        strikes: vec![5800.0],
    }];
    fake.snapshots.lock().unwrap().push((
        100_002,
        Snapshot {
            ticks: vec![4],
            last: Some(5800.0),
            ..Snapshot::default()
        },
    ));
    *fake.snapshot.lock().unwrap() = Some(quoted());
    fake.option_details.lock().unwrap().push((
        format!("SPX {} C", expiry.strftime("%Y%m%d")),
        calls("SPX", expiry, &[5800.0], 200),
    ));
    Arc::new(fake)
}

/// NQZ99 on CME and the one class listed on it.
fn nq_fake() -> Arc<FakeTws> {
    let fake = FakeTws::default();
    let mut contract = taji_ibkr::contract::contract_of(
        &Subject::of_row(InstrumentClass::Future, "NQZ99").expect("a future"),
        taji_brokerage::EquitySession::Regular,
    )
    .expect("a contract");
    contract.local_symbol = "NQZ99".into();
    contract.exchange = "CME".into();
    contract.contract_id = 100_003;
    fake.details(vec![ContractDetails {
        contract,
        contract_month: Some("209912".parse().unwrap()),
        real_expiration_date: Some("20991217".parse().unwrap()),
        ..ContractDetails::default()
    }]);
    *fake.chains.lock().unwrap() = vec![ChainRow {
        trading_class: "NQ".into(),
        multiplier: "20".into(),
        exchange: "CME".into(),
        expirations: vec!["20991218".into()],
        strikes: vec![30750.0, 30500.0],
    }];
    Arc::new(fake)
}

/// One chain read: what the Gateway holds, the ask, what its pull's calls and
/// its answer are held to, and the instant a replay reads it at.
struct Case {
    name: &'static str,
    fake: Arc<FakeTws>,
    ask: Unit,
    holds: fn(&[&str], &Value),
    at: fn(&Value) -> i64,
}

/// The replay of each chain's one body is the live answer: a listing
/// (`strikes=0`), the underlying and the class row only; two roots of which IB
/// does not list one, its warning in the trailer; a refusal on the first
/// snapshot, which ends the snapshots, the rest listings, its code a warning;
/// and a future option's, its listing and the classes IB lists on it.
#[tokio::test(flavor = "multi_thread")]
async fn every_chain_answer_replays() {
    let refusing = aapl_fake(expiry_in(14), &[195.0, 200.0, 205.0]);
    *refusing.snapshot.lock().unwrap() = Some(Snapshot {
        refused: Some(354),
        ..Snapshot::default()
    });
    let spx: Subject = "index:SPX".parse().expect("an item");
    for case in [
        Case {
            name: "a listing",
            fake: aapl_fake(expiry_in(14), &[195.0, 200.0]),
            ask: chain_unit(&aapl(), &[("strikes", "0")]),
            holds: |methods, live| {
                assert_eq!(methods, ["reqContractDetails", "reqSecDefOptParams"]);
                assert_eq!(live["expiries"].as_array().map(Vec::len), Some(1), "{live}");
                assert_eq!(live["rows"], json!([]));
            },
            at: stamped_at,
        },
        Case {
            name: "an unlisted root",
            fake: spx_fake(expiry_in(14)),
            ask: chain_unit(&spx, &[("strikes", "1"), ("right", "call")]),
            holds: |_, live| {
                let warnings = live["warnings"].as_array().expect("warnings");
                assert!(
                    warnings
                        .iter()
                        .any(|w| w.as_str().is_some_and(|w| w.starts_with("ibkr SPXW: "))),
                    "{live}"
                );
                assert_eq!(live["rows"].as_array().map(Vec::len), Some(1), "{live}");
            },
            at: stamped_at,
        },
        Case {
            name: "a refused snapshot",
            fake: refusing,
            ask: chain_unit(&aapl(), &[("strikes", "3"), ("right", "call")]),
            holds: |methods, live| {
                assert_eq!(
                    methods.iter().filter(|m| **m == "reqMktData").count(),
                    2,
                    "the underlying's and the first contract's"
                );
                assert_eq!(live["rows"].as_array().map(Vec::len), Some(3), "{live}");
                assert!(
                    live["warnings"]
                        .to_string()
                        .contains("refused snapshots with 354"),
                    "{live}"
                );
            },
            at: stamped_at,
        },
        Case {
            name: "a future's options",
            fake: nq_fake(),
            ask: Unit {
                class: InstrumentClass::FutureOption,
                asked: Some("future:NQZ99".parse().expect("an item")),
                ..chain_unit(&aapl(), &[])
            },
            holds: |methods, live| {
                assert_eq!(methods, ["reqContractDetails", "reqSecDefOptParams"]);
                assert_eq!(live["conid"], json!(100_003), "{live}");
                assert_eq!(
                    live["rows"][0]["strikes"],
                    json!([30500.0, 30750.0]),
                    "{live}"
                );
            },
            at: |_| 0,
        },
    ] {
        eprintln!("case: {}", case.name);
        let (_tmp, store) = a_store();
        let hub = seated(&tokio::runtime::Handle::current(), &store, case.fake);
        let live = hub
            .serve_product(taji_ibkr::provider(), &case.ask, &store)
            .await
            .expect("a chain");
        (case.holds)(&methods(&the_pull(&store)), &live);
        let at = (case.at)(&live);
        assert_eq!(
            replayed(&store, &case.ask, at, &live),
            live,
            "{}",
            case.name
        );
    }
}

/// The 200 ms pause between snapshot batches: the stamp and every held row's
/// `knowable_us` are past the instant before it, and a body that does not state
/// the answer's instant is refused, never stamped.
#[tokio::test(flavor = "multi_thread")]
async fn a_chain_is_not_knowable_before_it_answered() {
    let (_tmp, store) = a_store();
    let fake = aapl_fake(expiry_in(14), &[195.0, 200.0, 205.0]);
    let hub = Hub::sourced(
        vec![(taji_ibkr::provider(), FakeStream::new())],
        over(fake),
        tokio::runtime::Handle::current(),
        store.clone(),
    );
    let asked = taji_types::clock::now().as_microsecond();
    hub.fetch_cut(
        &products::chain_ask(&aapl(), "strikes=3&right=call"),
        &policy(),
    )
    .await
    .expect("a read");
    store.settled().expect("landed");
    let answered = asked + 200_000;
    let stamp = {
        let body = String::from_utf8(the_pull(&store).body.expect("a body")).expect("text");
        let told: Value =
            serde_json::from_str(&body[body.rfind("{\"chain_read\"").expect("a trailer")..])
                .expect("json");
        told["chain_read"]["answered_us"].as_i64().expect("a stamp")
    };
    assert!(stamp >= answered, "{stamp} before {answered}");
    let day = jiff::Timestamp::from_microsecond(stamp)
        .expect("a time")
        .in_tz("America/New_York")
        .expect("New York")
        .date()
        .to_string();
    let held = store::read_chain(
        &store.root,
        &store::chain_id(&aapl(), taji_ibkr::provider()),
        &day,
        i64::MIN,
        i64::MAX,
        i64::MAX,
    )
    .expect("the day");
    assert_eq!(held.len(), 3);
    for row in &held {
        assert!(
            row.0 >= answered && row.1 >= answered,
            "{} {}",
            row.0,
            row.1
        );
        assert_eq!(row.0, stamp);
    }
    let refused = raw::parse(
        taji_ibkr::provider(),
        CHAINS_FORMAT,
        &[Bytes::from_static(b"{\"trading_class\":\"AAPL\"}")],
        &chain_unit(&aapl(), &[]),
        asked / 1_000_000,
    );
    assert!(refused.is_err(), "{refused:?}");
    let none = raw::parse(
        taji_ibkr::provider(),
        CHAINS_FORMAT,
        &[],
        &chain_unit(&aapl(), &[]),
        0,
    );
    assert!(none.is_err(), "{none:?}");
}

fn read_held(store: &Store, day: &str) -> Vec<String> {
    store::read_chain(
        &store.root,
        &store::chain_id(&aapl(), taji_ibkr::provider()),
        day,
        i64::MIN,
        i64::MAX,
        i64::MAX,
    )
    .expect("the day")
    .iter()
    .map(|row| format!("{row:?}"))
    .collect()
}

/// What the store alone answers: the Gateway would panic.
fn from_the_store(ask: &Unit, store: &Store, now: i64) -> Value {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    rt.block_on(serve_read(
        ask,
        taji_ibkr::provider(),
        store,
        now,
        |_| -> Ready<Result<Value, TradingError>> { panic!("a Gateway call: {ask:?}") },
    ))
    .expect("held")
}

/// The first life of the rebuild test: a whole read off the Gateway, then what
/// the store answers and holds, to `TAJI_STORE_CRASH_READ`.
#[test]
#[ignore = "a rebuild test's first life"]
fn chain_child() {
    let Ok(root) = std::env::var("TAJI_STORE_CRASH_ROOT") else {
        return;
    };
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let store = Store::new(root.into());
    let hub = Hub::sourced(
        vec![(taji_ibkr::provider(), FakeStream::new())],
        over(aapl_fake(expiry_in(14), &[195.0, 200.0, 205.0])),
        rt.handle().clone(),
        store.clone(),
    );
    rt.block_on(hub.fetch_cut(
        &products::chain_ask(&aapl(), "strikes=3&right=call"),
        &policy(),
    ))
    .expect("a read");
    store.settled().expect("landed");
    let at = the_pull(&store).done_utc.expect("landed");
    let ask = chain_unit(&aapl(), &[("strikes", "3"), ("right", "call")]);
    let answer = from_the_store(&ask, &store, at);
    let day = jiff::Timestamp::from_second(stamped_at(&answer))
        .expect("a stamp")
        .in_tz("America/New_York")
        .expect("New York")
        .date()
        .to_string();
    let held = read_held(&store, &day);
    std::fs::write(
        std::env::var("TAJI_STORE_CRASH_READ").expect("where"),
        json!({"at": at, "day": day, "answer": answer, "held": held}).to_string(),
    )
    .expect("written");
}

/// With `catalog.db` and `taji.duckdb` gone a Gateway that panics answers the
/// JSON it answered byte for byte, the held rows carry the figures they carried,
/// and every pull opens clean.
#[test]
fn a_rebuild_answers_the_chain_from_the_log() {
    let tmp = tempfile::tempdir().expect("a root");
    let root = tmp.path().join("store");
    let read = tmp.path().join("read");
    let first = std::process::Command::new(std::env::current_exe().expect("this test"))
        .args([
            "--exact",
            "hub::tests::ibkr::chain_tests::chain_child",
            "--ignored",
        ])
        .env("TAJI_STORE_CRASH_ROOT", &root)
        .env("TAJI_STORE_CRASH_READ", &read)
        .output()
        .expect("the child");
    assert!(first.status.success(), "{first:?}");
    for file in ["catalog.db", "taji.duckdb"] {
        for suffix in ["", "-wal", "-shm", ".wal"] {
            let _ = std::fs::remove_file(root.join(format!("{file}{suffix}")));
        }
    }
    let before: Value =
        serde_json::from_str(&std::fs::read_to_string(&read).expect("the first life's"))
            .expect("json");
    let store = Store::new(root);
    let ask = chain_unit(&aapl(), &[("strikes", "3"), ("right", "call")]);
    let again = from_the_store(&ask, &store, before["at"].as_i64().unwrap());
    assert_eq!(before["answer"].to_string(), again.to_string());
    assert_eq!(again["rows"].as_array().map(Vec::len), Some(3), "{again}");
    let was: Vec<String> = serde_json::from_value(before["held"].clone()).expect("rows");
    assert_eq!(was.len(), 3, "{before}");
    assert_eq!(read_held(&store, before["day"].as_str().unwrap()), was);
    store.settled().expect("open");
    let c = rusqlite::Connection::open(store.root.join("catalog.db")).expect("the catalog");
    let mut errors = c
        .prepare("SELECT error FROM applied ORDER BY pull_id")
        .expect("a query");
    let errors: Vec<Option<String>> = errors
        .query_map([], |r| r.get(0))
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("errors");
    assert_eq!(errors.len(), 2, "the Gateway's pull and the held chain's");
    assert!(errors.iter().all(Option::is_none), "{errors:?}");
}
