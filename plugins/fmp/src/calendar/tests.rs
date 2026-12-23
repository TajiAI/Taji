use std::collections::BTreeMap;

use taji_plugin::vendor::assert_fills;
use taji_plugin::vendor::brokerage::read::Filled;
use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::source::{FACTS, answer};
use crate::tests::{MONDAY, RESTRICTED_BODY, answering, client, past_limit, sent, text};

const DAY: i64 = 86_400;

/// When a test's answer was fetched: the Monday's open.
const SEEN: i64 = MONDAY + 52_200;

const REFUSED_FROM: &str = "Premium Query Parameter: 'Special Parameters : The value for 'from' is not available under your current subscription";

fn ask(product: DataProduct, item: Option<&str>, span: Option<(i64, i64)>) -> Unit {
    Unit {
        product,
        class: InstrumentClass::Equity,
        asked: item.map(|item| item.parse().expect("an item")),
        from: span.map(|(from, _)| from),
        to: span.map(|(_, to)| to),
        limit: None,
        words: BTreeMap::new(),
        refresh: false,
    }
}

fn utc(text: &str) -> i64 {
    text.parse::<jiff::Timestamp>().unwrap().as_second()
}

fn on(day: &str) -> Option<NaiveDate> {
    Some(day.parse().unwrap())
}

fn report(symbol: &str, date: &str) -> Value {
    json!({"symbol": symbol, "date": date, "epsActual": 1.25, "epsEstimated": 1.2,
           "revenueActual": 1000, "revenueEstimated": 990, "lastUpdated": "2026-12-20",
           "time": "amc", "periodEnding": "2026-09-30", "fiscalPeriod": "Q3",
           "fiscalYear": 2026, "confirmed": true})
}

fn dividend(symbol: &str, date: &str) -> Value {
    json!({"symbol": symbol, "date": date, "recordDate": "2026-11-11",
           "paymentDate": "2026-11-20", "declarationDate": "2026-10-29", "adjDividend": 0.125,
           "dividend": 0.25, "yield": 1.5, "frequency": "Quarterly"})
}

fn split(symbol: &str, date: &str, (numerator, denominator): (i64, i64), kind: &str) -> Value {
    json!({"symbol": symbol, "date": date, "numerator": numerator, "denominator": denominator,
           "splitType": kind})
}

/// The body [`Events::read`] makes of `found`, a stock's.
fn stock(kind: &str, found: Vec<Value>) -> Value {
    json!({ "rows": stamped(found, kind, Some("ZZ.B")) })
}

async fn on_route(server: &MockServer, route: &str, answer: ResponseTemplate) {
    Mock::given(path(route))
        .respond_with(answer)
        .mount(server)
        .await;
}

fn rows_of(found: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(found)
}

fn days_of(body: &Value) -> Vec<&str> {
    body_rows(body)
        .map(|row| row["date"].as_str().unwrap())
        .collect()
}

#[test]
fn a_past_report_is_known_at_its_dates_end_and_the_next_when_fetched() {
    let mut next = report("ZZ-B", "2027-01-28");
    for unstated in ["epsActual", "revenueActual"] {
        next[unstated] = Value::Null;
    }
    next["time"] = json!("");
    next["confirmed"] = json!(false);
    let body = stock("earnings", vec![report("ZZ-B", "2026-10-29"), next]);
    let rows = earnings_rows(&body, SEEN);
    let px = |text: &str| px::from_json(&json!(text));
    let past = reports::Row {
        symbol: "ZZ.B".into(),
        knowable_utc: utc("2026-10-30T04:00:00Z"),
        report_date: on("2026-10-29"),
        timing: Some("amc".into()),
        fiscal_year: Some(2026),
        fiscal_period: Some("Q3".into()),
        eps_estimate: px("1.2"),
        eps_actual: px("1.25"),
        revenue_estimate: px("990"),
        revenue_actual: px("1000"),
        verified: Some(true),
        ..Default::default()
    };
    let next = reports::Row {
        knowable_utc: SEEN,
        report_date: on("2027-01-28"),
        timing: None,
        eps_actual: None,
        revenue_actual: None,
        verified: Some(false),
        ..past.clone()
    };
    assert_eq!(rows, [past, next]);
    assert!(taji_brokerage::reference::earnings::to_batch(&rows).is_ok());
    assert_fills(
        &FACTS,
        InstrumentClass::Equity,
        DataProduct::Earnings,
        rows.iter().flat_map(Filled::filled),
    );
}

