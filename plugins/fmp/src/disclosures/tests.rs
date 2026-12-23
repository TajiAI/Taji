use std::collections::BTreeSet;

use chrono::NaiveDate;
use taji_brokerage::reference::{
    executive_comp as pays, insider_trades as lines, political_trades as trades,
};
use taji_plugin::vendor::brokerage::read::Filled;
use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass};
use taji_plugin::vendor::{Rows, assert_fills};
use wiremock::matchers::{path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::FmpError;
use crate::source::{FACTS, answer};
use crate::tests::{MONDAY, RESTRICTED_BODY, answering, client, past_limit, sent, text};

const EQUITY: InstrumentClass = InstrumentClass::Equity;

/// 2026-12-21 12:00 in New York, the span's end and the read's own instant.
const NOON: i64 = MONDAY + 17 * 3_600;

const DAY: i64 = 86_400;

/// How FMP's free plan refuses a page past the first.
const ONE_PAGE: &str = "Premium Query Parameter: 'Special Parameters : The values for 'page' can only be 0 under your current subscription";

/// `product` of `item`, or of the market, up to [`NOON`].
fn ask(product: DataProduct, item: Option<&str>, words: &[(&str, &str)]) -> Unit {
    let asked = item.map(|item| item.parse().expect("an item"));
    Unit {
        product,
        class: asked.as_ref().map_or(EQUITY, |item: &crate::Subject| {
            item.class().expect("a class")
        }),
        asked,
        from: None,
        to: Some(NOON),
        limit: None,
        words: (words.iter())
            .map(|(word, value)| ((*word).to_string(), (*value).to_string()))
            .collect(),
        refresh: false,
    }
}

fn ok(rows: &Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(rows)
}

async fn mount(server: &MockServer, route: &str, answer: ResponseTemplate) {
    Mock::given(path(format!("/stable/{route}")))
        .respond_with(answer)
        .mount(server)
        .await;
}

/// The paths and queries `server` heard, sorted: two routes are asked at once.
async fn heard(server: &MockServer) -> Vec<String> {
    let mut heard: Vec<String> = (server.received_requests().await.unwrap().iter())
        .map(|got| {
            let query = got.url.query().map_or(String::new(), |q| format!("?{q}"));
            format!("{}{query}", got.url.path().trim_start_matches("/stable/"))
        })
        .collect();
    heard.sort();
    heard
}

fn day(text: &str) -> Option<NaiveDate> {
    Some(text.parse().expect("a day"))
}

fn dec(text: &str) -> Option<Decimal> {
    Some(text.parse().expect("a figure"))
}

/// The start of the day after `date` in New York.
fn ended(date: &str) -> i64 {
    knowable(None, day(date), 0)
}

fn no_source<T>(got: &Result<T, VendorError>, said: &str) -> bool {
    matches!(got, Err(VendorError::NoSource(why)) if why.contains(said))
}

/// A line of filing `n` filed on `filed`.
fn trade(n: u32, filed: &str) -> Value {
    json!({"symbol": "ZZZ-B", "filingDate": filed, "transactionDate": "2026-12-01",
           "reportingCik": "0000000042", "companyCik": "0000000007",
           "transactionType": "S-Sale", "securitiesOwned": 300, "reportingName": "Sample Pat Q",
           "typeOfOwner": "officer: Chief Widget Officer", "acquisitionOrDisposition": "D",
           "directOrIndirect": "D", "formType": "4", "securitiesTransacted": 100, "price": 12.5,
           "securityName": "Common Stock",
           "url": format!("https://filings.example/7/000000000726{n:06}/0000000007-26-{n:06}-index.htm")})
}

/// [`trade`] with `field` as `value`.
fn with(field: &str, value: Value) -> Value {
    let mut row = trade(1, "2026-12-02");
    row[field] = value;
    row
}

fn insider_of(row: Value) -> insider_trades::Row {
    let mut rows = insider_rows(&json!({"symbol": null, "rows": [row]}), NOON);
    assert_eq!(rows.len(), 1);
    rows.remove(0)
}

#[test]
fn a_line_of_a_filing_fills_every_column_fmp_states() {
    let row = insider_of(trade(1, "2026-12-02"));
    assert_eq!(
        row,
        insider_trades::Row {
            accession: "0000000007-26-000001".into(),
            line: 1,
            issuer_cik: "7".into(),
            symbol: Some("ZZZ.B".into()),
            knowable_utc: ended("2026-12-02"),
            filed: day("2026-12-02"),
            form: "4".into(),
            insider_name: "Sample Pat Q".into(),
            insider_cik: Some("42".into()),
            insider_role: Some("Chief Widget Officer".into()),
            director: Some(false),
            officer: Some(true),
            ten_percent: Some(false),
            date: day("2026-12-01"),
            code: "S".into(),
            kind: Some("sell".into()),
            security: Some("Common Stock".into()),
            shares: dec("-100"),
            price: dec("12.5"),
            value: dec("-1250"),
            owned_after: dec("300"),
            direct: Some(true),
            pct_holdings_change: dec("-25"),
            url: Some(
                "https://filings.example/7/000000000726000001/0000000007-26-000001-index.htm"
                    .into()
            ),
            ..Default::default()
        }
    );
    assert!(lines::to_batch(std::slice::from_ref(&row)).is_ok());
    assert_fills(&FACTS, EQUITY, DataProduct::InsiderTrades, row.filled());
}

#[test]
fn only_a_disposal_is_negative() {
    let bought = insider_of(with("acquisitionOrDisposition", json!("A")));
    assert_eq!((bought.shares, bought.value), (dec("100"), dec("1250")));
    assert_eq!(bought.pct_holdings_change, dec("50"));
    let given = insider_of(with("price", json!(0)));
    assert_eq!((given.price, given.value), (None, None), "0 is no price");
    assert_eq!(given.shares, dec("-100"));
}

#[test]
fn an_owners_words_are_its_flags_and_its_title_is_the_rest() {
    // The words, then the role, and whether a director, officer or 10% owner.
    for (stated, role, flags) in [
        (
            "director, 10 percent owner, officer: SVP, Chief of X",
            "SVP, Chief of X",
            [true, true, true],
        ),
        ("officer: CFO", "CFO", [false, true, false]),
        (
            "director, other: Trustee, Zed Trust",
            "Trustee, Zed Trust",
            [true, false, false],
        ),
        (
            "director, 10 percent owner",
            "Director",
            [true, false, true],
        ),
        ("10 percent owner", "10% owner", [false, false, true]),
        ("officer: ", "Other", [false, true, false]),
        ("officer", "Other", [false, true, false]),
        ("other: ", "Other", [false, false, false]),
    ] {
        let row = insider_of(with("typeOfOwner", json!(stated)));
        assert_eq!(row.insider_role.as_deref(), Some(role), "{stated}");
        assert_eq!(
            [row.director, row.officer, row.ten_percent],
            flags.map(Some),
            "{stated}"
        );
    }
    let unstated = insider_of(with("typeOfOwner", json!("")));
    assert_eq!(unstated.insider_role.as_deref(), Some("Other"));
    assert_eq!(
        [unstated.director, unstated.officer, unstated.ten_percent],
        [None; 3]
    );
}

#[test]
fn a_code_is_the_types_first_letter_and_an_empty_type_has_none() {
    for (stated, code, kind) in [
        ("P-Purchase", "P", "buy"),
        ("M-Exempt", "M", "exercise"),
        ("F-InKind", "F", "tax"),
        ("", "", "other"),
    ] {
        let row = insider_of(with("transactionType", json!(stated)));
        assert_eq!(
            (row.code.as_str(), row.kind.as_deref()),
            (code, Some(kind)),
            "{stated}"
        );
    }
}

#[test]
fn a_holding_is_direct_indirect_or_unstated() {
    for (stated, direct) in [("D", Some(true)), ("I", Some(false)), ("", None)] {
        let row = insider_of(with("directOrIndirect", json!(stated)));
        assert_eq!(row.direct, direct, "{stated}");
    }
}

#[test]
fn a_line_with_no_accession_is_no_row() {
    let rows = [json!(""), json!("https://filings.example/7/"), Value::Null];
    let rows = rows.map(|url| with("url", url));
    let body = json!({"symbol": null, "rows": rows});
    assert!(insider_rows(&body, NOON).is_empty());
}

#[test]
fn a_filing_of_today_is_known_when_seen() {
    let body = json!({"symbol": "ZZZ.B", "rows": [trade(2, "2026-12-21"), trade(1, "2026-12-18")]});
    let known: Vec<i64> = (insider_rows(&body, NOON).iter())
        .map(|row| row.knowable_utc)
        .collect();
    assert_eq!(known, [NOON, ended("2026-12-18")]);
}

/// A full page of one filing, then the rest of it and an older one.
#[tokio::test]
async fn a_stocks_lines_count_on_across_pages_and_a_short_page_is_the_last() {
    let server = MockServer::start().await;
    let full = vec![trade(2, "2026-12-02"); TRADES as usize];
    let short = [
        trade(2, "2026-12-02"),
        trade(1, "2026-12-01"),
        trade(1, "2026-12-01"),
    ];
    for (page, rows) in [("0", json!(full)), ("1", json!(short))] {
        Mock::given(path("/stable/insider-trading/search"))
            .and(query_param("symbol", "ZZZ-B"))
            .and(query_param("limit", "1000"))
            .and(query_param("page", page))
            .respond_with(ok(&rows))
            .expect(1)
            .mount(&server)
            .await;
    }
    let asked = ask(DataProduct::InsiderTrades, Some("equity:ZZZ.B"), &[]);
    let body = answer(&client(&server), &asked).await.unwrap();
    assert_eq!(body["symbol"], "ZZZ.B", "the kernel's summary is by it");
    let rows = insider_rows(&body, NOON);
    let lines: Vec<_> = (rows[998..].iter())
        .map(|row| (row.accession.as_str(), row.line))
        .collect();
    assert_eq!(
        lines,
        [
            ("0000000007-26-000002", 999),
            ("0000000007-26-000002", 1000),
            ("0000000007-26-000002", 1001),
            ("0000000007-26-000001", 1),
            ("0000000007-26-000001", 2),
        ]
    );
    assert_eq!(sent(&server).await, 2);
}

#[tokio::test]
async fn pages_stop_at_the_spans_start_and_rows_keep_to_its_days() {
    let mut rows = vec![trade(5, "2026-12-15"); TRADES as usize];
    rows[0] = trade(6, "2026-12-16");
    rows[998] = trade(4, "2026-12-10");
    rows[999] = trade(3, "2026-12-09");
    let (server, c) = answering(ok(&json!(rows))).await;
    // Both ends midnight in New York: the 10th to the 15th.
    let asked = Unit {
        from: Some(ended("2026-12-09")),
        to: Some(ended("2026-12-15")),
        ..ask(DataProduct::InsiderTrades, Some("equity:ZZZ.B"), &[])
    };
    let body = answer(&c, &asked).await.unwrap();
    assert_eq!(sent(&server).await, 1);
    let days: BTreeSet<_> = (insider_rows(&body, NOON).iter())
        .filter_map(|row| row.filed)
        .collect();
    assert_eq!(
        days.into_iter().map(Some).collect::<Vec<_>>(),
        [day("2026-12-10"), day("2026-12-15")]
    );
}

#[tokio::test]
async fn without_a_from_a_stocks_trades_go_back_a_year() {
    let rows = json!([trade(2, "2025-12-21"), trade(1, "2025-12-20")]);
    let (_server, c) = answering(ok(&rows)).await;
    let asked = ask(DataProduct::InsiderTrades, Some("equity:ZZZ.B"), &[]);
    let rows = insider_rows(&answer(&c, &asked).await.unwrap(), NOON);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].filed, day("2025-12-21"));
}

