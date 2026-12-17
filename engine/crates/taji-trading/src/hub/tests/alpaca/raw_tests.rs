//! Alpaca's chain read keeps every call's answer and an open replays it.

use std::future::Ready;
use std::sync::Arc;

use bytes::Bytes;
use serde_json::{Value, json};
use taji_alpaca::reads::CHAINS_FORMAT;
use taji_brokerage::traits::LiveStream;
use taji_brokerage::{DataProduct, InstrumentClass, ProviderId, Subject};
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::error::TradingError;
use crate::hub::Hub;
use crate::hub::products::{self, Unit, serve_read};
use crate::hub::raw;
use crate::hub::store::{self, Store};
use crate::hub::tests::{FakeStream, alpaca, alpaca_over, store as a_store};

const KEY: &str = "PKCHAINKEY";
const SECRET: &str = "CHAINSECRET";

/// `AAPL<expiry>[CP]<strike>`, an expiry `days` on from `now`.
fn occ(now: i64, days: i64, right: char, strike: u32) -> String {
    let expiry = jiff::Timestamp::from_second(now + days * 86_400)
        .expect("a time")
        .in_tz("America/New_York")
        .expect("New York")
        .date();
    format!(
        "AAPL{}{right}{:08}",
        expiry.strftime("%y%m%d"),
        strike * 1000
    )
}

fn contract(symbol: &str) -> Value {
    json!({"symbol": symbol, "multiplier": "100", "style": "american", "ppind": true,
           "tradable": true, "open_interest": "62"})
}

/// A vendor on loopback behind the key: a spot, two pages of contracts, two of
/// snapshots, the second restating the call's quote.
async fn vendor(now: i64) -> MockServer {
    let server = MockServer::start().await;
    let (call, put) = (occ(now, 14, 'C', 270), occ(now, 14, 'P', 270));
    let get = |at: &str| {
        Mock::given(method("GET"))
            .and(path(at.to_string()))
            .and(header("APCA-API-KEY-ID", KEY))
    };
    let ok = |body: Value| ResponseTemplate::new(200).set_body_json(body);
    get("/v2/stocks/AAPL/snapshot")
        .respond_with(ok(json!({"latestTrade": {"p": 270.5}})))
        .mount(&server)
        .await;
    get("/v2/options/contracts")
        .and(query_param("page_token", "c2"))
        .respond_with(ok(
            json!({"option_contracts": [contract(&put)], "next_page_token": null}),
        ))
        .with_priority(1)
        .mount(&server)
        .await;
    get("/v2/options/contracts")
        .respond_with(ok(
            json!({"option_contracts": [contract(&call)], "next_page_token": "c2"}),
        ))
        .mount(&server)
        .await;
    let snapshots = "/v1beta1/options/snapshots/AAPL";
    get(snapshots)
        .and(query_param("page_token", "s2"))
        .respond_with(ok(json!({"snapshots": {
            &call: {"latestQuote": {"bp": 2.0, "ap": 2.2, "t": "2026-10-26T14:00:00Z"}},
            &put: {"latestQuote": {"bp": 3.0, "ap": 3.2, "t": "2026-10-26T14:00:00Z"},
                   "impliedVolatility": 0.3},
        }, "next_page_token": null})))
        .with_priority(1)
        .mount(&server)
        .await;
    get(snapshots)
        .respond_with(ok(json!({"snapshots": {
            &call: {"latestQuote": {"bp": 1.0, "ap": 1.2, "t": "2026-10-26T14:00:00Z"}},
        }, "next_page_token": "s2"})))
        .mount(&server)
        .await;
    server
}

