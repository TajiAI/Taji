//! Schwab's stored products (`movers`, `search`, `instrument`)
//! keep the vendor's bytes on their pull, and a rebuild answers them with no
//! vendor.

use std::future::Ready;
use std::sync::Arc;

use bytes::Bytes;
use serde_json::{Value, json};
use taji_brokerage::{DataProduct, InstrumentClass, Subject};
use taji_schwab::market;
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::error::TradingError;
use crate::hub::Hub;
use crate::hub::plugin::Source;
use crate::hub::products::{Unit, serve_read};
use crate::hub::store::Store;
use crate::hub::tests::store as a_store;

const SECRETS: [&str; 6] = [
    "test-access",
    "test-key",
    "test-secret",
    "test-refresh",
    "Bearer",
    "Authorization",
];

fn listing(symbol: &str, description: &str) -> Value {
    json!({
        "symbol": symbol, "description": description, "cusip": "000000AA0",
        "exchange": "NASDAQ", "assetType": "EQUITY",
    })
}

/// A Schwab on loopback serving every product this file reads.
async fn vendor() -> MockServer {
    let server = MockServer::start().await;
    let serve = async |at: &str, query: &[(&str, &str)], body: Value| {
        let mut mock = Mock::given(method("GET"))
            .and(path(at.to_string()))
            .and(header("Authorization", "Bearer test-access"));
        for (name, value) in query {
            mock = mock.and(query_param(*name, *value));
        }
        mock.respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&server)
            .await;
    };
    let rows = json!({"screeners": [{"symbol": "NVDA", "description": "Nvidia", "last": 120.0,
        "change": 2.5, "direction": "up", "totalVolume": 9000}]});
    serve("/marketdata/v1/movers/EQUITY_ALL", &[], rows.clone()).await;
    serve(
        "/marketdata/v1/movers/NASDAQ",
        &[("sort", "VOLUME"), ("frequency", "5")],
        rows,
    )
    .await;
    let instruments = "/marketdata/v1/instruments";
    serve(
        instruments,
        &[("symbol", "AAP"), ("projection", "symbol-search")],
        json!({"instruments": [listing("AAPL", "Apple Inc"), listing("AAPB", "Leveraged Apple")]}),
    )
    .await;
    serve(
        instruments,
        &[("symbol", "aap"), ("projection", "desc-search")],
        json!({"instruments": [listing("AAPL", "Apple Inc"), listing("AAP", "Advance Auto")]}),
    )
    .await;
    serve(
        instruments,
        &[("symbol", "apple"), ("projection", "desc-search")],
        json!({"instruments": [listing("AAPL", "Apple Inc")]}),
    )
    .await;
    serve(
        instruments,
        &[("symbol", "AAPL"), ("projection", "symbol-search")],
        json!({"instruments": [listing("AAPL", "Apple Inc")]}),
    )
    .await;
    serve(
        instruments,
        &[("symbol", "MSFT"), ("projection", "symbol-search")],
        json!({"instruments": [listing("MSFT", "Microsoft")]}),
    )
    .await;
    serve(
        "/marketdata/v1/instruments/000000AA0",
        &[],
        json!({"instruments": [listing("AAPL", "Apple Inc")]}),
    )
    .await;
    // MSFT has no reference mock: the vendor refuses it, the flags stay unknown.
    serve(
        "/marketdata/v1/quotes",
        &[("symbols", "AAPL"), ("fields", "reference")],
        json!({"AAPL": {"reference": {"isShortable": true, "isHardToBorrow": false}}}),
    )
    .await;
    server
}

/// The built-in sources, Schwab's reads off the fake vendor at `base`.
fn over(base: &str) -> Vec<Arc<dyn Source>> {
    let client = taji_schwab::fake::loopback(base);
    taji_schwab::fake::over(crate::hub::Vendors::builtin().seat().0, client)
}