/// The free plan: `limit` learned at page 0, page 1 refused, page 0 kept.
#[tokio::test]
async fn a_refused_second_page_keeps_the_first() {
    let server = MockServer::start().await;
    let first = json!([trade(2, "2026-12-02"), trade(1, "2026-12-01")]);
    Mock::given(query_param("page", "1"))
        .respond_with(text(402, ONE_PAGE))
        .mount(&server)
        .await;
    Mock::given(query_param("limit", "2"))
        .respond_with(ok(&first))
        .mount(&server)
        .await;
    mount(&server, "insider-trading/search", past_limit(2)).await;
    let c = client(&server);
    let asked = ask(DataProduct::InsiderTrades, Some("equity:ZZZ.B"), &[]);
    let body = answer(&c, &asked).await.unwrap();
    assert_eq!(insider_rows(&body, NOON).len(), 2);
    let search = |limit: u32, page: u32| {
        format!("insider-trading/search?symbol=ZZZ-B&page={page}&limit={limit}")
    };
    assert_eq!(
        heard(&server).await,
        [search(1000, 0), search(2, 0), search(2, 1)]
    );
}

#[tokio::test]
async fn pages_end_at_five_and_any_other_failure_is_the_asks() {
    let full = json!([trade(1, "2026-12-01")]);
    let (server, c) = answering(ok(&full)).await;
    let got = c.paged("/stable/senate-latest", &[], 1, |_| false).await;
    let (rows, more) = got.unwrap();
    assert_eq!((rows.len(), more, sent(&server).await), (5, true, 5));

    let server = MockServer::start().await;
    Mock::given(query_param("page", "0"))
        .respond_with(ok(&full))
        .mount(&server)
        .await;
    mount(&server, "senate-latest", text(429, "")).await;
    let got = client(&server)
        .paged("/stable/senate-latest", &[], 1, |_| false)
        .await;
    assert!(
        matches!(got, Err(FmpError::RateLimited { .. })),
        "a hole is not an end: {got:?}"
    );

    let (_server, c) = answering(text(402, ONE_PAGE)).await;
    let got = c.paged("/stable/senate-latest", &[], 1, |_| false).await;
    assert!(matches!(got, Err(FmpError::NoSource(_))), "{got:?}");
}