/// A hub over `clients` and `store` on `runtime`, Alpaca's client on `base`.
fn seated(
    base: &str,
    clients: Vec<(ProviderId, Arc<dyn LiveStream>)>,
    runtime: tokio::runtime::Handle,
    store: Store,
) -> Arc<Hub> {
    let client = {
        let _inside = runtime.enter();
        taji_alpaca::AlpacaClient::new(
            taji_brokerage::egress::harness::fixed(
                "alpaca",
                &["key"],
                &[("key", KEY), ("secret", SECRET)],
            )
            .1,
            base,
            Arc::new(taji_alpaca::ratelimit::RateLimits::new()),
        )
        .with_data_url(base)
    };
    Hub::sourced(clients, alpaca_over(client), runtime, store)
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

fn stamped_at(body: &Value) -> i64 {
    serde_json::from_value::<jiff::Timestamp>(body["ts"].clone())
        .expect("a stamp")
        .as_second()
}

/// The pull: `format`, a body as long as `body_len`, one `request` entry per call
/// in order, no key anywhere.
#[tokio::test(flavor = "multi_thread")]
async fn a_chain_pull_keeps_every_call_and_no_key() {
    let now = taji_types::clock::now().as_second();
    let server = vendor(now).await;
    let (_tmp, store) = a_store();
    let hub = seated(
        &server.uri(),
        Vec::new(),
        tokio::runtime::Handle::current(),
        store.clone(),
    );
    hub.serve_product(taji_alpaca::provider(), &chain_unit(&[]), &store)
        .await
        .expect("a chain");
    let pull = the_pull(&store);
    assert_eq!(pull.format.as_deref(), Some(CHAINS_FORMAT));
    assert_eq!(pull.status, "ok");
    let body = pull.body.as_deref().expect("a body");
    assert_eq!(pull.body_len, Some(i64::try_from(body.len()).unwrap()));
    let urls: Vec<&str> = pull
        .request
        .as_array()
        .expect("calls")
        .iter()
        .map(|call| call["url"].as_str().expect("a url"))
        .collect();
    let base = server.uri();
    let want: Vec<String> = [
        "/v2/stocks/AAPL/snapshot",
        "/v2/options/contracts",
        "/v2/options/contracts",
        "/v1beta1/options/snapshots/AAPL",
        "/v1beta1/options/snapshots/AAPL",
    ]
    .map(|at| format!("{base}{at}"))
    .into();
    assert_eq!(urls, want);
    assert_eq!(pull.request[3]["params"]["feed"], "opra");
    let (text, request) = (
        String::from_utf8(body.to_vec()).expect("text"),
        pull.request.to_string(),
    );
    for secret in [KEY, SECRET] {
        assert!(!text.contains(secret) && !request.contains(secret));
    }
    assert!(!request.to_uppercase().contains("APCA"), "{request}");
}

/// Both pages of each answer are in the body in page order, and the replay of that
/// one body is the live answer, the later page's quote winning.
#[tokio::test(flavor = "multi_thread")]
async fn a_multi_page_chain_replays_in_page_order() {
    let now = taji_types::clock::now().as_second();
    let server = vendor(now).await;
    let (_tmp, store) = a_store();
    let hub = seated(
        &server.uri(),
        Vec::new(),
        tokio::runtime::Handle::current(),
        store.clone(),
    );
    let ask = chain_unit(&[]);
    let live = hub
        .serve_product(taji_alpaca::provider(), &ask, &store)
        .await
        .expect("a chain");
    let body = the_pull(&store).body.expect("a body");
    let text = String::from_utf8(body.clone()).expect("text");
    let at = |needle: String| text.find(&needle).expect(&needle);
    let (call, put) = (occ(now, 14, 'C', 270), occ(now, 14, 'P', 270));
    assert!(at(format!("\"symbol\":\"{call}\"")) < at(format!("\"symbol\":\"{put}\"")));
    assert!(at("\"bp\":1.0".into()) < at("\"bp\":2.0".into()));
    let mut replay = raw::parse(
        taji_alpaca::provider(),
        CHAINS_FORMAT,
        &[Bytes::from(body)],
        &ask,
        stamped_at(&live),
    )
    .expect("the parse");
    assert_eq!(replay["feed"], "opra");
    replay["source"] = live["source"].clone();
    replay["fetched_at_utc"] = live["fetched_at_utc"].clone();
    assert_eq!(replay, live);
    let rows = live["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 2, "both pages' contracts: {live}");
    let call_row = rows
        .iter()
        .find(|r| r["contract"] == call.as_str())
        .expect("the call");
    assert_eq!(call_row["bid"].to_string().trim_matches('"'), "2.0");
}

/// A key without OPRA reads `indicative`, an expiry refused is its warning, and
/// neither is lost to a replay, though no vendor answer states them.
#[tokio::test(flavor = "multi_thread")]
async fn the_feed_and_a_refused_expiry_replay() {
    let now = taji_types::clock::now().as_second();
    let (near, far) = (occ(now, 14, 'C', 270), occ(now, 21, 'C', 270));
    let server = MockServer::start().await;
    let get = |at: &str| Mock::given(method("GET")).and(path(at.to_string()));
    let ok = |body: Value| ResponseTemplate::new(200).set_body_json(body);
    get("/v2/stocks/AAPL/snapshot")
        .respond_with(ok(json!({"latestTrade": {"p": 270.5}})))
        .mount(&server)
        .await;
    get("/v2/options/contracts")
        .respond_with(ok(
            json!({"option_contracts": [contract(&near), contract(&far)]}),
        ))
        .mount(&server)
        .await;
    let snapshots = "/v1beta1/options/snapshots/AAPL";
    get(snapshots)
        .and(query_param("feed", "opra"))
        .respond_with(ResponseTemplate::new(403).set_body_string("OPRA agreement is not signed"))
        .mount(&server)
        .await;
    let day = &far[4..10];
    let expiry = format!("20{}-{}-{}", &day[..2], &day[2..4], &day[4..6]);
    get(snapshots)
        .and(query_param("feed", "indicative"))
        .and(query_param("expiration_date", expiry.as_str()))
        .respond_with(ResponseTemplate::new(422).set_body_string("no such expiry"))
        .with_priority(1)
        .mount(&server)
        .await;
    get(snapshots)
        .and(query_param("feed", "indicative"))
        .respond_with(ok(
            json!({"snapshots": {&near: {"latestQuote": {"bp": 1.0, "ap": 1.2}}}}),
        ))
        .mount(&server)
        .await;
    let (_tmp, store) = a_store();
    let hub = seated(
        &server.uri(),
        Vec::new(),
        tokio::runtime::Handle::current(),
        store.clone(),
    );
    let ask = chain_unit(&[("strikes", "1")]);
    let live = hub
        .serve_product(taji_alpaca::provider(), &ask, &store)
        .await
        .expect("a chain");
    assert_eq!(live["feed"], "indicative", "{live}");
    assert_eq!(live["warnings"].as_array().map(Vec::len), Some(1), "{live}");
    let mut replay = raw::parse(
        taji_alpaca::provider(),
        CHAINS_FORMAT,
        &[Bytes::from(the_pull(&store).body.expect("a body"))],
        &ask,
        stamped_at(&live),
    )
    .expect("the parse");
    replay["source"] = live["source"].clone();
    replay["fetched_at_utc"] = live["fetched_at_utc"].clone();
    assert_eq!(replay, live);
}

/// A slow vendor: the stamp and every held row's `knowable_us` are past the answer's
/// arrival, and a body that does not state the instant is refused, never stamped.
#[tokio::test(flavor = "multi_thread")]
async fn a_chain_is_not_knowable_before_it_answered() {
    let now = taji_types::clock::now().as_second();
    let call = occ(now, 14, 'C', 270);
    let delay = std::time::Duration::from_millis(1_200);
    let server = MockServer::start().await;
    let get = |at: &str| Mock::given(method("GET")).and(path(at.to_string()));
    let ok = |body: Value| ResponseTemplate::new(200).set_body_json(body);
    get("/v2/options/contracts")
        .respond_with(ok(json!({"option_contracts": [contract(&call)]})))
        .mount(&server)
        .await;
    get("/v2/stocks/AAPL/snapshot")
        .respond_with(ok(json!({"latestTrade": {"p": 270.5}})))
        .mount(&server)
        .await;
    get("/v1beta1/options/snapshots/AAPL")
        .respond_with(
            ok(json!({"snapshots": {&call: {"latestQuote": {"bp": 1.0, "ap": 1.2}}}}))
                .set_delay(delay),
        )
        .mount(&server)
        .await;
    let (_tmp, store) = a_store();
    let hub = seated(
        &server.uri(),
        vec![(taji_alpaca::provider(), FakeStream::new())],
        tokio::runtime::Handle::current(),
        store.clone(),
    );
    let asked = taji_types::clock::now().as_microsecond();
    hub.fetch_cut(&products::chain_ask(&aapl(), ""), &alpaca())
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
        &store::chain_id(&aapl(), taji_alpaca::provider()),
        &day,
        i64::MIN,
        i64::MAX,
        i64::MAX,
    )
    .expect("the day");
    assert_eq!(held.len(), 1);
    assert!(held[0].0 >= answered, "{} before {answered}", held[0].0);
    assert!(held[0].1 >= answered, "{} before {answered}", held[0].1);
    let refused = raw::parse(
        taji_alpaca::provider(),
        CHAINS_FORMAT,
        &[Bytes::from_static(b"{\"option_contracts\":[]}")],
        &chain_unit(&[]),
        now,
    );
    assert!(refused.is_err(), "{refused:?}");
}

fn read_held(store: &Store, day: &str) -> Vec<String> {
    store::read_chain(
        &store.root,
        &store::chain_id(&aapl(), taji_alpaca::provider()),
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
        taji_alpaca::provider(),
        store,
        now,
        |_| -> Ready<Result<Value, TradingError>> { panic!("a vendor call: {ask:?}") },
    ))
    .expect("held")
}

