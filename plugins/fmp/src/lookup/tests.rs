use std::collections::{BTreeMap, BTreeSet};

use taji_plugin::vendor::assert_fills;
use taji_plugin::vendor::brokerage::DataProduct;
use taji_plugin::vendor::brokerage::read::Filled;
use wiremock::matchers::{path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::source::FACTS;
use crate::tests::{RESTRICTED_BODY, answering, client, sent, text};

const SEEN: i64 = 1_797_863_400;

fn ask(product: DataProduct) -> Unit {
    Unit {
        product,
        class: InstrumentClass::Equity,
        asked: Some("equity:ZZZ.B".parse().expect("an item")),
        from: None,
        to: None,
        limit: None,
        words: BTreeMap::new(),
        refresh: false,
    }
}

fn searching(text: &str) -> Unit {
    Unit {
        words: BTreeMap::from([("search".to_string(), text.to_string())]),
        ..ask(DataProduct::Search)
    }
}

fn found(symbol: &str, exchange: &str) -> Value {
    json!({"symbol": symbol, "name": "Zed Corp", "currency": "USD",
           "exchangeFullName": "New York Stock Exchange", "exchange": exchange})
}

fn zed() -> Value {
    json!({"symbol": "ZZZ-B", "price": 11.0, "marketCap": 5_000_000, "beta": 1.5,
           "lastDividend": 0.4, "range": "5.25-20.5", "change": 1.0, "changePercentage": 10.0,
           "volume": 1000, "averageVolume": 900, "companyName": "Zed Corp", "currency": "USD",
           "cik": "0000000001", "isin": "US0000000001", "cusip": "000000001",
           "exchangeFullName": "New York Stock Exchange", "exchange": "NYSE",
           "industry": "Widgets", "website": "https://zed.example", "description": "Makes widgets.",
           "ceo": "A. Zed", "sector": "Industrials", "country": "US", "fullTimeEmployees": "1200",
           "phone": "555 0100", "address": "1 Zed Way", "city": "Zedville", "state": "OH",
           "zip": "00000", "image": "https://images.example/ZZZ.png", "ipoDate": "2001-02-03",
           "defaultImage": false, "isEtf": false, "isActivelyTrading": true, "isAdr": false,
           "isFund": false})
}

#[tokio::test]
async fn a_symbol_found_asks_no_names() {
    let rows = json!([
        found("ZZZ.DE", "XETRA"),
        found("ZZZ-B", "NYSE"),
        found("ZZZUSD", "CRYPTO")
    ]);
    let (server, c) = answering(ResponseTemplate::new(200).set_body_json(rows)).await;
    let body = search(&c, &searching("zzz")).await.unwrap();
    assert_eq!(sent(&server).await, 1);
    let rows = search_rows(&body, SEEN);
    assert_eq!(
        rows.len(),
        1,
        "another market's and another class's are left out"
    );
    assert_eq!(
        (rows[0].symbol.as_str(), rows[0].exchange.as_deref()),
        ("ZZZ.B", Some("NYSE"))
    );
    assert_eq!(rows[0].kind, None, "FMP says none");
    let filled: BTreeSet<&str> = rows[0].filled().into_iter().collect();
    assert_fills(&FACTS, InstrumentClass::Equity, DataProduct::Search, filled);
}

#[tokio::test]
async fn a_text_no_us_symbol_holds_is_asked_as_a_name() {
    let server = MockServer::start().await;
    for (route, rows) in [
        ("search-symbol", json!([found("ZED.L", "LSE")])),
        (
            "search-name",
            json!([found("ZED.L", "LSE"), found("ZZZ", "NYSE")]),
        ),
    ] {
        Mock::given(path(format!("/stable/{route}")))
            .and(query_param("query", "zed corp"))
            .and(query_param("limit", LISTED))
            .respond_with(ResponseTemplate::new(200).set_body_json(rows))
            .expect(1)
            .mount(&server)
            .await;
    }
    let body = search(&client(&server), &searching("zed corp"))
        .await
        .unwrap();
    assert_eq!(search_rows(&body, SEEN)[0].symbol, "ZZZ");
}

/// `PlanRefused` would have the hub end the product, a symbol's search too.
#[tokio::test]
async fn a_name_search_off_the_plan_leaves_symbols_searched() {
    let server = MockServer::start().await;
    for (route, answer) in [
        (
            "search-symbol",
            ResponseTemplate::new(200).set_body_json(json!([])),
        ),
        ("search-name", text(402, RESTRICTED_BODY)),
    ] {
        Mock::given(path(format!("/stable/{route}")))
            .respond_with(answer)
            .mount(&server)
            .await;
    }
    let got = search(&client(&server), &searching("zed corp")).await;
    assert!(matches!(got, Err(VendorError::NoSource(_))), "{got:?}");
}

#[tokio::test]
async fn one_profile_states_the_instrument_and_its_details() {
    let server = MockServer::start().await;
    Mock::given(path("/stable/profile"))
        .and(query_param("symbol", "ZZZ-B"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([zed()])))
        .expect(1)
        .mount(&server)
        .await;
    let body = profile(&client(&server), &ask(DataProduct::Instrument))
        .await
        .unwrap();

    let row = &instrument_rows(&body, SEEN)[0];
    assert_eq!(
        (row.symbol.as_str(), row.kind.as_deref(), row.tradable),
        ("ZZZ.B", Some("stock"), Some(true))
    );
    assert_eq!(row.listed_date, "2001-02-03".parse().ok());
    let filled: BTreeSet<&str> = row.filled().into_iter().collect();
    assert_fills(
        &FACTS,
        InstrumentClass::Equity,
        DataProduct::Instrument,
        filled,
    );

    let row = &details_rows(&body, SEEN)[0];
    assert_eq!(row.symbol, "ZZZ.B");
    assert_eq!(row.headquarters.as_deref(), Some("Zedville, OH"));
    assert_eq!(row.employees, Some(1200));
    assert_eq!(
        [row.low_52w, row.high_52w, row.dividend_per_share],
        ["5.25", "20.5", "0.4"].map(|figure| figure.parse().ok())
    );
    assert!(row.logo_url.is_some());
    let filled: BTreeSet<&str> = row.filled().into_iter().collect();
    assert_fills(
        &FACTS,
        InstrumentClass::Equity,
        DataProduct::Details,
        filled,
    );
}

#[test]
fn a_flag_names_the_kind_and_a_stock_image_is_no_logo() {
    let of = |changes: Value| {
        let mut profile = zed();
        for (key, value) in changes.as_object().unwrap() {
            profile[key] = value.clone();
        }
        details_rows(&json!({"symbol": "ZZZ", "profile": profile}), SEEN).remove(0)
    };
    assert_eq!(of(json!({"isEtf": true})).kind.as_deref(), Some("etf"));
    assert_eq!(of(json!({"isFund": true})).kind.as_deref(), Some("fund"));
    assert_eq!(of(json!({"defaultImage": true})).logo_url, None);
    let bare = of(json!({"range": "", "fullTimeEmployees": null, "sector": "", "ipoDate": ""}));
    assert_eq!((bare.low_52w, bare.high_52w), (None, None));
    assert_eq!(
        (bare.employees, bare.sector, bare.list_date),
        (None, None, None)
    );
}

#[tokio::test]
async fn a_symbol_fmp_does_not_know_is_no_source() {
    let (_server, c) = answering(ResponseTemplate::new(200).set_body_json(json!([]))).await;
    let got = profile(&c, &ask(DataProduct::Instrument)).await;
    assert!(matches!(got, Err(VendorError::NoSource(_))), "{got:?}");
}