#[tokio::test]
async fn an_insider_is_read_by_cik_and_the_market_by_its_latest() {
    let (server, c) = answering(ok(&json!([trade(1, "2026-12-02")]))).await;
    for (words, limit) in [
        (&[("insider", "42")][..], None),
        (&[], None),
        (&[], Some(7)),
    ] {
        let asked = Unit {
            limit,
            ..ask(DataProduct::InsiderTrades, None, words)
        };
        let body = answer(&c, &asked).await.unwrap();
        assert!(body["symbol"].is_null(), "no one stock to sum up");
        assert_eq!(
            insider_rows(&body, NOON)[0].symbol.as_deref(),
            Some("ZZZ.B")
        );
    }
    let expected = [
        "insider-trading/latest?limit=100",
        "insider-trading/latest?limit=7",
        "insider-trading/search?reportingCik=0000000042&page=0&limit=1000",
    ];
    assert_eq!(heard(&server).await, expected);
    let unread = ask(DataProduct::InsiderTrades, None, &[("insider", "Pat")]);
    let got = answer(&c, &unread).await;
    assert!(matches!(got, Err(VendorError::Ask(_))), "{got:?}");
    assert_eq!(sent(&server).await, 3, "unsent");
}

/// `PlanRefused` would have the hub end the product, the market's route too.
#[tokio::test]
async fn a_route_off_the_plan_is_no_source_and_the_markets_is_still_served() {
    let server = MockServer::start().await;
    for route in ["insider-trading/search", "senate-trades", "house-trades"] {
        mount(&server, route, text(402, RESTRICTED_BODY)).await;
    }
    let trades = json!([trade(1, "2026-12-02")]);
    mount(&server, "insider-trading/latest", ok(&trades)).await;
    let disclosed = json!([disclosure("2026-12-02")]);
    for route in ["senate-latest", "house-latest"] {
        mount(&server, route, ok(&disclosed)).await;
    }
    let c = client(&server);
    for (product, rows) in [
        (DataProduct::InsiderTrades, 1),
        (DataProduct::PoliticalTrades, 2),
    ] {
        let got = answer(&c, &ask(product, Some("equity:ZZZ.B"), &[])).await;
        assert!(no_source(&got, RESTRICTED_BODY), "{got:?}");
        let latest = answer(&c, &ask(product, None, &[])).await.unwrap();
        assert_eq!(latest["rows"].as_array().unwrap().len(), rows);
    }
}

