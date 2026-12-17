//! Schwab's chain read keeps its one call's answer and an open replays it.

use std::future::Ready;
use std::sync::Arc;

use bytes::Bytes;
use serde_json::{Value, json};
use taji_brokerage::{DataProduct, InstrumentClass, Policy, Subject};
use taji_schwab::market::{self, CHAINS_FORMAT};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::error::TradingError;
use crate::hub::Hub;
use crate::hub::plugin::Source;
use crate::hub::products::{self, Unit, serve_read};
use crate::hub::raw;
use crate::hub::store::{self, Store};
use crate::hub::tests::{FakeStream, store as a_store};

const SECRETS: [&str; 6] = [
    "test-access",
    "test-key",
    "test-secret",
    "test-refresh",
    "Bearer",
    "Authorization",
];

fn schwab() -> Policy {
    Policy {
        provider: Some(taji_schwab::provider()),
        ..Policy::default()
    }
}

/// `AAPL  <expiry>[CP]<strike>`, an expiry `days` on from `now`.
fn occ(now: i64, days: i64, right: char, strike: u32) -> String {
    let expiry = jiff::Timestamp::from_second(now + days * 86_400)
        .expect("a time")
        .in_tz("America/New_York")
        .expect("New York")
        .date();
    format!(
        "AAPL  {}{right}{:08}",
        expiry.strftime("%y%m%d"),
        strike * 1000
    )
}

fn chain_body(now: i64, bid: f64) -> Value {
    let contract = |right: char| {
        let symbol = occ(now, 14, right, 270);
        json!([{"symbol": symbol, "bid": bid, "ask": bid + 0.2, "last": bid + 0.1,
            "totalVolume": 5, "openInterest": 62, "volatility": 30.0, "delta": 0.5,
            "multiplier": 100, "quoteTimeInLong": now * 1000}])
    };
    json!({"underlyingPrice": 270.5,
        "callExpDateMap": {"e": {"270.0": contract('C')}},
        "putExpDateMap": {"e": {"270.0": contract('P')}}})
}

fn expirations_body(now: i64) -> Value {
    let day = occ(now, 14, 'C', 270);
    let date = format!("20{}-{}-{}", &day[6..8], &day[8..10], &day[10..12]);
    json!({"expirationList": [{"expirationDate": date, "optionRoots": "AAPL",
        "settlementType": "P", "expirationType": "S"}]})
}

/// A Schwab on loopback behind the token: the chain and its expirations, the
/// chain answering after `delay`.
async fn vendor(now: i64, delay: std::time::Duration) -> MockServer {
    let server = MockServer::start().await;
    let get = |at: &str| {
        Mock::given(method("GET"))
            .and(path(at.to_string()))
            .and(header("Authorization", "Bearer test-access"))
    };
    get("/marketdata/v1/chains")
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(chain_body(now, 1.0))
                .set_delay(delay),
        )
        .mount(&server)
        .await;
    get("/marketdata/v1/expirationchain")
        .respond_with(ResponseTemplate::new(200).set_body_json(expirations_body(now)))
        .mount(&server)
        .await;
    server
}

/// The built-in sources, Schwab's reads off the fake vendor at `base`.
fn over(base: &str) -> Vec<Arc<dyn Source>> {
    let client = taji_schwab::fake::loopback(base);
    taji_schwab::fake::over(crate::hub::Vendors::builtin().seat().0, client)
}

fn aapl() -> Subject {
    "equity:AAPL".parse().expect("an item")
}

