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
    heard_since(server, 0).await
}

/// [`heard`], past the first `before`.
async fn heard_since(server: &MockServer, before: usize) -> Vec<String> {
    let mut heard: Vec<String> = (server.received_requests().await.unwrap().iter())
        .skip(before)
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
fn a_line_with_an_accession_is_a_row_of_every_column_read_as_fmp_means_it() {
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

    let body = json!({"symbol": "ZZZ.B", "rows": [trade(2, "2026-12-21"), trade(1, "2026-12-18")]});
    let known: Vec<i64> = (insider_rows(&body, NOON).iter())
        .map(|row| row.knowable_utc)
        .collect();
    assert_eq!(
        known,
        [NOON, ended("2026-12-18")],
        "a filing of today is known when seen"
    );

    for url in [json!(""), json!("https://filings.example/7/"), Value::Null] {
        let body = json!({"symbol": null, "rows": [with("url", url.clone())]});
        assert!(insider_rows(&body, NOON).is_empty(), "no accession: {url}");
    }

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

    // A code is the type's first letter.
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
            "type {stated:?}"
        );
    }
    for (stated, direct) in [("D", Some(true)), ("I", Some(false)), ("", None)] {
        let row = insider_of(with("directOrIndirect", json!(stated)));
        assert_eq!(row.direct, direct, "holding {stated:?}");
    }

    let bought = insider_of(with("acquisitionOrDisposition", json!("A")));
    assert_eq!(
        (bought.shares, bought.value),
        (dec("100"), dec("1250")),
        "only a disposal is negative"
    );
    assert_eq!(bought.pct_holdings_change, dec("50"));
    let given = insider_of(with("price", json!(0)));
    assert_eq!((given.price, given.value), (None, None), "0 is no price");
    assert_eq!(given.shares, dec("-100"));
}

#[tokio::test]
async fn a_stocks_pages_go_to_a_short_one_or_the_spans_start_a_filings_lines_counting_on() {
    let full = vec![trade(2, "2026-12-02"); TRADES as usize];
    let short = vec![
        trade(2, "2026-12-02"),
        trade(1, "2026-12-01"),
        trade(1, "2026-12-01"),
    ];
    let mut spanning = vec![trade(5, "2026-12-15"); TRADES as usize];
    spanning[0] = trade(6, "2026-12-16");
    spanning[998] = trade(4, "2026-12-10");
    spanning[999] = trade(3, "2026-12-09");
    let year = vec![trade(2, "2025-12-21"), trade(1, "2025-12-20")];
    // Each filing kept: its number, its day and how many lines of it.
    for (case, pages, from, to, kept) in [
        (
            "a full page of one filing, then the rest of it and an older one",
            vec![full, short],
            None,
            NOON,
            vec![(2, "2026-12-02", 1001_i64), (1, "2026-12-01", 2)],
        ),
        (
            // Both ends midnight in New York.
            "the 10th to the 15th",
            vec![spanning],
            Some(ended("2026-12-09")),
            ended("2026-12-15"),
            vec![(5, "2026-12-15", 997), (4, "2026-12-10", 1)],
        ),
        (
            "no from: a year back",
            vec![year],
            None,
            NOON,
            vec![(2, "2025-12-21", 1)],
        ),
    ] {
        let server = MockServer::start().await;
        for (page, rows) in pages.iter().enumerate() {
            Mock::given(path("/stable/insider-trading/search"))
                .and(query_param("symbol", "ZZZ-B"))
                .and(query_param("limit", "1000"))
                .and(query_param("page", page.to_string()))
                .respond_with(ok(&json!(rows)))
                .expect(1)
                .mount(&server)
                .await;
        }
        let asked = Unit {
            from,
            to: Some(to),
            ..ask(DataProduct::InsiderTrades, Some("equity:ZZZ.B"), &[])
        };
        let body = answer(&client(&server), &asked).await.unwrap();
        assert_eq!(sent(&server).await, pages.len(), "{case}");
        assert_eq!(body["symbol"], "ZZZ.B", "the kernel's summary is by it");
        let lines: Vec<_> = (insider_rows(&body, NOON).into_iter())
            .map(|row| (row.accession, row.filed, row.line))
            .collect();
        let want: Vec<_> = (kept.into_iter())
            .flat_map(|(n, filed, count)| {
                (1..=count).map(move |line| (format!("0000000007-26-{n:06}"), day(filed), line))
            })
            .collect();
        assert_eq!(lines, want, "{case}");
    }
}

