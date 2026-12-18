//! Yahoo's chain read keeps every call's answer, the worker's JSON, and an open
//! replays it with no worker call. `yahoo.py`'s `chain`, `expiries` and `info`
//! are a fake worker's: no yfinance call, no network, no Python.

use std::future::Ready;
use std::sync::Arc;

use bytes::Bytes;
use serde_json::{Value, json};
use taji_brokerage::{DataProduct, InstrumentClass, Policy, Subject};

use crate::error::TradingError;
use crate::hub::Hub;
use crate::hub::products::{self, Unit, serve_read};
use crate::hub::raw;
use crate::hub::store::{self, Store};
use crate::hub::tests::store as a_store;

const FORMAT: &str = taji_yahoo::CHAINS_FORMAT;

/// Two expiries of a call and a put, and a spot; `EMPTY` lists nothing and
/// `ZZZZ` is no symbol.
fn answer(name: &str, args: &[Value]) -> Value {
    let soon = |days: i64| {
        taji_types::clock::now()
            .to_zoned_datetime(jiff::tz::TimeZone::system())
            .date()
            + jiff::Span::new().days(days)
    };
    let expiries = |symbol: &str| -> Vec<String> {
        if ["EMPTY", "ZZZZ"].contains(&symbol) {
            Vec::new()
        } else {
            vec![soon(14).to_string(), soon(21).to_string()]
        }
    };
    match name {
        "info" => (args[0].as_array().expect("symbols").iter())
            .map(|s| {
                let zone = (s.as_str() != Some("ZZZZ")).then_some("America/New_York");
                json!({"symbol": s, "float_shares": 15_000_000_000.0, "quote_type": "EQUITY",
                    "time_zone": zone})
            })
            .collect(),
        "expiries" => json!(expiries(args[0].as_str().expect("a symbol"))),
        "chain" => {
            let symbol = args[0].as_str().expect("a symbol");
            if ["EMPTY", "ZZZZ"].contains(&symbol) {
                return json!({"expiries": [], "spot": null, "rows": []});
            }
            let rows: Vec<Value> = [14, 21]
                .into_iter()
                .flat_map(|days| ['C', 'P'].map(|right| (days, right)))
                .map(|(days, right)| {
                    let contract = format!(
                        "{symbol}{}{right}{:08}",
                        soon(days).strftime("%y%m%d"),
                        270_000
                    );
                    json!({"contract": contract, "last_trade": 1_730_000_000, "last": 2.1,
                        "bid": 2.0, "ask": 2.2, "volume": 10, "open_interest": 62, "iv": 0.3})
                })
                .collect();
            json!({"expiries": expiries(symbol), "spot": 270.5, "rows": rows})
        }
        other => panic!("yahoo.{other} is not stubbed"),
    }
}

async fn seated(store: &Store) -> Arc<Hub> {
    let client = crate::hub::tests::yahoo_answering(answer);
    crate::hub::tests::yahoo_hub(client, tokio::runtime::Handle::current(), store.clone())
}

fn item(symbol: &str) -> Subject {
    format!("equity:{symbol}").parse().expect("an item")
}