#[test]
fn a_dividend_is_known_once_declared_else_on_its_ex_date() {
    let known = |ex: &str, declared: &str| {
        let mut row = dividend("ZZ-B", ex);
        row["declarationDate"] = json!(declared);
        let rows = actions_rows(&stock("dividend", vec![row]), SEEN);
        (rows[0].announce_date, rows[0].knowable_utc)
    };
    assert_eq!(
        known("2026-11-10", "2026-10-29"),
        (on("2026-10-29"), utc("2026-10-30T04:00:00Z"))
    );
    assert_eq!(
        known("2027-02-10", "2026-12-18"),
        (on("2026-12-18"), utc("2026-12-19T05:00:00Z")),
        "paid later"
    );
    assert_eq!(known("2026-11-10", ""), (None, utc("2026-11-11T05:00:00Z")));
    assert_eq!(known("2027-02-10", ""), (None, SEEN));
    assert_eq!(known("2027-02-10", "2026-12-21"), (on("2026-12-21"), SEEN));
}

#[test]
fn dividends_splits_and_a_spin_off_map_to_corporate_actions() {
    let mut rows = stamped(
        vec![dividend("ZZ-B", "2026-11-10")],
        "dividend",
        Some("ZZ.B"),
    );
    let splits = vec![
        split("ZZ-B", "2026-06-08", (3, 2), "stock-split"),
        split("ZZ-B", "2021-08-02", (1, 8), "stock-split"),
        split("ZZ-B", "2024-04-02", (6001, 5000), "spin-off"),
        split("ZZ-B", "2020-04-02", (2, 1), "another"),
    ];
    rows.extend(stamped(splits, "split", Some("ZZ.B")));
    let rows = actions_rows(&json!({ "rows": rows }), SEEN);
    let px = |text: &str| px::from_json(&json!(text));
    let of = |kind: &str, ex: &str, caev, known: &str| corporate_actions::Row {
        id: format!("fmp:ZZ.B:{kind}:{ex}"),
        symbol: "ZZ.B".into(),
        knowable_utc: utc(known),
        caev: Some(caev),
        ex_date: on(ex),
        effective_date: on(ex),
        ..Default::default()
    };
    let want = [
        corporate_actions::Row {
            id: "fmp:ZZ.B:dividend:2026-11-10:0.25".into(),
            announce_date: on("2026-10-29"),
            record_date: on("2026-11-11"),
            pay_date: on("2026-11-20"),
            effective_date: None,
            amount: px("0.25"),
            ..of("dividend", "2026-11-10", Caev::Dvca, "2026-10-30T04:00:00Z")
        },
        corporate_actions::Row {
            ratio_from: px("2"),
            ratio_to: px("3"),
            ..of("split", "2026-06-08", Caev::Splf, "2026-06-09T04:00:00Z")
        },
        corporate_actions::Row {
            ratio_from: px("8"),
            ratio_to: px("1"),
            ..of("split", "2021-08-02", Caev::Splr, "2021-08-03T04:00:00Z")
        },
        of("split", "2024-04-02", Caev::Soff, "2024-04-03T04:00:00Z"),
    ];
    assert_eq!(rows, want);
    assert!(corporate_actions::to_batch(&rows).is_ok());
    assert_fills(
        &FACTS,
        InstrumentClass::Equity,
        DataProduct::CorporateActions,
        rows.iter().flat_map(Filled::filled),
    );
}

#[test]
fn an_action_keeps_its_id_and_its_body_row_across_asks() {
    let mut later = dividend("ZZ-B", "2026-11-10");
    later["adjDividend"] = json!(0.0625);
    later["yield"] = json!(1.4);
    let first = stock("dividend", vec![dividend("ZZ-B", "2026-11-10")]);
    let again = stock("dividend", vec![later]);
    assert_eq!(first, again, "a restated field no row reads");
    let ids = |body, seen| actions_rows(body, seen)[0].id.clone();
    assert_eq!(ids(&first, SEEN), ids(&again, SEEN + DAY));

    let mut special = dividend("ZZ-B", "2026-11-10");
    special["dividend"] = json!(5.0);
    let special = stock("dividend", vec![special]);
    assert_ne!(ids(&first, SEEN), ids(&special, SEEN));
}