fn disclosure(disclosed: &str) -> Value {
    json!({"symbol": "ZZZ-B", "disclosureDate": disclosed, "transactionDate": "2026-11-20",
           "firstName": " Avery ", "lastName": "Example", "office": "Avery Example",
           "district": "ZZ", "owner": "Self", "assetDescription": "Zed Corp",
           "assetType": "Stock", "type": "Sale (Partial)", "amount": "$1,001 - $15,000",
           "comment": "", "link": "https://disclosures.example/1"})
}

#[test]
fn a_disclosed_trade_fills_every_column_fmp_states() {
    let mut stated = disclosure("2026-12-02");
    stated["chamber"] = "senate".into();
    let mut bare = disclosure("2026-12-21");
    for field in ["symbol", "assetType", "amount", "firstName"] {
        bare[field] = "".into();
    }
    let body = json!({"symbol": null, "rows": [stated, bare]});
    let rows = political_rows(&body, NOON);
    assert_eq!(
        rows[0],
        political_trades::Row {
            politician: "Avery Example".into(),
            chamber: Some("senate".into()),
            symbol: Some("ZZZ.B".into()),
            knowable_utc: ended("2026-12-02"),
            filed: day("2026-12-02"),
            date: day("2026-11-20"),
            kind: Some("sell".into()),
            asset: Some("Stock".into()),
            amount_min: dec("1001"),
            amount_max: dec("15000"),
            source: Some("https://disclosures.example/1".into()),
            ..Default::default()
        }
    );
    assert_eq!(rows[1].politician, "Example");
    assert_eq!((&rows[1].symbol, &rows[1].asset), (&None, &None));
    assert_eq!(
        rows[1].knowable_utc, NOON,
        "disclosed today, known when seen"
    );
    assert!(trades::to_batch(&rows).is_ok());
    let filled = rows.iter().flat_map(Filled::filled);
    assert_fills(&FACTS, EQUITY, DataProduct::PoliticalTrades, filled);
}