#[tokio::test]
async fn pages_end_at_five_or_at_one_the_plan_refuses_and_any_other_failure_is_the_asks() {
    let full = json!([trade(1, "2026-12-01")]);
    let (server, c) = answering(ok(&full)).await;
    let got = c.paged("/stable/senate-latest", &[], 1, |_| false).await;
    let (rows, more) = got.unwrap();
    assert_eq!((rows.len(), more, sent(&server).await), (5, true, 5));

    // The free plan: `limit` learned at page 0, page 1 refused, page 0 kept.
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
    let asked = ask(DataProduct::InsiderTrades, Some("equity:ZZZ.B"), &[]);
    let body = answer(&client(&server), &asked).await.unwrap();
    assert_eq!(insider_rows(&body, NOON).len(), 2, "the first page is kept");
    let search = |limit: u32, page: u32| {
        format!("insider-trading/search?symbol=ZZZ-B&page={page}&limit={limit}")
    };
    assert_eq!(
        heard(&server).await,
        [search(1000, 0), search(2, 0), search(2, 1)]
    );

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

/// `PlanRefused` has the hub end the product: pay has no route but the one,
/// and each of the others does.
#[tokio::test]
async fn a_route_off_the_plan_ends_pay_and_is_no_source_of_a_product_with_another() {
    let server = MockServer::start().await;
    for route in [
        "insider-trading/search",
        "senate-trades",
        "house-trades",
        "sp500-constituent",
        "etf/holdings",
        "governance-executive-compensation",
    ] {
        mount(&server, route, text(402, RESTRICTED_BODY)).await;
    }
    let trades = json!([trade(1, "2026-12-02")]);
    mount(&server, "insider-trading/latest", ok(&trades)).await;
    let disclosed = json!([disclosure("2026-12-02")]);
    for route in ["senate-latest", "house-latest"] {
        mount(&server, route, ok(&disclosed)).await;
    }
    let c = client(&server);
    // The item off the plan, and how many rows of the market's are still served.
    for (product, item, latest) in [
        (DataProduct::InsiderTrades, "equity:ZZZ.B", Some(1)),
        (DataProduct::PoliticalTrades, "equity:ZZZ.B", Some(2)),
        (DataProduct::Constituents, "index:$SPX", None),
        (DataProduct::Constituents, "equity:SIMF", None),
    ] {
        let got = answer(&c, &ask(product, Some(item), &[])).await;
        assert!(
            no_source(&got, RESTRICTED_BODY),
            "{product:?} {item}: {got:?}"
        );
        if let Some(rows) = latest {
            let latest = answer(&c, &ask(product, None, &[])).await.unwrap();
            assert_eq!(
                latest["rows"].as_array().unwrap().len(),
                rows,
                "{product:?}"
            );
        }
    }
    let pay = ask(DataProduct::ExecutiveComp, Some("equity:ZZZ.B"), &[]);
    let got = answer(&c, &pay).await;
    assert!(matches!(got, Err(VendorError::PlanRefused(_))), "{got:?}");
}

fn disclosure(disclosed: &str) -> Value {
    json!({"symbol": "ZZZ-B", "disclosureDate": disclosed, "transactionDate": "2026-11-20",
           "firstName": " Avery ", "lastName": "Example", "office": "Avery Example",
           "district": "ZZ", "owner": "Self", "assetDescription": "Zed Corp",
           "assetType": "Stock", "type": "Sale (Partial)", "amount": "$1,001 - $15,000",
           "comment": "", "link": "https://disclosures.example/1"})
}

#[test]
fn a_disclosed_trade_fills_every_column_its_amount_a_range_an_open_top_or_one_figure() {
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
async fn both_chambers_are_one_answer_newest_disclosure_first_and_eithers_refusal_is_the_asks() {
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
async fn trades_are_asked_by_the_stock_else_the_person_else_a_page_of_the_markets_latest() {
    use DataProduct::{InsiderTrades, PoliticalTrades};
    let (server, c) = answering(ok(&json!([trade(1, "2026-12-02")]))).await;
    let member = [("politician", "Avery B. Example")];
    for (product, item, words, limit, routes) in [
        (
            InsiderTrades,
            None,
            &[("insider", "42")][..],
            None,
            &["insider-trading/search?reportingCik=0000000042&page=0&limit=1000"][..],
        ),
        (
            InsiderTrades,
            None,
            &[],
            None,
            &["insider-trading/latest?limit=100"],
        ),
        (
            InsiderTrades,
            None,
            &[],
            Some(7),
            &["insider-trading/latest?limit=7"],
        ),
        (
            PoliticalTrades,
            None,
            &member,
            None,
            &[
                "house-trades-by-name?name=Example",
                "senate-trades-by-name?name=Example",
            ],
        ),
        (
            PoliticalTrades,
            Some("equity:ZZZ.B"),
            &member,
            None,
            &["house-trades?symbol=ZZZ-B", "senate-trades?symbol=ZZZ-B"],
        ),
        (
            PoliticalTrades,
            None,
            &[],
            None,
            &[
                "house-latest?page=0&limit=100",
                "senate-latest?page=0&limit=100",
            ],
        ),
        // The kernel keeps the kinds asked, so `limit` sizes no page of them.
        (
            InsiderTrades,
            None,
            &[("kinds", "buy")],
            Some(7),
            &["insider-trading/latest?limit=100"],
        ),
        (
            PoliticalTrades,
            None,
            &[("kinds", "buy")],
            Some(7),
            &[
                "house-latest?page=0&limit=250",
                "senate-latest?page=0&limit=250",
            ],
        ),
        // A page asked past what FMP answers whole would read as the last one.
        (
            PoliticalTrades,
            None,
            &[],
            Some(5_000),
            &[
                "house-latest?page=0&limit=250",
                "senate-latest?page=0&limit=250",
            ],
        ),
    ] {
        let before = sent(&server).await;
        let asked = Unit {
            limit,
            ..ask(product, item, words)
        };
        let body = answer(&c, &asked).await.unwrap();
        assert_eq!(
            heard_since(&server, before).await,
            routes,
            "{words:?} {limit:?}"
        );
        let one = item.map(|_| "ZZZ.B");
        assert_eq!(body["symbol"].as_str(), one, "one stock alone to sum up");
        if product == InsiderTrades {
            let rows = insider_rows(&body, NOON);
            assert_eq!(rows[0].symbol.as_deref(), Some("ZZZ.B"), "{routes:?}");
        }
    }

    for name in [
        "Sam Q Sample, IV",
        "Sam Sample Jr.",
        "Sample,sr",
        "Sam Sample",
    ] {
        let before = sent(&server).await;
        let asked = ask(PoliticalTrades, None, &[("politician", name)]);
        answer(&c, &asked).await.unwrap();
        let routes = ["house", "senate"].map(|of| format!("{of}-trades-by-name?name=Sample"));
        assert_eq!(heard_since(&server, before).await, routes, "{name}");
    }

    let before = sent(&server).await;
    let unread = ask(InsiderTrades, None, &[("insider", "Pat")]);
    let got = answer(&c, &unread).await;
    assert!(matches!(got, Err(VendorError::Ask(_))), "{got:?}");
    assert_eq!(sent(&server).await, before, "unsent");
}

/// Without a `from` the ask's `limit` is the latest page alone; with one, the
/// pages go back to it. Those that stop short of the span's start say how far
/// back they go; a span before all of them is the next provider's, for an empty
/// answer reads as none.
#[tokio::test]
async fn the_latest_pages_go_back_to_the_spans_start_or_say_how_far_they_go() {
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

fn pay(accepted: &str, name: &str) -> Value {
    json!({"cik": "0000000007", "symbol": "ZZZ-B", "companyName": "Zed Corp",
           "filingDate": accepted.get(..10), "acceptedDate": accepted, "nameAndPosition": name,
           "year": 2025, "salary": 1_000, "bonus": 0, "stockAward": 2_000, "optionAward": 300,
           "incentivePlanCompensation": 40, "allOtherCompensation": 5, "total": 3_345,
           "link": "https://filings.example/7/000000000726000009/0000000007-26-000009-index.htm"})
}

#[tokio::test]
async fn pay_is_of_the_proxies_known_inside_the_span_every_column_filled_and_a_zero_a_blank() {
    let mut bonus = pay("2026-04-10 16:30:00", "Chief Widget Officer");
    bonus["bonus"] = 60.into();
    let rows = json!([
        pay("2026-12-21 12:00:00", "Pat Sample"),
        pay("2026-12-21 11:59:59", "Pat Sample"),
        pay("2026-04-10 16:30:00", "Pat Q. Sample Chief Widget Officer"),
        bonus,
        pay("2021-12-21 12:00:00", "Pat Sample"),
        pay("2021-12-21 11:59:59", "Pat Sample"),
    ]);
    let (server, c) = answering(ok(&rows)).await;
    let five_years = ask(DataProduct::ExecutiveComp, Some("equity:ZZZ.B"), &[]);
    let since = Unit {
        from: Some(NOON - DAY),
        ..five_years.clone()
    };
    let known = |body: &Value| -> Vec<String> {
        (body["rows"].as_array().unwrap().iter())
            .map(|row| row["acceptedDate"].as_str().unwrap().to_string())
            .collect()
    };
    let body = answer(&c, &since).await.unwrap();
    assert_eq!(known(&body), ["2026-12-21 11:59:59"]);
    let body = answer(&c, &five_years).await.unwrap();
    assert_eq!(
        known(&body),
        [
            "2026-12-21 11:59:59",
            "2026-04-10 16:30:00",
            "2026-04-10 16:30:00",
            "2021-12-21 12:00:00",
        ]
    );
    let route = "governance-executive-compensation?symbol=ZZZ-B";
    assert_eq!(heard(&server).await, [route; 2]);

    let rows = &comp_rows(&body, NOON)[1..3];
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
    assert!(pays::to_batch(rows).is_ok());
    let filled = rows.iter().flat_map(Filled::filled);
    assert_fills(&FACTS, EQUITY, DataProduct::ExecutiveComp, filled);
}

/// A holding of `etf/holdings`, FMP's fields with made-up figures.
fn holding(asset: &str, name: &str, weight: f64) -> Value {
    json!({"symbol": "SIMF", "asset": asset, "name": name, "isin": "US0000000AA0",
           "securityCusip": "0000000AA", "sharesNumber": 1000, "weightPercentage": weight,
           "marketValue": 12500.5, "updatedAt": "2026-12-21 08:00:00"})
}

#[tokio::test]
async fn an_indexs_or_a_funds_us_listed_are_its_members_and_one_of_none_is_no_source() {
    let server = MockServer::start().await;
    let listed = json!([
        {"symbol": "BRK-B", "name": "Zed Holdings", "sector": "Widgets", "cik": "0000000007"},
        {"symbol": "ZZZ", "name": "", "sector": ""},
        {"symbol": "", "name": "No One"},
    ]);
    for index in [
        "dowjones-constituent",
        "nasdaq-constituent",
        "sp500-constituent",
    ] {
        mount(&server, index, ok(&listed)).await;
    }
    let held = json!([
        holding("EXC-B", "Example Chips", 9.25),
        holding("", "US DOLLAR", 0.5),
        holding("EXA.L", "Example PLC", 3.0),
        holding("SMPL", "", 0.000005),
    ]);
    let foreign = json!([
        holding("", "EXAMPLE CORP 2031", 0.75),
        holding("EXA.L", "Example PLC", 3.0)
    ]);
    for (fund, rows) in [
        ("SIMF", &held),
        // A stock's, and then a fund's of none.
        ("ZZZ-B", &json!([])),
        ("ZZZ-B", &foreign),
    ] {
        Mock::given(path("/stable/etf/holdings"))
            .and(query_param("symbol", fund))
            .respond_with(ok(rows))
            .up_to_n_times(1)
            .mount(&server)
            .await;
    }
    let c = client(&server);

    let of_index = [("BRK.B", Some("Zed Holdings"), None), ("ZZZ", None, None)];
    let of_fund = [
        ("EXC.B", Some("Example Chips"), dec("9.25")),
        ("SMPL", None, dec("0.000005")),
    ];
    let before = now();
    for (item, route, members) in [
        ("index:$DJI", "dowjones-constituent", &of_index),
        ("index:$NDX", "nasdaq-constituent", &of_index),
        ("index:$SPX", "sp500-constituent", &of_index),
        ("equity:SIMF", "etf/holdings?symbol=SIMF", &of_fund),
    ] {
        let sent = sent(&server).await;
        let asked = ask(DataProduct::Constituents, Some(item), &[]);
        let body = answer(&c, &asked).await.unwrap();
        assert_eq!(heard_since(&server, sent).await, [route]);
        let Rows::Constituents(rows) = (FACTS.rows)(DataProduct::Constituents, &body, 0) else {
            panic!("not members");
        };
        let read: Vec<_> = (rows.iter())
            .map(|row| (row.symbol.as_str(), row.name.as_deref(), row.weight))
            .collect();
        assert_eq!(read, members, "{item}");
        assert!((before..=now()).contains(&rows[0].knowable_utc), "{item}");
        let filled = rows.iter().flat_map(Filled::filled);
        assert_fills(&FACTS, asked.class, DataProduct::Constituents, filled);
    }

    let unlisted = ask(DataProduct::Constituents, Some("index:$RUT"), &[]);
    let got = answer(&c, &unlisted).await;
    assert!(no_source(&got, "$SPX, $NDX, $DJI, not $RUT"), "{got:?}");
    assert_eq!(sent(&server).await, 4, "unsent");
    let none = ask(DataProduct::Constituents, Some("equity:ZZZ.B"), &[]);
    for case in ["no holding", "no US-listed one"] {
        let got = answer(&c, &none).await;
        assert!(
            no_source(&got, "no US-listed holding of ZZZ.B"),
            "{case}: {got:?}"
        );
    }
}