#[test]
fn an_offering_is_known_when_fetched_and_its_price_is_a_range_or_one() {
    let offered = |actions: Value, range: Value| {
        let row = json!({"symbol": "ZZZ", "date": "2026-12-17", "daa": "2026-12-17T05:00:00.000Z",
                         "company": "Zed Corp", "exchange": "NYSE", "actions": actions,
                         "shares": 5_000_000, "priceRange": range, "marketCap": 90_000_000});
        ipos_rows(&json!({ "rows": stamped(vec![row], "ipo", None) }), SEEN).remove(0)
    };
    let px = |text: &str| px::from_json(&json!(text));
    let expected = offerings::Row {
        symbol: "ZZZ".into(),
        knowable_utc: SEEN,
        company: Some("Zed Corp".into()),
        exchange: Some("NYSE".into()),
        status: Some("expected".into()),
        listing_date: on("2026-12-17"),
        price_low: px("15.00"),
        price_high: px("17.50"),
        shares: px("5000000"),
        ..Default::default()
    };
    assert_eq!(offered(json!("Expected"), json!("15.00 - 17.50")), expected);
    let one = offerings::Row {
        price_low: None,
        price_high: None,
        ..expected
    };
    assert_eq!(
        offered(json!("Priced"), json!("16.00")),
        offerings::Row {
            status: Some("priced".into()),
            offer_price: px("16.00"),
            ..one.clone()
        }
    );
    assert_eq!(
        offered(json!("Expected"), json!("16.00")),
        one,
        "a price not yet set"
    );
    assert_eq!(
        offered(json!("Rumored"), Value::Null),
        offerings::Row {
            status: None,
            ..one
        }
    );
}

#[tokio::test]
async fn a_market_ask_names_its_days_drops_another_markets_and_clips_to_the_span() {
    let server = MockServer::start().await;
    let days = |route: &str| {
        Mock::given(path(route))
            .and(query_param("from", "2026-12-14"))
            .and(query_param("to", "2026-12-18"))
    };
    let dates = ["2026-12-19", "2026-12-18", "2026-12-14", "2026-12-13"];
    let mut found: Vec<Value> = dates.map(|date| report("ZZ-B", date)).into();
    found.push(report("ZZZ.DE", "2026-12-15"));
    days("/stable/earnings-calendar")
        .and(query_param("includeReportTimes", "true"))
        .respond_with(rows_of(json!(found)))
        .expect(1)
        .mount(&server)
        .await;
    let paid = json!([
        dividend("ZZZ.DE", "2026-12-15"),
        dividend("ZZ-B", "2026-12-15")
    ]);
    days("/stable/dividends-calendar")
        .respond_with(rows_of(paid))
        .expect(1)
        .mount(&server)
        .await;
    let divided = json!([split("ZZZ", "2026-12-14", (2, 1), "stock-split")]);
    days("/stable/splits-calendar")
        .respond_with(rows_of(divided))
        .expect(1)
        .mount(&server)
        .await;
    let offered = json!([
        {"symbol": "ZZZ.L", "date": "2026-12-16"},
        {"symbol": "ZZZ", "date": "2026-12-16"},
        {"symbol": "ZZY", "date": null},
    ]);
    days("/stable/ipos-calendar")
        .respond_with(rows_of(offered))
        .expect(1)
        .mount(&server)
        .await;
    let c = client(&server);
    let week = Some((MONDAY - 7 * DAY, MONDAY - 2 * DAY));
    let read = async |product| answer(&c, &ask(product, None, week)).await.unwrap();

    let reports = read(DataProduct::Earnings).await;
    assert_eq!(days_of(&reports), ["2026-12-14", "2026-12-18"]);
    assert!(
        earnings_rows(&reports, SEEN)
            .iter()
            .all(|row| row.symbol == "ZZ.B")
    );
    let actions = actions_rows(&read(DataProduct::CorporateActions).await, SEEN);
    let named: Vec<_> = (actions.iter())
        .map(|row| (row.symbol.as_str(), row.caev.unwrap()))
        .collect();
    assert_eq!(named, [("ZZZ", Caev::Splf), ("ZZ.B", Caev::Dvca)]);
    let offered = ipos_rows(&read(DataProduct::Ipos).await, SEEN);
    assert_eq!(offered.len(), 1);
    assert_eq!(offered[0].symbol, "ZZZ");
}

/// A calendar as FMP answers one: its days from `from`, or from 90 days before
/// `to` where that is later, to `to`, the latest `most` rows of them.
struct Calendar {
    rows: Vec<Value>,
    most: usize,
}