#[test]
fn an_amount_is_a_range_an_open_top_or_one_figure() {
    for (stated, low, high) in [
        ("$1,001 - $15,000", dec("1001"), dec("15000")),
        ("Over $50,000,000", dec("50000000"), None),
        ("$50,000,001 +", dec("50000001"), None),
        ("$12,345.67", dec("12345.67"), dec("12345.67")),
        ("$1,001 -", None, None),
        ("Unknown", None, None),
        ("", None, None),
    ] {
        assert_eq!(amount(stated), (low, high), "{stated}");
    }
}

#[tokio::test]
async fn both_chambers_are_one_answer_newest_disclosure_first() {
    let server = MockServer::start().await;
    let senate = json!([
        disclosure("2026-12-16"),
        disclosure("2026-12-14"),
        disclosure("2026-12-01")
    ]);
    let house = json!([disclosure("2026-12-15"), disclosure("2026-12-13")]);
    mount(&server, "senate-trades", ok(&senate)).await;
    mount(&server, "house-trades", ok(&house)).await;
    let asked = Unit {
        from: Some(NOON - 10 * DAY),
        ..ask(DataProduct::PoliticalTrades, Some("equity:ZZZ.B"), &[])
    };
    let body = answer(&client(&server), &asked).await.unwrap();
    assert_eq!(body["symbol"], "ZZZ.B");
    let rows = political_rows(&body, NOON);
    let got: Vec<_> = (rows.iter())
        .map(|row| (row.chamber.as_deref().unwrap(), row.filed))
        .collect();
    assert_eq!(
        got,
        [
            ("senate", day("2026-12-16")),
            ("house", day("2026-12-15")),
            ("senate", day("2026-12-14")),
            ("house", day("2026-12-13")),
        ]
    );
}

#[tokio::test]
async fn either_chambers_refusal_is_the_asks() {
    for refused in ["senate-trades", "house-trades"] {
        let server = MockServer::start().await;
        mount(&server, refused, text(402, RESTRICTED_BODY)).await;
        for route in ["senate-trades", "house-trades"] {
            mount(&server, route, ok(&json!([disclosure("2026-12-02")]))).await;
        }
        let asked = ask(DataProduct::PoliticalTrades, Some("equity:ZZZ.B"), &[]);
        let got = answer(&client(&server), &asked).await;
        assert!(no_source(&got, RESTRICTED_BODY), "{refused}: {got:?}");
    }
}

