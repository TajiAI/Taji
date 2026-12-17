//! TradeStation's stored non-bars products over a local vendor: a symbol it does not list stays `NoSource`.

use serde_json::json;
use taji_brokerage::{DataProduct, InstrumentClass};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::super::{Hub, tests::store as a_store, tests::tradestation_on};
use super::*;

fn unit(
    product: DataProduct,
    class: InstrumentClass,
    symbol: Option<&str>,
    words: &[(&str, &str)],
) -> Unit {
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

/// A symbol the vendor lists under `Errors` is another provider's: refused as
/// `NoSource` before the pull keeps an answer.
#[tokio::test(flavor = "multi_thread")]
async fn an_unlisted_symbol_stays_no_source() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v3/marketdata/symbols/ZZZZ"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"Symbols": [], "Errors": [{"Error": "NotFound", "Message": "invalid symbol", "Symbol": "ZZZZ"}]}),
        ))
        .mount(&server)
        .await;
    let (_tmp, store) = a_store();
    let hub = Hub::sourced(
        Vec::new(),
        tradestation_on(&server.uri()),
        tokio::runtime::Handle::current(),
        store.clone(),
    );
    let ask = unit(
        DataProduct::Instrument,
        InstrumentClass::Equity,
        Some("ZZZZ"),
        &[],
    );
    let refused = hub
        .serve_product(taji_tradestation::provider(), &ask, &store)
        .await
        .expect_err("not listed");
    assert!(matches!(refused, TradingError::NoSource(_)), "{refused:?}");
}