impl wiremock::Respond for Calendar {
    fn respond(&self, request: &wiremock::Request) -> ResponseTemplate {
        let asked: BTreeMap<String, String> = request.url.query_pairs().into_owned().collect();
        let day = |name: &str| asked[name].parse::<NaiveDate>().unwrap();
        let from = day("from").max(day("to") - Days::new(90));
        let mut rows = self.rows.clone();
        rows.retain(|row| (from..=day("to")).contains(&date(&row["date"]).unwrap()));
        rows.sort_by_key(|row| std::cmp::Reverse(date(&row["date"])));
        rows.truncate(self.most);
        rows_of(json!(rows))
    }
}

/// Ten months a week apart, then 1,800 rows on each of three days: more than one
/// answer holds, cut inside a day.
#[tokio::test]
async fn a_market_span_past_what_one_answer_holds_is_read_whole() {
    let (first, last) = (on("2026-03-01").unwrap(), on("2026-12-18").unwrap());
    let weekly = first.iter_weeks().take_while(|day| *day <= last);
    let mut rows: Vec<Value> = (weekly.map(|day| report("ZZZ", &day.to_string()))).collect();
    for day in ["2026-10-27", "2026-10-28", "2026-10-29"] {
        rows.extend((0..1_800).map(|n| report(&format!("Z{n}"), day)));
    }
    let all = rows.len();
    let server = MockServer::start().await;
    Mock::given(path("/stable/earnings-calendar"))
        .respond_with(Calendar { rows, most: LONG })
        .mount(&server)
        .await;
    let span = Some((utc("2026-03-01T00:00:00Z"), utc("2026-12-19T00:00:00Z")));
    let ask = ask(DataProduct::Earnings, None, span);
    let body = answer(&client(&server), &ask).await.unwrap();
    let named: std::collections::BTreeSet<_> = (body["rows"].as_array().unwrap().iter())
        .map(|row| (text_of(&row["symbol"]), text_of(&row["date"])))
        .collect();
    assert_eq!(body["rows"].as_array().unwrap().len(), all);
    assert_eq!(named.len(), all, "a row twice");
}

/// One day that fills an answer hides every one before it in the days asked.
#[tokio::test]
async fn a_day_that_fills_an_answer_leaves_the_days_before_it_read() {
    let mut rows = vec![report("ZZZ", "2026-10-27")];
    rows.extend((0..LONG).map(|n| report(&format!("Z{n}"), "2026-10-28")));
    let server = MockServer::start().await;
    Mock::given(path("/stable/earnings-calendar"))
        .respond_with(Calendar { rows, most: LONG })
        .mount(&server)
        .await;
    let span = Some((utc("2026-10-20T00:00:00Z"), utc("2026-10-29T00:00:00Z")));
    let ask = ask(DataProduct::Earnings, None, span);
    let body = answer(&client(&server), &ask).await.unwrap();
    assert_eq!(days_of(&body)[0], "2026-10-27");
    assert_eq!(body["rows"].as_array().unwrap().len(), LONG + 1);
}

fn text_of(value: &Value) -> String {
    value.as_str().unwrap().to_string()
}

/// The cut may split the oldest row's day, so the reach is its end.
#[tokio::test]
async fn a_stocks_events_are_clipped_and_reach_as_far_as_the_learned_limit() {
    let server = MockServer::start().await;
    let dates = ["2027-01-28", "2026-10-29"];
    Mock::given(path("/stable/earnings"))
        .and(query_param("symbol", "ZZ-B"))
        .and(query_param("includeReportTimes", "true"))
        .and(query_param("limit", "2"))
        .respond_with(rows_of(json!(dates.map(|date| report("ZZ-B", date)))))
        .expect(3)
        .mount(&server)
        .await;
    Mock::given(query_param("limit", "200"))
        .respond_with(past_limit(2))
        .expect(1)
        .mount(&server)
        .await;
    let c = client(&server);
    let read = async |from: &str| {
        let span = Some((utc(&format!("{from}T00:00:00Z")), MONDAY));
        let ask = ask(DataProduct::Earnings, Some("equity:ZZ.B"), span);
        answer(&c, &ask).await.unwrap()
    };
    let cut = read("2025-01-01").await;
    assert_eq!(days_of(&cut), ["2026-10-29"]);
    assert_eq!(cut["reach_utc"], utc("2026-10-30T00:00:00Z"));
    let whole = read("2026-10-30").await;
    assert!(days_of(&whole).is_empty());
    assert_eq!(whole.get("reach_utc"), None);

    let before = Some((utc("2025-01-01T00:00:00Z"), utc("2026-01-01T00:00:00Z")));
    let ask = ask(DataProduct::Earnings, Some("equity:ZZ.B"), before);
    let older = answer(&c, &ask).await.unwrap();
    assert!(days_of(&older).is_empty());
    assert_eq!(
        older["reach_utc"], cut["reach_utc"],
        "the kernel's to pass on or to answer off rows it holds"
    );
}

