//! Yahoo's chain read keeps every call's answer, the worker's JSON, and an open
//! replays it with no worker call. `yahoo.py`'s `chain`, `expiries` and `info`
//! are a fake worker's: no yfinance call, no network, no Python.

use std::sync::Arc;

use bytes::Bytes;
use serde_json::{Value, json};
use taji_brokerage::{DataProduct, InstrumentClass, Policy, Subject};

use crate::hub::Hub;
use crate::hub::products::{self, Unit};
use crate::hub::raw;
use crate::hub::store::{self, Store};
use crate::hub::tests::rebuilt::{Chain, Seat};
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

/// Two expiries of a call and a put, then their listing.
pub(crate) fn chain() -> Chain {
    Chain {
        seat: |rt, store| Seat::over(rt.block_on(seated(store)), ()),
        reads: vec![
            (chain_unit("AAPL", &[]), 4, 2),
            (chain_unit("AAPL", &[("strikes", "0")]), 0, 2),
        ],
        dumped: false,
    }
}