/// The first life of the rebuild tests: a whole read off the vendor, then what the
/// store answers and holds, to `TAJI_STORE_CRASH_READ`.
#[test]
#[ignore = "a rebuild test's first life"]
fn chain_child() {
    let Ok(root) = std::env::var("TAJI_STORE_CRASH_ROOT") else {
        return;
    };
    let now = taji_types::clock::now().as_second();
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let server = rt.block_on(vendor(now));
    let store = Store::new(root.into());
    let hub = seated(
        &server.uri(),
        vec![(taji_alpaca::provider(), FakeStream::new())],
        rt.handle().clone(),
        store.clone(),
    );
    let get = products::chain_ask(&aapl(), "");
    rt.block_on(hub.fetch_cut(&get, &alpaca())).expect("a read");
    store.settled().expect("landed");
    let at = the_pull(&store).done_utc.expect("landed");
    let answer = from_the_store(&chain_unit(&[]), &store, at);
    let day = jiff::Timestamp::from_second(stamped_at(&answer))
        .expect("a stamp")
        .in_tz("America/New_York")
        .expect("New York")
        .date()
        .to_string();
    let held = read_held(&store, &day);
    if std::env::var("TAJI_CHAIN_DUMP").is_ok() {
        let id = store::chain_id(&aapl(), taji_alpaca::provider());
        store
            .dump(store::layout::dataset_id(&id))
            .expect("the dump");
    }
    std::fs::write(
        std::env::var("TAJI_STORE_CRASH_READ").expect("where"),
        json!({"at": at, "day": day, "answer": answer, "held": held}).to_string(),
    )
    .expect("written");
}