#[tokio::test]
async fn a_member_is_asked_by_last_name_and_a_stock_over_a_member() {
    let member = [("politician", "Avery B. Example")];
    for (item, words, routes) in [
        (
            None,
            &member[..],
            [
                "house-trades-by-name?name=Example",
                "senate-trades-by-name?name=Example",
            ],
        ),
        (
            Some("equity:ZZZ.B"),
            &member,
            ["house-trades?symbol=ZZZ-B", "senate-trades?symbol=ZZZ-B"],
        ),
        (
            None,
            &[],
            [
                "house-latest?page=0&limit=100",
                "senate-latest?page=0&limit=100",
            ],
        ),
    ] {
        let (server, c) = answering(ok(&json!([]))).await;
        let asked = ask(DataProduct::PoliticalTrades, item, words);
        answer(&c, &asked).await.unwrap();
        assert_eq!(heard(&server).await, routes);
    }
}

/// Without a `from` the ask's `limit` is the latest page alone; with one, the
/// pages go back to it.
#[tokio::test]
async fn the_latest_disclosures_page_back_to_the_spans_start() {
    let server = MockServer::start().await;
    for (page, date) in [("0", "2026-12-18"), ("1", "2026-12-10")] {
        Mock::given(query_param("page", page))
            .and(query_param("limit", "2"))
            .respond_with(ok(&json!([disclosure(date), disclosure(date)])))
            .mount(&server)
            .await;
    }
    let c = client(&server);
    let latest = Unit {
        limit: Some(2),
        ..ask(DataProduct::PoliticalTrades, None, &[])
    };
    answer(&c, &latest).await.unwrap();
    assert_eq!(sent(&server).await, 2);
    let since = Unit {
        from: Some(NOON - 7 * DAY),
        ..latest
    };
    let body = answer(&c, &since).await.unwrap();
    assert_eq!(sent(&server).await, 6);
    assert_eq!(body["rows"].as_array().unwrap().len(), 4);
}

/// Pages that stop short of the span's start say how far back they go; a span
/// before all of them is the next provider's, for an empty answer reads as none.
#[tokio::test]
async fn latest_pages_short_of_the_span_say_so_and_before_it_are_no_source() {
    let server = MockServer::start().await;
    let filled = json!(vec![disclosure("2026-12-16"); 2]);
    for route in ["senate-latest", "house-latest"] {
        mount(&server, route, ok(&filled)).await;
    }
    let trades = json!([trade(2, "2026-12-16"), trade(1, "2026-12-16")]);
    mount(&server, "insider-trading/latest", ok(&trades)).await;
    let c = client(&server);
    for product in [DataProduct::PoliticalTrades, DataProduct::InsiderTrades] {
        let latest = Unit {
            limit: Some(2),
            ..ask(product, None, &[])
        };
        let body = answer(&c, &latest).await.unwrap();
        assert!(body.get("error").is_none(), "the latest is all it asks");
        let since = Unit {
            from: Some(NOON - 30 * DAY),
            ..latest.clone()
        };
        let body = answer(&c, &since).await.unwrap();
        let said = body["error"].as_str().expect("how far back they go");
        assert!(said.contains("2026-12-16"), "{said}");
        for from in [None, Some(NOON - 30 * DAY)] {
            let before = Unit {
                from,
                to: Some(NOON - 20 * DAY),
                ..latest.clone()
            };
            let got = answer(&c, &before).await;
            assert!(no_source(&got, "2026-12-16"), "{got:?}");
        }
    }
}

/// A page asked past what FMP answers whole would read as the last one.
#[tokio::test]
async fn a_long_ask_of_the_latest_disclosures_goes_out_a_page_at_a_time() {
    let (server, client) = answering(ok(&json!([]))).await;
    let long = Unit {
        limit: Some(5_000),
        ..ask(DataProduct::PoliticalTrades, None, &[])
    };
    answer(&client, &long).await.unwrap();
    for asked in heard(&server).await {
        assert!(asked.ends_with("page=0&limit=250"), "{asked}");
    }
}

fn pay(accepted: &str, name: &str) -> Value {
    json!({"cik": "0000000007", "symbol": "ZZZ-B", "companyName": "Zed Corp",
           "filingDate": accepted.get(..10), "acceptedDate": accepted, "nameAndPosition": name,
           "year": 2025, "salary": 1_000, "bonus": 0, "stockAward": 2_000, "optionAward": 300,
           "incentivePlanCompensation": 40, "allOtherCompensation": 5, "total": 3_345,
           "link": "https://filings.example/7/000000000726000009/0000000007-26-000009-index.htm"})
}