fn chain_unit(symbol: &str, words: &[(&str, &str)]) -> Unit {
    Unit {
        product: DataProduct::Chains,
        class: InstrumentClass::Option,
        asked: Some(item(symbol)),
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

fn yahoo() -> Policy {
    Policy {
        provider: Some(taji_yahoo::provider()),
        ..Policy::default()
    }
}

/// The chain pulls of the vendor, oldest first.
fn pulls(store: &Store) -> Vec<store::PullRow> {
    store
        .pull_rows()
        .expect("the log")
        .into_iter()
        .filter(|row| row.product == "chains" && row.ask["local"] != true)
        .collect()
}

fn stamped_at(body: &Value) -> i64 {
    serde_json::from_value::<jiff::Timestamp>(body["ts"].clone())
        .expect("a stamp")
        .as_microsecond()
}

/// The body of `pull` replayed as the hub opens it, `live`'s own fields restored.
fn replayed(pull: &store::PullRow, ask: &Unit, live: &Value) -> Value {
    let mut replay = raw::parse(
        taji_yahoo::provider(),
        FORMAT,
        &[Bytes::from(pull.body.clone().expect("a body"))],
        ask,
        pull.done_utc.expect("landed"),
    )
    .expect("the parse");
    replay["source"] = live["source"].clone();
    replay["fetched_at_utc"] = live["fetched_at_utc"].clone();
    replay
}

/// Each pull: `format`, a body as long as `body_len`, a document per call and the
/// hub's own after them, one `request` entry per call, no secret anywhere; and
/// the body parses to the answer the read gave.
#[tokio::test(flavor = "multi_thread")]
async fn a_chain_pull_keeps_every_call_and_no_key() {
    let (_tmp, store) = a_store();
    let hub = seated(&store).await;
    let asks = [
        (chain_unit("AAPL", &[]), vec!["chain"]),
        (chain_unit("AAPL", &[("strikes", "0")]), vec!["expiries"]),
        (chain_unit("EMPTY", &[]), vec!["chain", "info"]),
        (
            chain_unit("EMPTY", &[("strikes", "0")]),
            vec!["expiries", "info"],
        ),
    ];
    for (ask, calls) in &asks {
        let live = hub
            .serve_product(taji_yahoo::provider(), ask, &store)
            .await
            .unwrap_or_else(|e| panic!("{ask:?}: {e}"));
        let pull = pulls(&store).pop().expect("the pull");
        assert_eq!(pull.format.as_deref(), Some(FORMAT), "{ask:?}");
        // A listing holds no row.
        assert!(["ok", "empty"].contains(&pull.status.as_str()), "{ask:?}");
        let body = pull.body.as_deref().expect("a body");
        assert_eq!(pull.body_len, Some(i64::try_from(body.len()).unwrap()));
        let documents: Vec<Value> = serde_json::Deserializer::from_slice(body)
            .into_iter::<Value>()
            .collect::<Result<_, _>>()
            .expect("json");
        assert_eq!(
            documents.len(),
            calls.len() + 1,
            "{ask:?}: a document a call"
        );
        assert!(documents.last().unwrap()["chain_read"]["answered_us"].is_i64());
        let urls: Vec<&str> = pull
            .request
            .as_array()
            .expect("calls")
            .iter()
            .map(|call| call["url"].as_str().expect("a url"))
            .collect();
        assert_eq!(&urls, calls, "{ask:?}");
        let text = format!("{} {}", pull.request, String::from_utf8_lossy(body)).to_lowercase();
        for secret in ["authorization", "cookie", "crumb", "token", "key", "apikey"] {
            assert!(!text.contains(secret), "{secret} in {text}");
        }
        assert_eq!(replayed(&pull, ask, &live), live, "{ask:?}");
    }
    assert_eq!(pulls(&store).len(), asks.len());
}

/// A slow vendor: the stamp and every held row's `knowable_us` are past the
/// answer's arrival and equal the body's own instant, whatever instant the parse is
/// asked at; a body that does not state the instant is refused, never stamped.
#[tokio::test(flavor = "multi_thread")]
async fn a_chain_is_not_knowable_before_it_answered() {
    let (_tmp, store) = a_store();
    // SLOW's chain answers once released, `answered` the instant it was; a
    // later call finds the release gone and answers at once.
    let (entered, entry) = std::sync::mpsc::channel::<()>();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let (entered, released) = (
        std::sync::Mutex::new(entered),
        std::sync::Mutex::new(released),
    );
    let client = crate::hub::tests::yahoo_answering(move |name, args| {
        if name == "chain" && args[0] == "SLOW" {
            let _ = entered.lock().unwrap().send(());
            let _ = (released.lock().unwrap()).recv_timeout(crate::hub::fake::HANG);
        }
        answer(name, args)
    });
    let hub =
        crate::hub::tests::yahoo_hub(client, tokio::runtime::Handle::current(), store.clone());
    let opener = std::thread::spawn(move || {
        entry
            .recv_timeout(crate::hub::fake::HANG)
            .expect("the chain asked");
        let at = taji_types::clock::now().as_microsecond();
        release.send(()).expect("the chain waits");
        at
    });
    let live = hub
        .fetch_cut(&products::chain_ask(&item("SLOW"), ""), &yahoo())
        .await
        .expect("a read");
    store.settled().expect("landed");
    let answered = opener.join().expect("the opener");
    let pull = pulls(&store).pop().expect("the pull");
    let told: Value = serde_json::Deserializer::from_slice(pull.body.as_deref().unwrap())
        .into_iter::<Value>()
        .last()
        .expect("a document")
        .expect("json");
    let told = told["chain_read"]["answered_us"]
        .as_i64()
        .expect("an instant");
    assert!(told >= answered, "{told} before {answered}");
    let ask = chain_unit("SLOW", &[]);
    for at in [0, pull.done_utc.expect("landed"), i64::from(i32::MAX)] {
        let body = raw::parse(
            taji_yahoo::provider(),
            FORMAT,
            &[Bytes::from(pull.body.clone().unwrap())],
            &ask,
            at,
        )
        .expect("the parse");
        assert_eq!(stamped_at(&body), told);
    }
    let day = jiff::Timestamp::from_microsecond(told)
        .expect("a time")
        .in_tz("America/New_York")
        .expect("New York")
        .date()
        .to_string();
    let held = store::read_chain(
        &store.root,
        &store::chain_id(&item("SLOW"), taji_yahoo::provider()),
        &day,
        i64::MIN,
        i64::MAX,
        i64::MAX,
    )
    .expect("the day");
    assert_eq!(held.len(), 4, "{live:?}");
    for (ts, knowable, ..) in &held {
        assert!(*ts >= answered && *knowable >= answered, "{ts} {knowable}");
        assert_eq!((*ts, *knowable), (told, told));
    }
    let bare = br#"{"request":[{"url":"chain"}],"answer":{"expiries":[],"spot":null,"rows":[]}}"#;
    let refused = raw::parse(
        taji_yahoo::provider(),
        FORMAT,
        &[Bytes::from_static(bare)],
        &ask,
        pull.done_utc.expect("landed"),
    );
    assert!(refused.is_err(), "{refused:?}");
}

/// What the store alone answers: the vendor would panic.
fn from_the_store(ask: &Unit, store: &Store, now: i64) -> Value {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    rt.block_on(serve_read(
        ask,
        taji_yahoo::provider(),
        store,
        now,
        |_| -> Ready<Result<Value, TradingError>> { panic!("a vendor call: {ask:?}") },
    ))
    .expect("held")
}

fn read_held(store: &Store, day: &str) -> Vec<String> {
    store::read_chain(
        &store.root,
        &store::chain_id(&item("AAPL"), taji_yahoo::provider()),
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

/// The first life of [`a_rebuild_answers_the_chain_from_the_log`]: a chain and a
/// listing off the vendor, then what the store answers and holds of them, to
/// `TAJI_STORE_CRASH_READ`.
#[test]
#[ignore = "a rebuild test's first life"]
fn chain_child() {
    let Ok(root) = std::env::var("TAJI_STORE_CRASH_ROOT") else {
        return;
    };
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let store = Store::new(root.into());
    let hub = rt.block_on(seated(&store));
    for words in ["", "strikes=0"] {
        rt.block_on(hub.fetch_cut(&products::chain_ask(&item("AAPL"), words), &yahoo()))
            .expect("a read");
        store.settled().expect("landed");
    }
    let asks = [
        chain_unit("AAPL", &[]),
        chain_unit("AAPL", &[("strikes", "0")]),
    ];
    let (read, ats): (Vec<Value>, Vec<i64>) = asks
        .iter()
        .zip(pulls(&store))
        .map(|(ask, pull)| {
            let at = pull.done_utc.expect("landed");
            (from_the_store(ask, &store, at), at)
        })
        .unzip();
    let day = jiff::Timestamp::from_microsecond(stamped_at(&read[0]))
        .expect("a stamp")
        .in_tz("America/New_York")
        .expect("New York")
        .date()
        .to_string();
    let held = read_held(&store, &day);
    std::fs::write(
        std::env::var("TAJI_STORE_CRASH_READ").expect("where"),
        json!({"ats": ats, "day": day, "read": read, "held": held}).to_string(),
    )
    .expect("written");
}

/// With `catalog.db` and `taji.duckdb` gone a vendor that panics answers the JSON it
/// answered byte for byte, the held rows carry the figures they carried, and every
/// pull opens clean.
#[test]
fn a_rebuild_answers_the_chain_from_the_log() {
    let tmp = tempfile::tempdir().expect("a root");
    let root = tmp.path().join("store");
    let read = tmp.path().join("read");
    let first = std::process::Command::new(std::env::current_exe().expect("this test"))
        .args([
            "--exact",
            "hub::tests::raw_yahoo_chains::chain_child",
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
    let asks = [
        chain_unit("AAPL", &[]),
        chain_unit("AAPL", &[("strikes", "0")]),
    ];
    for (i, ask) in asks.iter().enumerate() {
        let again = from_the_store(ask, &store, before["ats"][i].as_i64().unwrap());
        assert_eq!(before["read"][i].to_string(), again.to_string());
    }
    assert_eq!(before["read"][0]["rows"].as_array().map(Vec::len), Some(4));
    assert_eq!(before["read"][1]["rows"].as_array().map(Vec::len), Some(0));
    assert_eq!(
        before["read"][1]["expiries"].as_array().map(Vec::len),
        Some(2)
    );
    let was: Vec<String> = serde_json::from_value(before["held"].clone()).expect("rows");
    assert_eq!(was.len(), 4, "{before}");
    assert!(was.iter().all(|row| row.contains("delta: Some")), "{was:?}");
    assert_eq!(read_held(&store, before["day"].as_str().unwrap()), was);
    store.settled().expect("open");
    let logged = store.pull_rows().expect("the log").len();
    let c = rusqlite::Connection::open(store.root.join("catalog.db")).expect("the catalog");
    let mut errors = c
        .prepare("SELECT error FROM applied ORDER BY pull_id")
        .expect("a query");
    let errors: Vec<Option<String>> = errors
        .query_map([], |r| r.get(0))
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("errors");
    assert_eq!(errors.len(), logged, "a pull each");
    assert!(logged >= 3, "two vendor pulls and the held chain's");
    assert!(errors.iter().all(Option::is_none), "{errors:?}");
}
