//! TradeStation's chain read keeps its answer and an open replays it.

use bytes::Bytes;
use serde_json::json;
use taji_brokerage::{DataProduct, Get, InstrumentClass, Policy, Subject};
use taji_tradestation::source::CHAINS_FORMAT;
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::hub::Hub;
use crate::hub::fake::got_rows;
use crate::hub::products::Unit;
use crate::hub::raw;
use crate::hub::store::{self, Store};
use crate::hub::tests::{store as a_store, tradestation_on};

fn aapl() -> Subject {
    "equity:AAPL".parse().expect("an item")
}

fn chain_unit(item: &Subject, words: &[(&str, &str)]) -> Unit {
    Unit {
        product: DataProduct::Chains,
        class: InstrumentClass::Option,
        asked: Some(item.clone()),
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

fn seated(store: &Store, server: &MockServer) -> std::sync::Arc<Hub> {
    Hub::sourced(
        Vec::new(),
        tradestation_on(&server.uri()),
        tokio::runtime::Handle::current(),
        store.clone(),
    )
}

/// The v2 search's `FutureOption` rows on `future` as SIM answered
/// `C=FO&R=NQZ26` (2026-11-19): one per `(right, strike)`, expiring 14 days on.
fn search(future: &str, listed: &[(&str, u32)]) -> serde_json::Value {
    let expiry_ms = (taji_types::clock::now().as_second() + 14 * 86_400) * 1000;
    let rows: Vec<_> = listed
        .iter()
        .map(|(right, strike)| {
            json!({"Name": format!("{future} {right}{strike}"), "Category": "FutureOption",
                "Root": future, "Underlying": future,
                "OptionType": if *right == "C" { "Call" } else { "Put" },
                "StrikePrice": strike.to_string(),
                "ExpirationDate": format!("/Date({expiry_ms})/"), "PointValue": 20})
        })
        .collect();
    json!(rows)
}

/// A future option's chain is the one v2 search, kept and replayed.
#[tokio::test(flavor = "multi_thread")]
async fn a_future_option_chain_replays() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(wiremock::matchers::path(
            "/v2/data/symbols/search/C=FO&R=ESZ26",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(search("ESZ26", &[("C", 7600)])))
        .mount(&server)
        .await;
    let (_tmp, store) = a_store();
    let hub = seated(&store, &server);
    let ask = Unit {
        class: InstrumentClass::FutureOption,
        asked: Some("future:ESZ26".parse().expect("an item")),
        ..chain_unit(&aapl(), &[])
    };
    let live = hub
        .serve_product(taji_tradestation::provider(), &ask, &store)
        .await
        .expect("a chain");
    assert_eq!(live["rows"].as_array().map(Vec::len), Some(1), "{live}");
    // The chain is stamped at its pull's instant, what a replay parses at.
    let pulled: jiff::Timestamp = serde_json::from_value(live["ts"].clone()).expect("a stamp");
    let mut again = raw::parse(
        taji_tradestation::provider(),
        CHAINS_FORMAT,
        &[Bytes::from(the_pull(&store).body.expect("a body"))],
        &ask,
        pulled.as_second(),
    )
    .expect("the parse");
    again["source"] = live["source"].clone();
    again["fetched_at_utc"] = live["fetched_at_utc"].clone();
    assert_eq!(again, live);
}

/// `get/chains` on `future:NQZ26` at now, as the wire asks it, answers the
/// search's contracts as chain rows.
#[tokio::test(flavor = "multi_thread")]
async fn a_future_chain_get_answers_its_contracts() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(wiremock::matchers::path(
            "/v2/data/symbols/search/C=FO&R=NQZ26",
        ))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(search("NQZ26", &[("C", 27500), ("P", 27500)])),
        )
        .mount(&server)
        .await;
    let (_tmp, store) = a_store();
    let hub = seated(&store, &server);
    *crate::hub::lock(&hub.wanted) = vec![taji_tradestation::provider()];
    let now = taji_types::clock::now().as_second();
    let g = Get {
        limit: Some(crate::hub::get::DEFAULT_LIMIT),
        from: Some(now),
        ..Get::new(
            DataProduct::Chains,
            vec!["future:NQZ26".parse().expect("an item")],
            now,
        )
    };
    let policy = Policy {
        provider: Some(taji_tradestation::provider()),
        ..Policy::default()
    };
    let rows = got_rows(hub.got(&g, &policy).await.expect("a chain"));
    let chain = taji_brokerage::read::chain_rows(&rows).expect("chain rows");
    let contracts: Vec<&str> = chain.iter().map(|r| r.contract.as_str()).collect();
    assert_eq!(contracts, ["NQZ26 C27500", "NQZ26 P27500"]);
    assert!(
        chain.iter().all(|r| r.underlying == "NQZ26"
            && r.facts.multiplier == Some(rust_decimal::Decimal::from(20)))
    );
}