#[test]
fn a_years_pay_fills_every_column_and_a_zero_is_a_blank() {
    let named = pay("2026-04-10 16:30:00", "Pat Q. Sample Chief Widget Officer");
    let mut bonus = pay("2026-04-10 16:30:00", "Chief Widget Officer");
    bonus["bonus"] = 60.into();
    let body = json!({"symbol": "ZZZ.B", "rows": [named, bonus]});
    let rows = comp_rows(&body, NOON);
    assert_eq!(
        rows[0],
        executive_comp::Row {
            accession: "0000000007-26-000009".into(),
            symbol: "ZZZ.B".into(),
            knowable_utc: accepted_utc("2026-04-10 16:30:00").unwrap(),
            filed: day("2026-04-10"),
            year: Some(2025),
            name: "Pat Q. Sample".into(),
            title: Some("Chief Widget Officer".into()),
            salary: dec("1000"),
            bonus: None,
            stock_awards: dec("2000"),
            option_awards: dec("300"),
            non_equity: dec("40"),
            other: dec("5"),
            total: dec("3345"),
            ..Default::default()
        }
    );
    assert_eq!(
        (rows[1].name.as_str(), &rows[1].title, rows[1].bonus),
        ("Chief Widget Officer", &None, dec("60")),
        "a cell naming no one is kept whole"
    );
    assert!(pays::to_batch(&rows).is_ok());
    let filled = rows.iter().flat_map(Filled::filled);
    assert_fills(&FACTS, EQUITY, DataProduct::ExecutiveComp, filled);
}

#[tokio::test]
async fn pay_is_of_the_proxies_known_inside_the_span() {
    let rows = json!([
        pay("2026-12-21 12:00:00", "Pat Sample"),
        pay("2026-12-21 11:59:59", "Pat Sample"),
        pay("2021-12-21 12:00:00", "Pat Sample"),
        pay("2021-12-21 11:59:59", "Pat Sample"),
    ]);
    let (server, c) = answering(ok(&rows)).await;
    let five_years = ask(DataProduct::ExecutiveComp, Some("equity:ZZZ.B"), &[]);
    let since = Unit {
        from: Some(NOON - DAY),
        ..five_years.clone()
    };
    for (asked, known) in [
        (
            five_years,
            vec!["2026-12-21 11:59:59", "2021-12-21 12:00:00"],
        ),
        (since, vec!["2026-12-21 11:59:59"]),
    ] {
        let body = answer(&c, &asked).await.unwrap();
        let got: Vec<_> = (body["rows"].as_array().unwrap().iter())
            .map(|row| row["acceptedDate"].as_str().unwrap())
            .collect();
        assert_eq!(got, known);
    }
    let route = "governance-executive-compensation?symbol=ZZZ-B";
    assert_eq!(heard(&server).await, [route; 2]);
}

#[tokio::test]
async fn pay_off_the_plan_ends_its_product() {
    let (_server, c) = answering(text(402, RESTRICTED_BODY)).await;
    let asked = ask(DataProduct::ExecutiveComp, Some("equity:ZZZ.B"), &[]);
    let got = answer(&c, &asked).await;
    assert!(matches!(got, Err(VendorError::PlanRefused(_))), "{got:?}");
}

#[tokio::test]
async fn each_index_is_its_own_route_and_a_member_is_spelled_as_taji_does() {
    let rows = json!([
        {"symbol": "BRK-B", "name": "Zed Holdings", "sector": "Widgets", "cik": "0000000007"},
        {"symbol": "ZZZ", "name": "", "sector": ""},
        {"symbol": "", "name": "No One"},
    ]);
    let (server, c) = answering(ok(&rows)).await;
    let before = now();
    for item in ["index:$DJI", "index:$NDX", "index:$SPX"] {
        let asked = ask(DataProduct::Constituents, Some(item), &[]);
        let body = answer(&c, &asked).await.unwrap();
        let Rows::Constituents(rows) = (FACTS.rows)(DataProduct::Constituents, &body, 0) else {
            panic!("not members");
        };
        let symbols: Vec<_> = rows.iter().map(|row| row.symbol.as_str()).collect();
        assert_eq!(symbols, ["BRK.B", "ZZZ"]);
        assert_eq!(rows[0].name.as_deref(), Some("Zed Holdings"));
        assert!((before..=now()).contains(&rows[0].knowable_utc));
        assert_fills(
            &FACTS,
            InstrumentClass::Index,
            DataProduct::Constituents,
            rows[0].filled(),
        );
    }
    let routes = [
        "dowjones-constituent",
        "nasdaq-constituent",
        "sp500-constituent",
    ];
    assert_eq!(heard(&server).await, routes);
}

