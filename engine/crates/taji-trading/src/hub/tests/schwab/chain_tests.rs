//! Schwab's chain read keeps its one call's answer and an open replays it.

use std::sync::Arc;

use bytes::Bytes;
use serde_json::{Value, json};
use taji_brokerage::{DataProduct, InstrumentClass, Policy, Subject};
use taji_schwab::market::{self, CHAINS_FORMAT};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::hub::Hub;
use crate::hub::plugin::Source;
use crate::hub::products::{self, Unit};
use crate::hub::raw;
use crate::hub::store::{self, Store};
use crate::hub::tests::rebuilt::{Chain, Seat};
use crate::hub::tests::{FakeStream, answering, store as a_store};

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

/// The chain a Schwab at `now` answers.
fn chain_reply(now: i64) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(chain_body(now, 1.0))
}

/// A Schwab on loopback behind the token: `chains` and its expirations.
async fn vendor(now: i64, chains: impl wiremock::Respond + 'static) -> MockServer {
    let server = MockServer::start().await;
    let get = |at: &str| {
        Mock::given(method("GET"))
            .and(path(at.to_string()))
            .and(header("Authorization", "Bearer test-access"))
    };
    get("/marketdata/v1/chains")
        .respond_with(chains)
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

/// Each pull, for both shapes: `format`, a body as long as `body_len`, one `request`
/// entry for the one call, no sign-in anywhere; and its one body replays as the live
/// answer.
#[tokio::test(flavor = "multi_thread")]
async fn a_chain_pull_keeps_its_call_and_no_token_and_replays_as_the_live_answer() {
    let now = taji_types::clock::now().as_second();
    let server = vendor(now, chain_reply(now)).await;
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

    assert_eq!(lives[0]["rows"].as_array().map(Vec::len), Some(2));
    assert_eq!(lives[0]["spot"].to_string().trim_matches('"'), "270.5");
    assert_eq!(lives[1]["rows"], json!([]));
    assert_eq!(lives[1]["expiries"].as_array().map(Vec::len), Some(1));
    for ((ask, live), pull) in asks.iter().zip(&lives).zip(pulls) {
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
        assert_eq!(&replay, live, "the replay of {ask:?}");
    }
}

/// The stamp and the held row's `knowable_us` are no earlier than the vendor's
/// answer, and a body that does not state the instant is refused, never stamped.
#[tokio::test(flavor = "multi_thread")]
async fn a_chain_is_not_knowable_before_it_answered() {
    let now = taji_types::clock::now().as_second();
    let (reply, answered) = answering(chain_reply(now));
    let server = vendor(now, reply).await;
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

/// One expiry's call and put, then its listing.
pub(crate) fn chain() -> Chain {
    Chain {
        seat: |rt, store| {
            let now = taji_types::clock::now().as_second();
            let server = rt.block_on(vendor(now, chain_reply(now)));
            let hub = Hub::sourced(
                vec![(taji_schwab::provider(), FakeStream::new())],
                over(&server.uri()),
                rt.handle().clone(),
                store.clone(),
            );
            Seat::over(hub, server)
        },
        reads: vec![(chain_unit(&[]), 2, 1), (listing_unit(), 0, 1)],
        dumped: false,
    }
}
