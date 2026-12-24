//! Tradovate's stored `search` and `instrument` over a local vendor: each pull's
//! raw answer, a page per call, and a rebuild that answers the same JSON with
//! no vendor.

use serde_json::{Value, json};
use taji_brokerage::{DataProduct, InstrumentClass};
use wiremock::matchers::{body_json, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::super::Hub;
use super::rebuilt::{Products, Seat, Stored};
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
fn stored_asks() -> Vec<Stored> {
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

/// A document a call, and never the login or its token.
pub(super) fn stored_products() -> Products {
    Products {
        seat: |rt, store, _| {
            let server = rt.block_on(vendor());
            let hub = Hub::stored(Vec::new(), rt.handle().clone(), store.clone());
            let session = seat(&hub, &server);
            Seat::over(hub, (session, server))
        },
        asks: |_| stored_asks(),
        secrets: &[TOKEN, PASSWORD, "bearer", "authorization", "password"],
        call: |call| call["method"] == "GET" || call["body"] == json!({"productIds": [1001]}),
        documents: |calls| calls,
        kept: |pulls, _| {
            for pull in [&pulls[0], &pulls[2]] {
                assert_eq!(pull.request[0]["method"], "GET", "{:?}", pull.ask);
            }
            let calls = pulls[2].request.as_array().expect("calls");
            let posts = calls.iter().filter(|call| call["method"] == "POST");
            assert_eq!(posts.count(), 1, "the fee params: {calls:?}");
        },
        answers: |was, _| {
            assert_eq!(was[0]["rows"].as_array().map(Vec::len), Some(2));
            assert_eq!(was[1]["rows"], json!([]));
            assert_eq!(was[2]["rows"][0]["exchange"], "CME");
        },
    }
}
