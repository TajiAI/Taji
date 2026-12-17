//! Tradovate's stored `search` and `instrument` over a local vendor: each pull's
//! raw answer, a page per call, and a rebuild that answers the same JSON with
//! no vendor.

use std::future::Ready;

use serde_json::{Value, json};
use taji_brokerage::{DataProduct, InstrumentClass};
use wiremock::matchers::{body_json, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::super::products::serve_read;
use super::super::store::Store;
use super::super::{Hub, tests::store as a_store};
use super::*;

const TOKEN: &str = "TVTOKEN123";
const PASSWORD: &str = "TVSECRET456";

/// A vendor on loopback serving the calls a search for `MNQ` and the front
/// contract's instrument make.
async fn vendor() -> MockServer {
    let front = crate::quarterly::quarterly(0);
    let next = crate::quarterly::quarterly(1);
    let expiry = front.expiry().to_string();
    let server = MockServer::start().await;
    let at = |verb: &str, at: &str, query: &[(&str, &str)], body: Value| {
        let mut mock = Mock::given(method(verb)).and(path(format!("/v1{at}")));
        for (key, value) in query {
            mock = mock.and(query_param(*key, *value));
        }
        mock.respond_with(ResponseTemplate::new(200).set_body_json(body))
    };
    let product = json!({
        "id": 1001, "name": "MNQ", "currencyId": 1, "description": "Micro E-mini NASDAQ-100",
        "exchangeId": 2, "valuePerPoint": 2, "tickSize": 0.25,
    });
    for mock in [
        at(
            "POST",
            "/auth/accesstokenrequest",
            &[],
            json!({"accessToken": TOKEN, "expirationTime": "2099-01-01T00:00:00Z",
                   "userId": 7, "name": "u"}),
        ),
        at(
            "GET",
            "/contract/suggest",
            &[("t", "MNQ"), ("l", "25")],
            json!([
                {"id": 2001, "name": front.local("MNQ"), "contractMaturityId": 3001},
                {"id": 2002, "name": next.local("MNQ"), "contractMaturityId": 3002},
            ]),
        ),
        at("GET", "/product/find", &[("name", "MNQ")], product.clone()),
        at(
            "GET",
            "/exchange/item",
            &[("id", "2")],
            json!({"id": 2, "name": "CME"}),
        ),
        at(
            "GET",
            "/contract/find",
            &[("name", &front.local("MNQ"))],
            json!({"id": 2001, "name": front.local("MNQ"), "contractMaturityId": 3001}),
        ),
        at(
            "GET",
            "/contractMaturity/item",
            &[("id", "3001")],
            json!({"id": 3001, "productId": 1001, "expirationDate": format!("{expiry}T14:30:00Z"),
                   "expirationMonth": front.ym().parse::<u32>().unwrap(),
                   "firstIntentDate": format!("{expiry}T14:30:00Z"), "isFront": true}),
        ),
        at("GET", "/product/item", &[("id", "1001")], product),
        at(
            "GET",
            "/productSession/deps",
            &[("masterid", "1001")],
            json!([{"id": 1001, "startTime": {"hour": 17, "minute": 0},
                    "stopTime": {"hour": 16, "minute": 0},
                    "sundayOpenTime": {"hour": 17, "minute": 0}}]),
        ),
        at(
            "GET",
            "/contractMargin/deps",
            &[("masterid", "2001")],
            json!([]),
        ),
        at(
            "GET",
            "/productMargin/ldeps",
            &[("masterids", "1001")],
            json!([{"id": 2, "initialMargin": 2000.5, "maintenanceMargin": 1800,
                    "timestamp": "2026-10-01T00:00:00Z"}]),
        ),
        at(
            "GET",
            "/currency/item",
            &[("id", "1")],
            json!({"id": 1, "name": "USD"}),
        ),
    ] {
        mock.mount(&server).await;
    }
    Mock::given(method("POST"))
        .and(path("/v1/contract/getproductfeeparams"))
        .and(body_json(json!({"productIds": [1001]})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"params": [{
            "productId": 1001, "clearingFee": 0.1, "exchangeFee": 0.2, "nfaFee": 0.05,
            "brokerageFee": 0, "ipFee": 0, "commission": 0.5, "orderRoutingFee": 0,
            "dayMargin": 100, "nightMargin": 2000.5,
        }]})))
        .mount(&server)
        .await;
    server
}

/// The session a bound row's arm would hold, the hub reading on it while
/// the caller keeps it.
fn seat(hub: &Hub, server: &MockServer) -> Arc<taji_tradovate::Session> {
    tradovate_seated(hub, &format!("{}/v1", server.uri()), PASSWORD)
}

