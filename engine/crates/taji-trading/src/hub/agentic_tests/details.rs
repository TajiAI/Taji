//! Robinhood Agentic's details: a pair's are its own call, an equity's stay mapped off its reads.

use arrow::array::{Array, AsArray, RecordBatch};
use serde_json::{Value, json};
use taji_brokerage::{DataProduct, InstrumentClass, Subject};
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::chain::{base, frame};
use super::raw::held;
use crate::hub::Hub;
use crate::hub::products::{self, Unit};
use crate::hub::tests::{FakeStream, store as a_store};

async fn tool(server: &MockServer, name: &str, data: &Value) {
    Mock::given(method("POST"))
        .and(path("/mcp/trading"))
        .and(body_partial_json(
            json!({"method": "tools/call", "params": {"name": name}}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(frame(data)))
        .mount(server)
        .await;
}

fn details_of(class: InstrumentClass, symbol: &str, to: Option<i64>) -> Unit {
    Unit {
        product: DataProduct::Details,
        class,
        asked: Some(Subject::of_row(class, symbol).expect("an item")),
        from: None,
        to,
        limit: None,
        words: Default::default(),
        refresh: false,
    }
}

fn text(batch: &RecordBatch, column: &str) -> Option<String> {
    let column = batch.column_by_name(column).unwrap().as_string::<i32>();
    column.is_valid(0).then(|| column.value(0).to_string())
}

/// `ZZA`'s fundamentals and the `ZZC-USD` pair; no other tool answers.
async fn served() -> MockServer {
    let server = base().await;
    tool(
        &server,
        "get_equity_fundamentals",
        &json!({"results": [{"symbol": "ZZA", "sector": "Example Sector"}]}),
    )
    .await;
    tool(
        &server,
        "get_currency_pairs",
        &json!({"results": [{"id": "p-1", "symbol": "ZZC-USD", "tradability": "tradable",
            "halted": false, "halted_regions": []}], "next": null}),
    )
    .await;
    server
}

/// Owning a pair's details alone, Robinhood still composes an equity's off its reads, at now and off what was stored
/// by a past `to`; a pair's is its own call, `tradable` with no window.
#[tokio::test(flavor = "multi_thread")]
async fn a_provider_owning_only_crypto_details_composes_an_equitys() {
    let server = served().await;
    let (_tmp, store) = a_store();
    let hub = Hub::sourced(
        vec![(taji_robinhood::provider(), FakeStream::new())],
        held(&server.uri()),
        tokio::runtime::Handle::current(),
        store,
    );
    let rh = Some(taji_robinhood::provider());
    let now = taji_types::clock::now().as_second();

    let equity = hub
        .details(&details_of(InstrumentClass::Equity, "ZZA", None), rh, now)
        .await
        .expect("an equity's details");
    assert_eq!(text(&equity, "sector").as_deref(), Some("Example Sector"));

    let at = now - 3_600;
    let fundamentals = Unit {
        product: DataProduct::Fundamentals,
        ..details_of(InstrumentClass::Equity, "ZZB", None)
    };
    let stored = json!({"rows": [], "vendor": [
        frame(&json!({"results": [{"symbol": "ZZB", "sector": "Stored Sector"}]})),
    ]});
    hub.store
        .append(
            &products::key(&fundamentals, taji_robinhood::provider()),
            at - 10,
            &stored,
        )
        .expect("stored");
    hub.store.settled().expect("landed");
    let past = hub
        .details(
            &details_of(InstrumentClass::Equity, "ZZB", Some(at)),
            rh,
            at,
        )
        .await
        .expect("an equity's past details off the store");
    assert_eq!(text(&past, "sector").as_deref(), Some("Stored Sector"));

    let pair = hub
        .details(
            &details_of(InstrumentClass::Crypto, "ZZC/USD", None),
            rh,
            now,
        )
        .await
        .expect("a pair's details");
    let tradable = pair.column_by_name("tradable").unwrap().as_boolean();
    assert!(tradable.is_valid(0) && tradable.value(0), "{pair:?}");
    assert!(pair.column_by_name("market_cap").unwrap().is_null(0));
}