fn unit(product: DataProduct, symbol: Option<&str>, words: &[(&str, &str)]) -> Unit {
    let class = InstrumentClass::Equity;
    Unit {
        product,
        class,
        asked: symbol.map(|s| Subject::of_row(class, s).expect("an item")),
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

/// Every Schwab product the store keeps through `source_read` with a vendor
/// call, each with its format and the calls its pull holds.
fn stored_asks() -> Vec<(&'static str, usize, Unit)> {
    use DataProduct as P;
    let aapl = Some("AAPL");
    vec![
        (market::SCREENER_FORMAT, 1, unit(P::Screener, None, &[])),
        (
            market::SCREENER_FORMAT,
            1,
            unit(
                P::Screener,
                None,
                &[("scan", "NASDAQ"), ("sort", "volume"), ("frequency", "5")],
            ),
        ),
        (
            market::SEARCH_FORMAT,
            2,
            unit(P::Search, None, &[("search", "aap")]),
        ),
        (
            market::SEARCH_FORMAT,
            1,
            unit(
                P::Search,
                None,
                &[("search", "apple"), ("projection", "desc_search")],
            ),
        ),
        (market::INSTRUMENT_FORMAT, 2, unit(P::Instrument, aapl, &[])),
        (
            market::INSTRUMENT_FORMAT,
            1,
            unit(P::Instrument, Some("MSFT"), &[]),
        ),
        (
            market::INSTRUMENT_FORMAT,
            2,
            unit(P::Instrument, aapl, &[("cusip", "000000AA0")]),
        ),
    ]
}

/// An empty search asks the vendor nothing and answers no rows.
fn empty_search() -> Unit {
    unit(DataProduct::Search, None, &[("search", " ")])
}

/// What the store alone answers `ask` at `now`: the vendor would panic.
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

/// Every pull's `applied.error`, oldest first.
fn applied(store: &Store) -> Vec<Option<String>> {
    store.settled().expect("open");
    let c = rusqlite::Connection::open(store.root.join("catalog.db")).expect("the catalog");
    let mut errors = c
        .prepare("SELECT error FROM applied ORDER BY pull_id")
        .expect("a query");
    let errors = errors.query_map([], |r| r.get(0)).expect("rows");
    errors.collect::<Result<_, _>>().expect("errors")
}

/// Each pull: `format`, the vendor's bodies in `body`, one `request` entry per
/// call and never the sign-in.
#[tokio::test(flavor = "multi_thread")]
async fn a_stored_schwab_product_keeps_its_raw_answer() {
    let server = vendor().await;
    let (_tmp, store) = a_store();
    let hub = Hub::sourced(
        Vec::new(),
        over(&server.uri()),
        tokio::runtime::Handle::current(),
        store.clone(),
    );
    for (format, calls, ask) in stored_asks() {
        let before = store.pull_rows().expect("the log").len();
        hub.serve_product(taji_schwab::provider(), &ask, &store)
            .await
            .unwrap_or_else(|e| panic!("{ask:?}: {e}"));
        let rows = store.pull_rows().expect("the log");
        let [pull] = &rows[before..] else {
            panic!("one pull of {ask:?}: {:?}", &rows[before..])
        };
        assert_eq!(pull.format.as_deref(), Some(format), "{ask:?}");
        assert_eq!(pull.status, "ok", "{ask:?}");
        let body = pull.body.as_deref().expect("a body");
        assert_eq!(pull.body_len, Some(i64::try_from(body.len()).unwrap()));
        assert_eq!(
            pull.request.as_array().map(Vec::len),
            Some(calls),
            "{ask:?}"
        );
        for entry in pull.request.as_array().unwrap() {
            assert_eq!(entry["method"], "GET");
            assert!(entry["url"].as_str().unwrap().contains("/marketdata/v1/"));
        }
        let request = pull.request.to_string();
        let text = String::from_utf8(body.to_vec()).expect("text");
        for secret in SECRETS {
            assert!(!request.contains(secret), "{secret} in {request}");
            assert!(!text.contains(secret), "{secret} in {text}");
        }
        let bodies = market::documents(&[Bytes::from(text)]).expect("json");
        assert_eq!(bodies.len(), calls, "{ask:?}");
    }
    let rows = store.pull_rows().expect("the log");
    let reference = |n: usize| {
        let body = rows[n].body.clone().unwrap();
        market::documents(&[Bytes::from(body)]).unwrap()
    };
    // Pagination is none here: the symbol and name lookups are two bodies back to back.
    assert_eq!(reference(2)[0]["instruments"].as_array().unwrap().len(), 2);
    assert_eq!(rows[2].request[1]["params"]["projection"], "desc-search");
    assert_eq!(rows[4].request[1]["params"]["fields"], "reference");
    assert_eq!(
        reference(4)[1]["AAPL"]["reference"]["isShortable"],
        json!(true)
    );
}

/// An empty search is no call and no rows: an `empty` pull with nothing to replay.
#[tokio::test(flavor = "multi_thread")]
async fn an_empty_schwab_search_is_an_empty_pull() {
    let (_tmp, store) = a_store();
    let server = vendor().await;
    let hub = Hub::sourced(
        Vec::new(),
        over(&server.uri()),
        tokio::runtime::Handle::current(),
        store.clone(),
    );
    let body = hub
        .serve_product(taji_schwab::provider(), &empty_search(), &store)
        .await
        .expect("answered");
    assert_eq!(body["rows"], json!([]));
    let [pull] = store.pull_rows().expect("the log").try_into().expect("one");
    assert_eq!(pull.status, "empty");
    assert_eq!(pull.format.as_deref(), Some(market::SEARCH_FORMAT));
    assert_eq!(pull.request, json!([]));
    assert!(server.received_requests().await.unwrap().is_empty());
}

/// The first life of [`a_rebuild_answers_every_schwab_product_from_the_log`]: what
/// the store then answers, and at what instant, to `TAJI_STORE_CRASH_READ`.
#[test]
#[ignore = "a rebuild test's first life"]
fn schwab_products_child() {
    let Ok(root) = std::env::var("TAJI_STORE_CRASH_ROOT") else {
        return;
    };
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let server = rt.block_on(vendor());
    let store = Store::new(root.into());
    let hub = Hub::sourced(
        Vec::new(),
        over(&server.uri()),
        rt.handle().clone(),
        store.clone(),
    );
    let asks: Vec<Unit> = stored_asks()
        .into_iter()
        .map(|(_, _, ask)| ask)
        .chain([empty_search()])
        .collect();
    for ask in &asks {
        rt.block_on(hub.serve_product(taji_schwab::provider(), ask, &store))
            .unwrap_or_else(|e| panic!("{ask:?}: {e}"));
    }
    store.settled().expect("landed");
    let now = taji_types::clock::now().as_second();
    let read: Vec<Value> = asks
        .iter()
        .map(|ask| from_the_store(ask, &store, now))
        .collect();
    std::fs::write(
        std::env::var("TAJI_STORE_CRASH_READ").expect("where"),
        json!({"now": now, "read": read}).to_string(),
    )
    .expect("written");
}

/// Delete everything derived, reopen, and read with a vendor that panics: every
/// product answers the JSON it answered, byte for byte, its pulls clean.
#[test]
fn a_rebuild_answers_every_schwab_product_from_the_log() {
    let tmp = tempfile::tempdir().expect("a root");
    let root = tmp.path().join("store");
    let read = tmp.path().join("read");
    let first = std::process::Command::new(std::env::current_exe().expect("this test"))
        .args([
            "--exact",
            "hub::tests::schwab::raw_tests::schwab_products_child",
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
    let now = before["now"].as_i64().expect("its instant");
    let store = Store::new(root);
    let asks: Vec<Unit> = stored_asks()
        .into_iter()
        .map(|(_, _, ask)| ask)
        .chain([empty_search()])
        .collect();
    let was = before["read"].as_array().expect("its reads");
    assert_eq!(was.len(), asks.len());
    for (was, ask) in was.iter().zip(&asks) {
        let again = from_the_store(ask, &store, now);
        assert_eq!(was.to_string(), again.to_string(), "{ask:?}");
    }
    assert_eq!(
        was[2]["rows"].as_array().map(Vec::len),
        Some(3),
        "{}",
        was[2]
    );
    assert_eq!(was[4]["rows"][0]["shortable"], json!(true), "{}", was[4]);
    assert_eq!(was[5]["rows"][0]["shortable"], Value::Null, "{}", was[5]);
    let errors = applied(&store);
    assert_eq!(errors.len(), asks.len());
    assert!(errors.iter().all(Option::is_none), "{errors:?}");
}