fn unit(product: DataProduct, symbol: Option<&str>, words: &[(&str, &str)]) -> Unit {
    Unit {
        product,
        class: InstrumentClass::Future,
        asked: symbol.map(|s| Subject::of_row(InstrumentClass::Future, s).expect("an item")),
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

/// Every stored Tradovate product, with the format its pull holds and the
/// calls it makes: a search with no text makes none.
fn stored_asks() -> Vec<(&'static str, usize, Unit)> {
    let front = crate::quarterly::quarterly(0).id("MNQ");
    vec![
        (
            taji_tradovate::source::SEARCH_FORMAT,
            3,
            unit(DataProduct::Search, None, &[("search", "MNQ")]),
        ),
        (
            taji_tradovate::source::SEARCH_FORMAT,
            0,
            unit(DataProduct::Search, None, &[]),
        ),
        (
            taji_tradovate::source::INSTRUMENT_FORMAT,
            9,
            unit(DataProduct::Instrument, Some(&front), &[]),
        ),
    ]
}

/// What the store alone answers `ask`: the vendor would panic.
fn from_the_store(ask: &Unit, store: &Store, now: i64) -> Value {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    rt.block_on(serve_read(
        ask,
        taji_tradovate::provider(),
        store,
        now,
        |_| -> Ready<Result<Value, TradingError>> { panic!("a vendor call: {ask:?}") },
    ))
    .expect("held")
}

/// Each pull: `format`, a document per call in `body`, `request` the calls and
/// never the login or its token.
#[tokio::test(flavor = "multi_thread")]
async fn a_stored_tradovate_product_keeps_its_raw_answer() {
    let server = vendor().await;
    let (_tmp, store) = a_store();
    let hub = Hub::stored(Vec::new(), tokio::runtime::Handle::current(), store.clone());
    let _seated = seat(&hub, &server);
    for (format, calls, ask) in stored_asks() {
        let before = store.pull_rows().expect("the log").len();
        hub.serve_product(taji_tradovate::provider(), &ask, &store)
            .await
            .unwrap_or_else(|e| panic!("{ask:?}: {e}"));
        let rows = store.pull_rows().expect("the log");
        let [pull] = &rows[before..] else {
            panic!("one pull of {ask:?}: {:?}", &rows[before..])
        };
        assert_eq!(pull.format.as_deref(), Some(format), "{ask:?}");
        let status = if calls == 0 { "empty" } else { "ok" };
        assert_eq!(pull.status, status, "{ask:?}");
        let body = pull.body.as_deref().unwrap_or_default();
        assert_eq!(pull.body_len, Some(i64::try_from(body.len()).unwrap()));
        let documents = serde_json::Deserializer::from_slice(body)
            .into_iter::<Value>()
            .count();
        assert_eq!(documents, calls, "{ask:?}: one document a call");
        assert_eq!(
            pull.request.as_array().map(Vec::len),
            Some(calls),
            "{ask:?}"
        );
        let request = pull.request.to_string().to_lowercase();
        for secret in [TOKEN, PASSWORD, "bearer", "authorization", "password"] {
            assert!(!request.contains(&secret.to_lowercase()), "{request}");
        }
        assert!(
            !String::from_utf8_lossy(body).contains(TOKEN),
            "{ask:?}: the token is in the body"
        );
        if calls > 0 {
            assert_eq!(pull.request[0]["method"], "GET", "{ask:?}");
        }
    }
    let rows = store.pull_rows().expect("the log");
    let fees = rows
        .iter()
        .find(|row| row.format.as_deref() == Some(taji_tradovate::source::INSTRUMENT_FORMAT))
        .expect("the instrument");
    let posts: Vec<_> = fees
        .request
        .as_array()
        .unwrap()
        .iter()
        .filter(|call| call["method"] == "POST")
        .collect();
    assert_eq!(posts.len(), 1, "the fee params: {:?}", fees.request);
    assert_eq!(posts[0]["body"], json!({"productIds": [1001]}));
}

/// The first life of [`a_rebuild_answers_every_product_from_the_log`]: what the
/// store then answers, and at what instant, to `TAJI_STORE_CRASH_READ`.
#[test]
#[ignore = "a rebuild test's first life"]
fn products_child() {
    let Ok(root) = std::env::var("TAJI_STORE_CRASH_ROOT") else {
        return;
    };
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let server = rt.block_on(vendor());
    let store = Store::new(root.into());
    let hub = Hub::stored(Vec::new(), rt.handle().clone(), store.clone());
    let _seated = seat(&hub, &server);
    let asks = stored_asks();
    for (_, _, ask) in &asks {
        rt.block_on(hub.serve_product(taji_tradovate::provider(), ask, &store))
            .unwrap_or_else(|e| panic!("{ask:?}: {e}"));
    }
    store.settled().expect("landed");
    let now = taji_types::clock::now().as_second();
    let read: Vec<Value> = asks
        .iter()
        .map(|(_, _, ask)| from_the_store(ask, &store, now))
        .collect();
    std::fs::write(
        std::env::var("TAJI_STORE_CRASH_READ").expect("where"),
        json!({"now": now, "read": read}).to_string(),
    )
    .expect("written");
}

/// Delete everything derived, reopen, and read with a vendor that panics and no
/// session seated: every product answers the JSON it answered, byte for byte,
/// its pulls clean.
#[test]
fn a_rebuild_answers_every_product_from_the_log() {
    let tmp = tempfile::tempdir().expect("a root");
    let root = tmp.path().join("store");
    let read = tmp.path().join("read");
    let first = std::process::Command::new(std::env::current_exe().expect("this test"))
        .args([
            "--exact",
            "hub::tests::raw_tradovate::products_child",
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
    let asks = stored_asks();
    let was = before["read"].as_array().expect("its reads");
    assert_eq!(was.len(), asks.len());
    for (i, (_, _, ask)) in asks.iter().enumerate() {
        let again = from_the_store(ask, &store, now);
        assert_eq!(was[i].to_string(), again.to_string(), "{ask:?}");
    }
    assert_eq!(was[0]["rows"].as_array().map(Vec::len), Some(2));
    assert_eq!(was[1]["rows"], json!([]));
    assert_eq!(was[2]["rows"][0]["exchange"], "CME");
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
    assert_eq!(errors.len(), asks.len(), "{errors:?}");
    assert!(errors.iter().all(Option::is_none), "{errors:?}");
}