#[tokio::test]
async fn actions_reach_as_far_as_their_nearer_route() {
    let server = MockServer::start().await;
    for (route, rows) in [
        (
            "/stable/dividends",
            json!([dividend("ZZZ", "2026-11-10"), dividend("ZZZ", "2026-08-10")]),
        ),
        (
            "/stable/splits",
            json!([split("ZZZ", "2021-08-02", (1, 8), "stock-split")]),
        ),
    ] {
        Mock::given(path(route))
            .and(query_param("limit", "2"))
            .respond_with(rows_of(rows))
            .mount(&server)
            .await;
    }
    Mock::given(query_param("limit", "1000"))
        .respond_with(past_limit(2))
        .mount(&server)
        .await;
    let span = Some((0, MONDAY));
    let ask = ask(DataProduct::CorporateActions, Some("equity:ZZZ"), span);
    let got = answer(&client(&server), &ask).await.unwrap();
    assert_eq!(days_of(&got), ["2021-08-02", "2026-08-10", "2026-11-10"]);
    assert_eq!(got["reach_utc"], utc("2026-08-11T00:00:00Z"));
}

#[tokio::test]
async fn a_stock_fmp_lists_no_report_of_is_no_source_and_one_of_no_actions_an_answer() {
    let (_server, c) = answering(rows_of(json!([]))).await;
    let of = |product| ask(product, Some("equity:ZZZ"), None);
    let none = answer(&c, &of(DataProduct::Earnings)).await;
    assert!(matches!(none, Err(VendorError::NoSource(_))), "{none:?}");
    let none = answer(&c, &of(DataProduct::CorporateActions)).await;
    assert_eq!(none.unwrap(), json!({"rows": []}));
}

#[tokio::test]
async fn a_from_off_the_plan_passes_that_ask_on_in_fmps_words() {
    let (server, c) = answering(text(402, REFUSED_FROM)).await;
    let year = Some((MONDAY - 365 * DAY, MONDAY));
    for product in [
        DataProduct::Earnings,
        DataProduct::CorporateActions,
        DataProduct::Ipos,
    ] {
        for asks in 1..=2 {
            let before = sent(&server).await;
            let got = answer(&c, &ask(product, None, year)).await;
            assert!(
                matches!(&got, Err(VendorError::NoSource(why)) if why.contains(REFUSED_FROM)),
                "{got:?}"
            );
            assert!(sent(&server).await > before, "{product:?} ask {asks}");
        }
    }
}

/// A calendar off the plan leaves a stock's own route on; offerings have no
/// other.
#[tokio::test]
async fn a_calendar_off_the_plan_ends_offerings_alone() {
    let server = MockServer::start().await;
    on_route(
        &server,
        "/stable/earnings",
        rows_of(json!([report("ZZZ", "2026-10-29")])),
    )
    .await;
    on_route(&server, "/stable/dividends", rows_of(json!([]))).await;
    Mock::given(method("GET"))
        .respond_with(text(402, RESTRICTED_BODY))
        .mount(&server)
        .await;
    let c = client(&server);
    let week = Some((MONDAY - 7 * DAY, MONDAY));
    for (product, item) in [
        (DataProduct::Earnings, None),
        (DataProduct::CorporateActions, None),
        (DataProduct::CorporateActions, Some("equity:ZZZ")),
    ] {
        let got = answer(&c, &ask(product, item, week)).await;
        assert!(
            matches!(&got, Err(VendorError::NoSource(why)) if why.contains(RESTRICTED_BODY)),
            "{got:?}"
        );
    }
    let stock = ask(DataProduct::Earnings, Some("equity:ZZZ"), None);
    answer(&c, &stock).await.expect("its own route");
    let got = answer(&c, &ask(DataProduct::Ipos, None, week)).await;
    assert!(matches!(got, Err(VendorError::PlanRefused(_))), "{got:?}");
}

#[tokio::test]
async fn a_market_ask_of_no_span_is_refused_unsent() {
    let (server, c) = answering(rows_of(json!([]))).await;
    for product in [
        DataProduct::Earnings,
        DataProduct::CorporateActions,
        DataProduct::Ipos,
    ] {
        let got = answer(&c, &ask(product, None, None)).await;
        assert!(matches!(got, Err(VendorError::Vendor(_))), "{got:?}");
    }
    assert_eq!(sent(&server).await, 0);
}
