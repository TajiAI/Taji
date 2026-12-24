//! Schwab's stored products (`movers`, `search`, `instrument`)
//! keep the vendor's bytes on their pull, and a rebuild answers them with no
//! vendor.

use std::sync::Arc;

use bytes::Bytes;
use serde_json::{Value, json};
use taji_brokerage::{DataProduct, InstrumentClass, Subject};
use taji_schwab::market;
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::hub::Hub;
use crate::hub::plugin::Source;
use crate::hub::products::Unit;
use crate::hub::tests::rebuilt::{Products, Seat, Stored};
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
fn stored_asks() -> Vec<Stored> {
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
        (market::SEARCH_FORMAT, 0, empty_search()),
    ]
}

/// An empty search asks the vendor nothing and answers no rows.
fn empty_search() -> Unit {
    unit(DataProduct::Search, None, &[("search", " ")])
}

/// The vendor's bodies, one a call, and never the sign-in.
pub(crate) fn stored_products() -> Products {
    Products {
        seat: |rt, store, _| {
            let server = rt.block_on(vendor());
            let hub = Hub::sourced(
                Vec::new(),
                over(&server.uri()),
                rt.handle().clone(),
                store.clone(),
            );
            Seat::over(hub, server)
        },
        asks: |_| stored_asks(),
        secrets: &SECRETS,
        call: |call| {
            let url = call["url"].as_str().unwrap_or_default();
            call["method"] == "GET" && url.contains("/marketdata/v1/")
        },
        documents: |calls| calls,
        kept: |pulls, _| {
            let bodies = |n: usize| {
                let body = pulls[n].body.clone().expect("a body");
                market::documents(&[Bytes::from(body)]).expect("json")
            };
            // Pagination is none here: the symbol and name lookups are two bodies back to back.
            assert_eq!(bodies(2)[0]["instruments"].as_array().unwrap().len(), 2);
            assert_eq!(pulls[2].request[1]["params"]["projection"], "desc-search");
            assert_eq!(pulls[4].request[1]["params"]["fields"], "reference");
            let reference = &bodies(4)[1]["AAPL"]["reference"];
            assert_eq!(reference["isShortable"], json!(true));
        },
        answers: |was, _| {
            assert_eq!(was[2]["rows"].as_array().map(Vec::len), Some(3), "{was:?}");
            assert_eq!(was[4]["rows"][0]["shortable"], json!(true), "{}", was[4]);
            assert_eq!(was[5]["rows"][0]["shortable"], Value::Null, "{}", was[5]);
        },
    }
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