fn chain_unit(words: &[(&str, &str)]) -> Unit {
    Unit {
        product: DataProduct::Chains,
        class: InstrumentClass::Option,
        asked: Some(aapl()),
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

/// `strikes=0`: the expiries only.
fn listing_unit() -> Unit {
    chain_unit(&[("strikes", "0")])
}

/// The chain's vendor pulls, oldest first: not the held chain's local one.
fn the_pulls(store: &Store) -> Vec<store::PullRow> {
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

/// Each pull: `format`, a body as long as `body_len`, one `request` entry for the
/// one call, no sign-in anywhere.
#[tokio::test(flavor = "multi_thread")]
async fn a_chain_pull_keeps_its_call_and_no_token() {
    let now = taji_types::clock::now().as_second();
    let server = vendor(now, std::time::Duration::ZERO).await;
    let (_tmp, store) = a_store();
    let hub = Hub::sourced(
        Vec::new(),
        over(&server.uri()),
        tokio::runtime::Handle::current(),
        store.clone(),
    );
    for ask in [chain_unit(&[]), listing_unit()] {
        hub.serve_product(taji_schwab::provider(), &ask, &store)
            .await
            .expect("a chain");
    }
    let pulls = the_pulls(&store);
    assert_eq!(pulls.len(), 2, "{pulls:?}");
    // A listing holds no rows, so its pull is `empty` and replays all the same.
    let wants = [("chains", "ok"), ("expirationchain", "empty")];
    for (pull, (at, status)) in pulls.iter().zip(wants) {
        assert_eq!(pull.format.as_deref(), Some(CHAINS_FORMAT));
        assert_eq!(pull.status, status);
        let body = pull.body.as_deref().expect("a body");
        assert_eq!(pull.body_len, Some(i64::try_from(body.len()).unwrap()));
        let [call] = pull.request.as_array().expect("calls").as_slice() else {
            panic!("one call: {}", pull.request)
        };
        assert_eq!(call["url"], format!("{}/marketdata/v1/{at}", server.uri()));
        let (text, request) = (
            String::from_utf8(body.to_vec()).expect("text"),
            pull.request.to_string(),
        );
        for secret in SECRETS {
            assert!(!text.contains(secret), "{secret} in {text}");
            assert!(!request.contains(secret), "{secret} in {request}");
        }
        let bodies = market::documents(&[Bytes::from(text)]).expect("json");
        assert_eq!(bodies.len(), 2, "the vendor's body, then chain_read");
        assert!(bodies[1]["chain_read"]["answered_us"].is_i64());
    }
    assert_eq!(pulls[0].request[0]["params"]["symbol"], "AAPL");
}

/// The replay of a pull's one body is the live answer, for both shapes.
#[tokio::test(flavor = "multi_thread")]
async fn a_replay_is_the_live_answer() {
    let now = taji_types::clock::now().as_second();
    let server = vendor(now, std::time::Duration::ZERO).await;
    let (_tmp, store) = a_store();
    let hub = Hub::sourced(
        Vec::new(),
        over(&server.uri()),
        tokio::runtime::Handle::current(),
        store.clone(),
    );
    let asks = [chain_unit(&[]), listing_unit()];
    let mut lives = Vec::new();
    for ask in &asks {
        lives.push(
            hub.serve_product(taji_schwab::provider(), ask, &store)
                .await
                .expect("a chain"),
        );
    }
    assert_eq!(lives[0]["rows"].as_array().map(Vec::len), Some(2));
    assert_eq!(lives[0]["spot"].to_string().trim_matches('"'), "270.5");
    assert_eq!(lives[1]["rows"], json!([]));
    assert_eq!(lives[1]["expiries"].as_array().map(Vec::len), Some(1));
    for ((ask, live), pull) in asks.iter().zip(&lives).zip(the_pulls(&store)) {
        let mut replay = raw::parse(
            taji_schwab::provider(),
            CHAINS_FORMAT,
            &[Bytes::from(pull.body.expect("a body"))],
            ask,
            now,
        )
        .expect("the parse");
        replay["source"] = live["source"].clone();
        replay["fetched_at_utc"] = live["fetched_at_utc"].clone();
        assert_eq!(&replay, live);
    }
}

/// A slow vendor: the stamp and the held row's `knowable_us` are past the answer's
/// arrival, and a body that does not state the instant is refused, never stamped.
#[tokio::test(flavor = "multi_thread")]
async fn a_chain_is_not_knowable_before_it_answered() {
    let now = taji_types::clock::now().as_second();
    let delay = std::time::Duration::from_millis(1_200);
    let server = vendor(now, delay).await;
    let (_tmp, store) = a_store();
    let hub = Hub::sourced(
        vec![(taji_schwab::provider(), FakeStream::new())],
        over(&server.uri()),
        tokio::runtime::Handle::current(),
        store.clone(),
    );
    let asked = taji_types::clock::now().as_microsecond();
    hub.fetch_cut(&products::chain_ask(&aapl(), ""), &schwab())
        .await
        .expect("a read");
    store.settled().expect("landed");
    let answered = asked + i64::try_from(delay.as_micros()).unwrap();
    let day = jiff::Timestamp::from_microsecond(answered)
        .expect("a time")
        .in_tz("America/New_York")
        .expect("New York")
        .date()
        .to_string();
    let held = store::read_chain(
        &store.root,
        &store::chain_id(&aapl(), taji_schwab::provider()),
        &day,
        i64::MIN,
        i64::MAX,
        i64::MAX,
    )
    .expect("the day");
    assert_eq!(held.len(), 2);
    for (ts, knowable, _) in &held {
        assert!(*ts >= answered, "{ts} before {answered}");
        assert!(*knowable >= answered, "{knowable} before {answered}");
    }
    let body = the_pulls(&store).remove(0).body.expect("a body");
    let stamped = stamped_at(
        &raw::parse(
            taji_schwab::provider(),
            CHAINS_FORMAT,
            &[Bytes::from(body)],
            &chain_unit(&[]),
            now,
        )
        .expect("the parse"),
    );
    assert!(stamped >= answered, "{stamped} before {answered}");
    for bare in [
        Bytes::from(chain_body(now, 1.0).to_string()),
        Bytes::from(
            json!({"expirationList": []}).to_string() + &json!({"chain_read": {}}).to_string(),
        ),
    ] {
        let refused = raw::parse(
            taji_schwab::provider(),
            CHAINS_FORMAT,
            &[bare],
            &chain_unit(&[]),
            now,
        );
        assert!(refused.is_err(), "{refused:?}");
    }
}

fn read_held(store: &Store, day: &str) -> Vec<String> {
    store::read_chain(
        &store.root,
        &store::chain_id(&aapl(), taji_schwab::provider()),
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

/// What the store alone answers: the vendor would panic.
fn from_the_store(ask: &Unit, store: &Store, now: i64) -> Value {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    rt.block_on(serve_read(
        ask,
        taji_schwab::provider(),
        store,
        now,
        |_| -> Ready<Result<Value, TradingError>> { panic!("a vendor call: {ask:?}") },
    ))
    .expect("held")
}

/// The first life of the rebuild test: a whole read off the vendor, then what the
/// store answers and holds, to `TAJI_STORE_CRASH_READ`.
#[test]
#[ignore = "a rebuild test's first life"]
fn chain_child() {
    let Ok(root) = std::env::var("TAJI_STORE_CRASH_ROOT") else {
        return;
    };
    let now = taji_types::clock::now().as_second();
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let server = rt.block_on(vendor(now, std::time::Duration::ZERO));
    let store = Store::new(root.into());
    let hub = Hub::sourced(
        vec![(taji_schwab::provider(), FakeStream::new())],
        over(&server.uri()),
        rt.handle().clone(),
        store.clone(),
    );
    for words in ["", "strikes=0"] {
        let get = products::chain_ask(&aapl(), words);
        rt.block_on(hub.fetch_cut(&get, &schwab())).expect("a read");
    }
    store.settled().expect("landed");
    let at = the_pulls(&store)
        .iter()
        .filter_map(|pull| pull.done_utc)
        .max()
        .expect("landed");
    let answers: Vec<Value> = [chain_unit(&[]), listing_unit()]
        .iter()
        .map(|ask| from_the_store(ask, &store, at))
        .collect();
    let day = jiff::Timestamp::from_microsecond(stamped_at(&answers[0]))
        .expect("a stamp")
        .in_tz("America/New_York")
        .expect("New York")
        .date()
        .to_string();
    let held = read_held(&store, &day);
    std::fs::write(
        std::env::var("TAJI_STORE_CRASH_READ").expect("where"),
        json!({"at": at, "day": day, "answers": answers, "held": held}).to_string(),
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
            "hub::tests::schwab::chain_tests::chain_child",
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
    let at = before["at"].as_i64().expect("its instant");
    let store = Store::new(root);
    let was = before["answers"].as_array().expect("its answers");
    for (was, ask) in was.iter().zip([chain_unit(&[]), listing_unit()]) {
        let again = from_the_store(&ask, &store, at);
        assert_eq!(was.to_string(), again.to_string(), "{ask:?}");
    }
    assert_eq!(
        was[0]["rows"].as_array().map(Vec::len),
        Some(2),
        "{}",
        was[0]
    );
    assert_eq!(
        was[1]["expiries"].as_array().map(Vec::len),
        Some(1),
        "{}",
        was[1]
    );
    let held: Vec<String> = serde_json::from_value(before["held"].clone()).expect("rows");
    assert_eq!(held.len(), 2, "{before}");
    assert!(
        held.iter().all(|row| row.contains("delta: Some")),
        "{held:?}"
    );
    assert_eq!(read_held(&store, before["day"].as_str().unwrap()), held);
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
    assert!(errors.len() >= 3, "two vendor pulls and the held chain's");
    assert!(errors.iter().all(Option::is_none), "{errors:?}");
}