#[tokio::test]
async fn an_index_fmp_lists_no_members_of_is_no_source_unsent() {
    let (server, c) = answering(ok(&json!([]))).await;
    let asked = ask(DataProduct::Constituents, Some("index:$RUT"), &[]);
    let got = answer(&c, &asked).await;
    assert!(no_source(&got, "$SPX, $NDX, $DJI, not $RUT"), "{got:?}");
    assert_eq!(sent(&server).await, 0);
}

#[tokio::test]
async fn an_index_off_the_plan_leaves_the_others_on() {
    let server = MockServer::start().await;
    mount(&server, "sp500-constituent", text(402, RESTRICTED_BODY)).await;
    let c = client(&server);
    let asked = ask(DataProduct::Constituents, Some("index:$SPX"), &[]);
    let got = answer(&c, &asked).await;
    assert!(no_source(&got, RESTRICTED_BODY), "{got:?}");
}

/// A holding of `etf/holdings`, FMP's fields with made-up figures.
fn holding(asset: &str, name: &str, weight: f64) -> Value {
    json!({"symbol": "SIMF", "asset": asset, "name": name, "isin": "US0000000AA0",
           "securityCusip": "0000000AA", "sharesNumber": 1000, "weightPercentage": weight,
           "marketValue": 12500.5, "updatedAt": "2026-12-21 08:00:00"})
}

#[tokio::test]
async fn a_funds_us_listed_holdings_are_its_members_and_cash_and_foreign_ones_are_not() {
    let rows = json!([
        holding("EXC-B", "Example Chips", 9.25),
        holding("", "US DOLLAR", 0.5),
        holding("EXA.L", "Example PLC", 3.0),
        holding("SMPL", "", 0.000005),
    ]);
    let (server, c) = answering(ok(&rows)).await;
    let before = now();
    let asked = ask(DataProduct::Constituents, Some("equity:SIMF"), &[]);
    let body = answer(&c, &asked).await.unwrap();
    let Rows::Constituents(rows) = (FACTS.rows)(DataProduct::Constituents, &body, 0) else {
        panic!("not members");
    };
    let read: Vec<_> = (rows.iter())
        .map(|row| (row.symbol.as_str(), row.name.as_deref(), row.weight))
        .collect();
    assert_eq!(
        read,
        [
            ("EXC.B", Some("Example Chips"), dec("9.25")),
            ("SMPL", None, dec("0.000005")),
        ]
    );
    assert!((before..=now()).contains(&rows[0].knowable_utc));
    assert_fills(
        &FACTS,
        EQUITY,
        DataProduct::Constituents,
        rows.iter().flat_map(Filled::filled),
    );
    assert_eq!(heard(&server).await, ["etf/holdings?symbol=SIMF"]);
}

#[tokio::test]
async fn a_stock_and_a_fund_of_none_listed_here_are_no_source() {
    for rows in [
        json!([]),
        json!([
            holding("", "EXAMPLE CORP 2031", 0.75),
            holding("EXA.L", "Example PLC", 3.0)
        ]),
    ] {
        let (_server, c) = answering(ok(&rows)).await;
        let asked = ask(DataProduct::Constituents, Some("equity:ZZZ.B"), &[]);
        let got = answer(&c, &asked).await;
        assert!(no_source(&got, "no US-listed holding of ZZZ.B"), "{got:?}");
    }
}

#[tokio::test]
async fn funds_off_the_plan_leave_indices_on() {
    let server = MockServer::start().await;
    mount(&server, "etf/holdings", text(402, RESTRICTED_BODY)).await;
    let c = client(&server);
    let asked = ask(DataProduct::Constituents, Some("equity:SIMF"), &[]);
    let got = answer(&c, &asked).await;
    assert!(no_source(&got, RESTRICTED_BODY), "{got:?}");
}