/// A first life, its derived files gone, and the store reopened on what is left.
fn rebuilt(dump: bool) -> (tempfile::TempDir, Value, Store) {
    let tmp = tempfile::tempdir().expect("a root");
    let root = tmp.path().join("store");
    let read = tmp.path().join("read");
    let mut child = std::process::Command::new(std::env::current_exe().expect("this test"));
    child
        .args([
            "--exact",
            "hub::tests::alpaca::raw_tests::chain_child",
            "--ignored",
        ])
        .env("TAJI_STORE_CRASH_ROOT", &root)
        .env("TAJI_STORE_CRASH_READ", &read);
    if dump {
        child.env("TAJI_CHAIN_DUMP", "1");
    }
    let first = child.output().expect("the child");
    assert!(first.status.success(), "{first:?}");
    for file in ["catalog.db", "taji.duckdb"] {
        for suffix in ["", "-wal", "-shm", ".wal"] {
            let _ = std::fs::remove_file(root.join(format!("{file}{suffix}")));
        }
    }
    let before: Value =
        serde_json::from_str(&std::fs::read_to_string(&read).expect("the first life's"))
            .expect("json");
    (tmp, before, Store::new(root))
}

/// With `catalog.db` and `taji.duckdb` gone a vendor that panics answers the JSON it
/// answered byte for byte, the held rows carry the figures they carried, and every
/// pull opens clean.
#[test]
fn a_rebuild_answers_the_chain_from_the_log() {
    let (_tmp, before, store) = rebuilt(false);
    let again = from_the_store(&chain_unit(&[]), &store, before["at"].as_i64().unwrap());
    assert_eq!(before["answer"].to_string(), again.to_string());
    assert_eq!(again["rows"].as_array().map(Vec::len), Some(2), "{again}");
    let was: Vec<String> = serde_json::from_value(before["held"].clone()).expect("rows");
    assert_eq!(was.len(), 2, "{before}");
    assert!(was.iter().all(|row| row.contains("delta: Some")), "{was:?}");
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
    assert_eq!(errors.len(), 2, "the vendor's pull and the held chain's");
    assert!(errors.iter().all(Option::is_none), "{errors:?}");
}

/// A dumped held chain stays dumped through a rebuild of the pull that answered it.
#[test]
fn a_rebuild_does_not_resurrect_a_dumped_chain() {
    let (_tmp, before, store) = rebuilt(true);
    store.settled().expect("open");
    assert!(read_held(&store, before["day"].as_str().unwrap()).is_empty());
}
