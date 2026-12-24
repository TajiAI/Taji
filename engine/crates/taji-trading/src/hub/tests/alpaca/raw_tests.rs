//! Alpaca's chain read keeps every call's answer and an open replays it.

use std::sync::Arc;

use bytes::Bytes;
use serde_json::{Value, json};
use taji_alpaca::reads::CHAINS_FORMAT;
use taji_brokerage::traits::LiveStream;
use taji_brokerage::{DataProduct, InstrumentClass, ProviderId, Subject};
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::hub::Hub;
use crate::hub::products::{self, Unit};
use crate::hub::raw;
use crate::hub::store::{self, Store};
use crate::hub::tests::rebuilt::{Chain, Seat};
use crate::hub::tests::{FakeStream, alpaca, alpaca_over, answering, store as a_store};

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

/// The pull: no key anywhere, `format`, a body as long as `body_len`, one
/// `request` entry per call in order. Both pages of each answer are in the body
/// in page order, and the replay of that one body is the live answer, the later
/// page's quote winning.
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
    let ask = chain_unit(&[]);
    let live = hub
        .serve_product(taji_alpaca::provider(), &ask, &store)
        .await
        .expect("a chain");
    let pull = the_pull(&store);
    let body = pull.body.as_deref().expect("a body");
    let (text, request) = (
        String::from_utf8(body.to_vec()).expect("text"),
        pull.request.to_string(),
    );
    for secret in [KEY, SECRET] {
        assert!(!text.contains(secret) && !request.contains(secret));
    }
    assert!(!request.to_uppercase().contains("APCA"), "{request}");
    assert_eq!(pull.format.as_deref(), Some(CHAINS_FORMAT));
    assert_eq!(pull.status, "ok");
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
    let at = |needle: String| text.find(&needle).expect(&needle);
    let (call, put) = (occ(now, 14, 'C', 270), occ(now, 14, 'P', 270));
    assert!(at(format!("\"symbol\":\"{call}\"")) < at(format!("\"symbol\":\"{put}\"")));
    assert!(at("\"bp\":1.0".into()) < at("\"bp\":2.0".into()));
    let mut replay = raw::parse(
        taji_alpaca::provider(),
        CHAINS_FORMAT,
        &[Bytes::copy_from_slice(body)],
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

/// The stamp and every held row's `knowable_us` are no earlier than the vendor's
/// answer, and a body that does not state the instant is refused, never stamped.
#[tokio::test(flavor = "multi_thread")]
async fn a_chain_is_not_knowable_before_it_answered() {
    let now = taji_types::clock::now().as_second();
    let call = occ(now, 14, 'C', 270);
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
    let (quotes, answered) = answering(ok(
        json!({"snapshots": {&call: {"latestQuote": {"bp": 1.0, "ap": 1.2}}}}),
    ));
    get("/v1beta1/options/snapshots/AAPL")
        .respond_with(quotes)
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
    let answered = answered.load(std::sync::atomic::Ordering::SeqCst);
    assert!(answered >= asked, "the vendor was asked");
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

/// A call and a put, their quotes over two pages.
pub(crate) fn chain() -> Chain {
    Chain {
        seat: |rt, store| {
            let server = rt.block_on(vendor(taji_types::clock::now().as_second()));
            let clients: Vec<(_, Arc<dyn LiveStream>)> =
                vec![(taji_alpaca::provider(), FakeStream::new())];
            let hub = seated(&server.uri(), clients, rt.handle().clone(), store.clone());
            Seat::over(hub, server)
        },
        reads: vec![(chain_unit(&[]), 2, 1)],
        dumped: true,
    }
}
