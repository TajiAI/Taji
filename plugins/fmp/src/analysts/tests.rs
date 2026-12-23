use taji_brokerage::reference::{estimates as consensus, ratings as acts, transcripts as calls};
use taji_plugin::vendor::assert_fills;
use taji_plugin::vendor::brokerage::read::Filled;
use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass};
use wiremock::matchers::{path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::source::{FACTS, answer};
use crate::tests::{MONDAY, RESTRICTED_BODY, answering, client, past_limit, sent, text};

const EQUITY: InstrumentClass = InstrumentClass::Equity;

/// 2026-12-21 12:00 in New York, the read's own instant.
const NOON: i64 = MONDAY + 17 * 3_600;

/// How FMP refuses a symbol the plan lacks.
const OFF_PLAN: &str = "Premium Query Parameter: 'Special Endpoint : This value set for 'symbol' is not available under your current subscription";

/// `product` of `item`, or of the market, as of [`NOON`].
fn ask(product: DataProduct, item: Option<&str>, words: &[(&str, &str)]) -> Unit {
    Unit {
        product,
        class: EQUITY,
        asked: item.map(|item| item.parse().expect("an item")),
        from: None,
        to: Some(NOON),
        limit: None,
        words: (words.iter())
            .map(|(word, value)| ((*word).to_string(), (*value).to_string()))
            .collect(),
        refresh: false,
    }
}

fn of_zzz(product: DataProduct, words: &[(&str, &str)]) -> Unit {
    ask(product, Some("equity:ZZZ.B"), words)
}

fn ok(rows: &Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(rows)
}

/// A server answering each route as given, and a client of it.
async fn serving<const N: usize>(
    routes: [(&str, ResponseTemplate); N],
) -> (MockServer, crate::Client) {
    let server = MockServer::start().await;
    for (route, answer) in routes {
        Mock::given(path(format!("/stable/{route}")))
            .respond_with(answer)
            .mount(&server)
            .await;
    }
    let c = client(&server);
    (server, c)
}

/// The paths and queries `server` heard, sorted: two routes are asked at once.
async fn heard(server: &MockServer) -> Vec<String> {
    let mut heard: Vec<String> = (server.received_requests().await.unwrap().iter())
        .map(|got| {
            let query = got.url.query().unwrap_or_default();
            format!("{}?{query}", got.url.path().trim_start_matches("/stable/"))
        })
        .collect();
    heard.sort();
    heard
}

fn on(text: &str) -> Option<NaiveDate> {
    Some(text.parse().expect("a day"))
}

fn dec(text: &str) -> Option<rust_decimal::Decimal> {
    Some(text.parse().expect("a figure"))
}

/// The start of the day after `date` in New York.
fn ended(date: &str) -> i64 {
    knowable(None, on(date), 0)
}

/// `time` on `date` in New York.
fn at(date: &str, time: &str) -> i64 {
    new_york(on(date).unwrap(), time.parse().expect("a time")).expect("an instant")
}

fn no_source<T>(got: &Result<T, VendorError>, said: &str) -> bool {
    matches!(got, Err(VendorError::NoSource(why)) if why.contains(said))
}

/// A period's estimates; every line but revenue and EPS unreported.
fn period(end: &str) -> Value {
    json!({"symbol": "ZZZ-B", "date": end,
           "revenueLow": 900, "revenueHigh": 1100, "revenueAvg": 1000,
           "ebitdaLow": 0, "ebitdaHigh": 0, "ebitdaAvg": 0,
           "ebitLow": 0, "ebitHigh": 0, "ebitAvg": 0,
           "netIncomeLow": 0, "netIncomeHigh": 0, "netIncomeAvg": 0,
           "sgaExpenseLow": 40, "sgaExpenseHigh": 60, "sgaExpenseAvg": 50,
           "epsAvg": 1.25, "epsHigh": 1.5, "epsLow": -0.75,
           "numAnalystsRevenue": 12, "numAnalystsEps": 9})
}

fn estimated(mut row: Value) -> Vec<estimates::Row> {
    row["period"] = "annual".into();
    estimates_rows(&json!({"symbol": "ZZZ.B", "rows": [row]}), NOON)
}

#[test]
fn a_periods_lines_are_a_row_each_and_one_all_zeros_is_none() {
    let rows = estimated(period("2027-12-31"));
    let line = |line, [low, mean, high]: [&str; 3], analysts| estimates::Row {
        symbol: "ZZZ.B".into(),
        knowable_utc: NOON,
        period: Some(Period::Annual),
        period_end_date: on("2027-12-31"),
        line: Some(line),
        low: dec(low),
        mean: dec(mean),
        high: dec(high),
        analysts,
        ..Default::default()
    };
    assert_eq!(
        rows,
        [
            line(EstimateLine::Revenue, ["900", "1000", "1100"], Some(12)),
            line(EstimateLine::Eps, ["-0.75", "1.25", "1.5"], Some(9)),
        ]
    );
    assert!(consensus::to_batch(&rows).is_ok());
    let filled = rows.iter().flat_map(Filled::filled);
    assert_fills(&FACTS, EQUITY, DataProduct::Estimates, filled);
}

#[test]
fn a_lone_zero_is_a_figure_not_stated_and_only_two_lines_count_analysts() {
    let mut stated = period("2027-12-31");
    for (field, value) in [
        ("netIncomeAvg", 100),
        ("ebitLow", 70),
        ("ebitdaHigh", 90),
        ("numAnalystsEps", 0),
    ] {
        stated[field] = value.into();
    }
    let rows = estimated(stated);
    let of = |line| {
        let row = rows.iter().find(|row| row.line == Some(line));
        row.map(|row| (row.low, row.mean, row.high, row.analysts))
    };
    let (ebitda, ebit) = (EstimateLine::Ebitda, EstimateLine::Ebit);
    assert_eq!(of(ebitda), Some((None, None, dec("90"), None)));
    assert_eq!(of(ebit), Some((dec("70"), None, None, None)));
    assert_eq!(
        of(EstimateLine::NetIncome),
        Some((None, dec("100"), None, None))
    );
    let eps = of(EstimateLine::Eps).expect("stated");
    assert_eq!(eps.3, None, "no analysts is a count not stated");
}

#[tokio::test]
async fn a_period_asks_one_route_and_none_asks_both() {
    let (annual, quarterly) = ("annual&limit=30", "quarter&limit=120");
    for (words, routes, periods) in [
        (
            &[("period", "annual")][..],
            &[annual][..],
            &[Period::Annual][..],
        ),
        (
            &[("period", "quarterly")],
            &[quarterly],
            &[Period::Quarterly],
        ),
        (
            &[],
            &[annual, quarterly],
            &[Period::Annual, Period::Quarterly],
        ),
    ] {
        let (server, c) = answering(ok(&json!([period("2027-12-31")]))).await;
        let body = answer(&c, &of_zzz(DataProduct::Estimates, words)).await;
        let mut read: Vec<_> = (estimates_rows(&body.unwrap(), NOON).iter())
            .filter_map(|row| row.period)
            .collect();
        read.dedup();
        assert_eq!(read, periods);
        let asked = |query| format!("analyst-estimates?symbol=ZZZ-B&period={query}");
        let routes: Vec<_> = routes.iter().map(asked).collect();
        assert_eq!(heard(&server).await, routes);
    }
}

#[tokio::test]
async fn either_periods_refusal_is_the_estimates_and_the_route_off_the_plan_ends_them() {
    let server = MockServer::start().await;
    Mock::given(query_param("period", "quarter"))
        .respond_with(text(402, "Premium Query Parameter: 'period'"))
        .mount(&server)
        .await;
    Mock::given(query_param("period", "annual"))
        .respond_with(ok(&json!([period("2027-12-31")])))
        .mount(&server)
        .await;
    let c = client(&server);
    let both = answer(&c, &of_zzz(DataProduct::Estimates, &[])).await;
    assert!(no_source(&both, "'period'"), "{both:?}");
    let annual = of_zzz(DataProduct::Estimates, &[("period", "annual")]);
    answer(&c, &annual).await.expect("the plan has it");

    let (_server, c) = answering(text(402, RESTRICTED_BODY)).await;
    let got = answer(&c, &annual).await;
    assert!(matches!(got, Err(VendorError::PlanRefused(_))), "{got:?}");
}

#[tokio::test]
async fn a_stock_no_analyst_follows_is_no_source() {
    for rows in [
        json!([]),
        json!([{"symbol": "ZZZ-B", "date": "2027-12-31"}]),
    ] {
        let (_server, c) = answering(ok(&rows)).await;
        let got = answer(&c, &of_zzz(DataProduct::Estimates, &[])).await;
        assert!(no_source(&got, "no estimates of equity:ZZZ.B"), "{got:?}");
    }
    let (_server, c) = answering(ok(&json!([]))).await;
    let got = answer(&c, &of_zzz(DataProduct::Ratings, &[])).await;
    assert!(no_source(&got, "no ratings of equity:ZZZ.B"), "{got:?}");
}

fn grade(day: &str, firm: &str) -> Value {
    json!({"symbol": "ZZZ-B", "date": day, "gradingCompany": firm, "previousGrade": "Hold",
           "newGrade": "Buy", "action": "upgrade"})
}

fn target(stamp: &str, firm: &str) -> Value {
    json!({"symbol": "ZZZ-B", "publishedDate": stamp, "newsURL": "https://zed.example/target",
           "newsTitle": "Zed target raised", "analystName": "Pat Sample", "priceTarget": 30,
           "adjPriceTarget": 30, "priceWhenPosted": 21.5, "newsPublisher": "Zed Wire",
           "newsBaseURL": "zed.example", "analystCompany": firm})
}

/// A grade off the market's latest.
fn told(symbol: &str, stamp: &str, firm: &str) -> Value {
    json!({"symbol": symbol, "publishedDate": stamp, "newsURL": "https://zed.example/grade",
           "newsTitle": "Zed raised", "newsBaseURL": "zed.example", "newsPublisher": "Zed Wire",
           "newGrade": "Buy", "previousGrade": "", "gradingCompany": firm, "action": "hold",
           "priceWhenPosted": 20.5})
}

/// The answer to `ask` over `grades` and `targets`, on either pair of routes.
async fn rated(ask: &Unit, grades: Value, targets: Value) -> Vec<ratings::Row> {
    let (_server, c) = serving([
        ("grades", ok(&grades)),
        ("grades-latest-news", ok(&grades)),
        ("price-target-news", ok(&targets)),
        ("price-target-latest-news", ok(&targets)),
    ])
    .await;
    ratings_rows(&answer(&c, ask).await.unwrap(), NOON)
}

#[tokio::test]
async fn a_firms_one_grade_and_one_target_of_a_day_are_one_action() {
    let rows = rated(
        &of_zzz(DataProduct::Ratings, &[]),
        json!([grade("2026-12-15", "Zed Research")]),
        json!([target("2026-12-15T09:30:00.000Z", "Zed Research")]),
    )
    .await;
    assert_eq!(
        rows,
        [ratings::Row {
            symbol: "ZZZ.B".into(),
            // The grade states its day alone.
            knowable_utc: ended("2026-12-15"),
            date: on("2026-12-15"),
            firm: "Zed Research".into(),
            analyst: Some("Pat Sample".into()),
            action: Some(RatingAction::Upgrade),
            grade_from: Some("Hold".into()),
            grade_to: Some("Buy".into()),
            target_to: dec("30"),
            price_then: dec("21.5"),
            url: Some("https://zed.example/target".into()),
            ..Default::default()
        }]
    );
    assert!(acts::to_batch(&rows).is_ok());
    assert_fills(&FACTS, EQUITY, DataProduct::Ratings, rows[0].filled());
}

#[tokio::test]
async fn another_day_another_firm_or_a_second_target_is_not_joined() {
    let rows = rated(
        &of_zzz(DataProduct::Ratings, &[]),
        json!([
            grade("2026-12-16", "Zed Research"),
            grade("2026-12-15", "Example Bank"),
            grade("2026-12-14", "Twice & Co"),
            grade("", "Undated"),
            grade("2026-12-14", ""),
        ]),
        json!([
            target("2026-12-15T09:30:00.000Z", "Zed Research"),
            target("2026-12-14T16:00:00.000Z", "Twice & Co"),
            target("2026-12-14T09:30:00.000Z", "Twice & Co"),
        ]),
    )
    .await;
    let got: Vec<_> = (rows.iter())
        .map(|row| (row.firm.as_str(), row.knowable_utc, row.action.is_some()))
        .collect();
    assert_eq!(
        got,
        [
            ("Zed Research", ended("2026-12-16"), true),
            ("Example Bank", ended("2026-12-15"), true),
            ("Zed Research", at("2026-12-15", "09:30:00"), false),
            ("Twice & Co", ended("2026-12-14"), true),
            ("Twice & Co", at("2026-12-14", "16:00:00"), false),
            ("Twice & Co", at("2026-12-14", "09:30:00"), false),
        ],
        "newest first"
    );
    assert!(
        rows.iter()
            .all(|row| row.action.is_some() != row.target_to.is_some())
    );
}

/// A grade states its day alone, so a read at a past instant, of a span or not,
/// leaves out that day's: the target it would join stays, known at its own
/// instant, and an older action takes its place under a `limit`.
#[tokio::test]
async fn a_past_read_holds_the_actions_known_by_then() {
    let of = |firm: &str, graded, targeted| (firm.to_string(), graded, targeted);
    let older = of("Example Bank", true, false);
    let apart = vec![of("Zed Research", false, true), older.clone()];
    let since = Some(ended("2026-11-30"));
    let afternoon = at("2026-12-11", "15:00:00");
    for (from, to, held) in [
        (None, at("2026-12-11", "09:00:00"), vec![older.clone()]),
        (None, afternoon, apart.clone()),
        (since, afternoon + 1, apart),
        // A span's last day is whole.
        (
            since,
            ended("2026-12-11"),
            vec![of("Zed Research", true, true), older],
        ),
    ] {
        let ask = Unit {
            from,
            to: Some(to),
            ..of_zzz(DataProduct::Ratings, &[])
        };
        let rows = rated(
            &ask,
            json!([
                grade("2026-12-11", "Zed Research"),
                grade("2026-12-08", "Example Bank")
            ]),
            json!([target("2026-12-11T09:30:00.000Z", "Zed Research")]),
        )
        .await;
        assert!(rows.iter().all(|row| row.knowable_utc <= to), "{rows:?}");
        let rows: Vec<_> = (rows.into_iter())
            .map(|row| (row.firm, row.action.is_some(), row.target_to.is_some()))
            .collect();
        assert_eq!(rows, held, "{from:?} to {to}");
    }
}

#[test]
fn todays_grade_is_known_once_read() {
    let today = actions(
        vec![grade("2026-12-21", "Zed Research")],
        Vec::new(),
        &Days::of(None, None),
        (NOON, NOON),
    );
    let rows = ratings_rows(&json!({ "rows": today }), NOON);
    assert_eq!(rows[0].knowable_utc, NOON);
}

#[tokio::test]
async fn the_markets_latest_are_us_stocks_known_at_their_new_york_instants() {
    let ask = ask(DataProduct::Ratings, None, &[]);
    let rows = rated(
        &ask,
        json!([
            told("ZZZ-B", "2026-12-11T10:00:00.000Z", "Zed Research"),
            told("ZZZ.L", "2026-12-11T09:45:00.000Z", "Zed Research"),
        ]),
        json!([target("2026-12-11T09:30:00.000Z", "Zed Research")]),
    )
    .await;
    assert_eq!(rows.len(), 1, "a foreign listing is none");
    let row = &rows[0];
    assert_eq!((row.symbol.as_str(), row.date), ("ZZZ.B", on("2026-12-11")));
    assert_eq!(
        row.knowable_utc,
        at("2026-12-11", "10:00:00"),
        "the later of the two, in New York for all its Z"
    );
    assert_eq!((row.action, &row.grade_from), (None, &None));

    let alone = json!([told("ZZZ-B", "2026-12-11T10:00:00.000Z", "Zed Research")]);
    let rows = rated(&ask, alone, json!([])).await;
    assert_eq!(rows[0].price_then, dec("20.5"));
    assert_eq!(rows[0].url.as_deref(), Some("https://zed.example/grade"));
}

#[test]
fn an_action_word_is_read_in_any_case_and_an_unsure_one_is_none() {
    for (word, read) in [
        ("upgrade", Some(RatingAction::Upgrade)),
        ("Upgrade", Some(RatingAction::Upgrade)),
        ("downgrade", Some(RatingAction::Downgrade)),
        ("initialise", Some(RatingAction::Initiate)),
        ("maintain", Some(RatingAction::Maintain)),
        ("Reiterate", Some(RatingAction::Reiterate)),
        ("hold", None),
        ("target", None),
    ] {
        assert_eq!(action(word), read, "{word}");
    }
}

#[tokio::test]
async fn a_target_is_the_split_adjusted_one_and_a_price_before_the_split_is_none() {
    for (adjusted, posted, target_to, price_then) in [
        (30, 43, "30", None),
        (60, 43, "60", dec("43")),
        (0, 43, "60", dec("43")),
        (60, 0, "60", None),
    ] {
        let mut raw = target("2026-12-15T09:30:00.000Z", "Zed Research");
        raw["priceTarget"] = 60.into();
        raw["adjPriceTarget"] = adjusted.into();
        raw["priceWhenPosted"] = posted.into();
        let rows = rated(&of_zzz(DataProduct::Ratings, &[]), json!([]), json!([raw])).await;
        assert_eq!(
            (rows[0].target_to, rows[0].price_then),
            (dec(target_to), price_then),
            "{adjusted} {posted}"
        );
    }
}

#[tokio::test]
async fn a_span_keeps_its_days_and_pages_targets_back_to_its_start() {
    let server = MockServer::start().await;
    for (page, stamp) in [
        ("0", "2026-12-17T09:30:00.000Z"),
        ("1", "2026-12-09T23:59:59.000Z"),
    ] {
        let full = vec![target(stamp, "Zed Research"); PAGE as usize];
        Mock::given(path("/stable/price-target-news"))
            .and(query_param("page", page))
            .and(query_param("limit", "250"))
            .respond_with(ok(&json!(full)))
            .expect(1)
            .mount(&server)
            .await;
    }
    let days = ["2026-12-16", "2026-12-15", "2026-12-10", "2026-12-09"];
    let grades = json!(days.map(|day| grade(day, "Example Bank")));
    Mock::given(path("/stable/grades"))
        .respond_with(ok(&grades))
        .mount(&server)
        .await;
    // Both ends midnight in New York: the 10th to the 15th.
    let asked = Unit {
        from: Some(ended("2026-12-09")),
        to: Some(ended("2026-12-15")),
        ..of_zzz(DataProduct::Ratings, &[])
    };
    let rows = ratings_rows(&answer(&client(&server), &asked).await.unwrap(), NOON);
    let kept: Vec<_> = rows.iter().map(|row| row.date).collect();
    assert_eq!(kept, [on("2026-12-15"), on("2026-12-10")]);
}

/// Five full pages of targets that stop short of the span's start say so.
#[tokio::test]
async fn targets_short_of_the_span_say_how_far_back_they_go() {
    let full = vec![target("2026-12-17T09:30:00.000Z", "Zed Research"); PAGE as usize];
    let (_server, c) = serving([
        ("grades", ok(&json!([grade("2026-12-01", "Example Bank")]))),
        ("price-target-news", ok(&json!(full))),
    ])
    .await;
    let since = |from| Unit {
        from,
        ..of_zzz(DataProduct::Ratings, &[])
    };
    let body = answer(&c, &since(Some(ended("2026-11-30")))).await.unwrap();
    let said = body["error"].as_str().expect("how far back");
    assert!(said.contains("2026-12-17"), "{said}");
    let body = answer(&c, &since(None)).await.unwrap();
    assert!(body.get("error").is_none(), "the latest is all it asks");
}

#[tokio::test]
async fn a_limit_sizes_the_markets_latest_and_not_a_stocks() {
    for (item, limit, routes) in [
        (
            None,
            None,
            [
                "grades-latest-news?page=0&limit=100",
                "price-target-latest-news?page=0&limit=100",
            ],
        ),
        (
            None,
            Some(7),
            [
                "grades-latest-news?page=0&limit=7",
                "price-target-latest-news?page=0&limit=7",
            ],
        ),
        (
            None,
            Some(5_000),
            [
                "grades-latest-news?page=0&limit=250",
                "price-target-latest-news?page=0&limit=250",
            ],
        ),
        (
            Some("equity:ZZZ.B"),
            Some(7),
            [
                "grades?symbol=ZZZ-B",
                "price-target-news?symbol=ZZZ-B&page=0&limit=250",
            ],
        ),
    ] {
        let (server, c) = answering(ok(&json!([told(
            "ZZZ-B",
            "2026-12-18T10:00:00.000Z",
            "Zed Research"
        )])))
        .await;
        let asked = Unit {
            limit,
            ..ask(DataProduct::Ratings, item, &[])
        };
        answer(&c, &asked).await.unwrap();
        assert_eq!(heard(&server).await, routes);
    }
}

/// What the plan has is served without what it lacks; any other failure of
/// either is the ask's.
#[tokio::test]
async fn one_route_off_the_plan_leaves_the_others_ratings() {
    let grades = || ok(&json!([grade("2026-12-15", "Zed Research")]));
    let targets = || ok(&json!([target("2026-12-15T09:30:00.000Z", "Zed Research")]));
    let gated = || text(402, RESTRICTED_BODY);
    let asked = of_zzz(DataProduct::Ratings, &[]);
    let read = async |grades, targets| {
        let (_server, c) = serving([("grades", grades), ("price-target-news", targets)]).await;
        answer(&c, &asked).await
    };
    let rows = |got: Result<Value, VendorError>| ratings_rows(&got.unwrap(), NOON);
    let graded = rows(read(grades(), gated()).await);
    assert_eq!((graded.len(), graded[0].target_to), (1, None));
    let targeted = rows(read(gated(), targets()).await);
    assert_eq!((targeted.len(), targeted[0].action), (1, None));
    for (grades, targets) in [(gated(), gated()), (gated(), ok(&json!([])))] {
        let got = read(grades, targets).await;
        assert!(no_source(&got, RESTRICTED_BODY), "{got:?}");
    }
    let got = read(text(402, OFF_PLAN), targets()).await;
    assert!(no_source(&got, OFF_PLAN), "{got:?}");
    for (grades, targets) in [
        (gated(), text(429, "")),
        (text(429, ""), gated()),
        (grades(), text(429, "")),
    ] {
        let got = read(grades, targets).await;
        assert!(
            matches!(got, Err(VendorError::RateLimited { .. })),
            "{got:?}"
        );
    }
}

/// The free plan: `limit` learned, the page kept.
#[tokio::test]
async fn a_plans_limit_of_targets_is_learned() {
    let (server, c) = serving([("grades", ok(&json!([])))]).await;
    Mock::given(query_param("limit", "5"))
        .respond_with(ok(&json!([target(
            "2026-12-15T09:30:00.000Z",
            "Zed Research"
        )])))
        .mount(&server)
        .await;
    Mock::given(path("/stable/price-target-news"))
        .respond_with(past_limit(5))
        .mount(&server)
        .await;
    let body = answer(&c, &of_zzz(DataProduct::Ratings, &[])).await;
    assert_eq!(ratings_rows(&body.unwrap(), NOON).len(), 1);
}

#[tokio::test]
async fn a_stocks_calls_are_a_row_each_newest_first_without_text() {
    let (server, c) = answering(ok(&json!([
        {"quarter": 2, "fiscalYear": 2026, "date": "2026-07-30"},
        {"quarter": 3, "fiscalYear": 2026, "date": "2026-10-29"},
        {"quarter": 1, "fiscalYear": "2026", "date": "2026-04-30"},
    ])))
    .await;
    let asked = of_zzz(DataProduct::Transcripts, &[]);
    let rows = transcripts_rows(&answer(&c, &asked).await.unwrap(), NOON);
    assert_eq!(
        rows[0],
        transcripts::Row {
            symbol: "ZZZ.B".into(),
            knowable_utc: ended("2026-10-29"),
            fiscal_year: Some(2026),
            fiscal_quarter: Some(3),
            date: on("2026-10-29"),
            ..Default::default()
        }
    );
    let calls: Vec<_> = (rows.iter())
        .map(|row| (row.fiscal_year, row.fiscal_quarter))
        .collect();
    assert_eq!(calls, [3, 2, 1].map(|quarter| (Some(2026), Some(quarter))));
    let route = "earning-call-transcript-dates?symbol=ZZZ-B";
    assert_eq!(heard(&server).await, [route]);
}

const CALL: &str = "Zed Corp third quarter call.\nOperator: Good day, and welcome.\nas a reminder: this call is recorded.\nPat Q. Sample: Thank you.\n\nWe sold more widgets.\nC.J. Example: One question.\nThe widget line grew. In short: it did well.\nOperator: Goodbye.";

#[tokio::test]
async fn a_call_is_a_row_for_each_speakers_turn_in_order() {
    let (server, c) = answering(ok(
        &json!([{"symbol": "ZZZ-B", "period": "Q3", "year": 2026,
        "date": "2026-10-29", "content": CALL}]),
    ))
    .await;
    let asked = of_zzz(DataProduct::Transcripts, &[("call", "2026Q3")]);
    let rows = transcripts_rows(&answer(&c, &asked).await.unwrap(), NOON);
    let route = "earning-call-transcript?symbol=ZZZ-B&year=2026&quarter=3";
    assert_eq!(heard(&server).await, [route]);
    let turns: Vec<_> = (rows.iter())
        .map(|row| {
            (
                row.turn.unwrap(),
                row.speaker.as_deref(),
                row.text.as_deref().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        turns,
        [
            (1, None, "Zed Corp third quarter call."),
            (
                2,
                Some("Operator"),
                "Good day, and welcome.\nas a reminder: this call is recorded."
            ),
            (
                3,
                Some("Pat Q. Sample"),
                "Thank you.\n\nWe sold more widgets."
            ),
            (
                4,
                Some("C.J. Example"),
                "One question.\nThe widget line grew. In short: it did well."
            ),
            (5, Some("Operator"), "Goodbye."),
        ]
    );
    for row in &rows {
        assert_eq!(
            (row.fiscal_year, row.fiscal_quarter, row.knowable_utc),
            (Some(2026), Some(3), ended("2026-10-29"))
        );
    }
    assert!(calls::to_batch(&rows).is_ok());
    let filled = rows.iter().flat_map(Filled::filled);
    assert_fills(&FACTS, EQUITY, DataProduct::Transcripts, filled);
}

#[test]
fn a_speaker_is_a_short_capitalised_name_and_no_sentence() {
    let long = format!("P{}", "a".repeat(NAME));
    for (name, speaks_) in [
        ("Operator", true),
        ("Pat Sample", true),
        ("Élodie Exemple", true),
        ("Pat Q. Sample Jr.", true),
        ("Pat Sample, Jr.", true),
        ("Pat Sample, CFA", true),
        ("Pat van der Sample", true),
        ("Pat du Sample", true),
        ("Pat dos Sample e Example", true),
        ("Pat ten Sample", true),
        ("Pat Sample and Lee Example", true),
        ("My second question", false),
        ("Fiscal 2027", false),
        ("Pat, thanks", false),
        (&long[..NAME], true),
        (&long, false),
        ("we expect", false),
        ("", false),
        ("It grew. Next", false),
        ("Up 3.5% on the year", false),
        ("So, to sum up", false),
        ("Why? Demand", false),
    ] {
        assert_eq!(speaks(name), speaks_, "{name}");
    }
}

#[tokio::test]
async fn a_quarter_with_no_call_is_no_source_naming_it() {
    for rows in [
        json!([]),
        json!([{"symbol": "ZZZ-B", "period": "Q3", "year": 2026, "date": "2026-10-29",
                "content": ""}]),
    ] {
        let (_server, c) = answering(ok(&rows)).await;
        let asked = of_zzz(DataProduct::Transcripts, &[("call", "2026Q3")]);
        let got = answer(&c, &asked).await;
        assert!(no_source(&got, "no 2026Q3 call of ZZZ.B"), "{got:?}");
    }
    let (_server, c) = answering(ok(&json!([]))).await;
    let got = answer(&c, &of_zzz(DataProduct::Transcripts, &[])).await;
    assert!(no_source(&got, "no transcripts of equity:ZZZ.B"), "{got:?}");
}

/// `PlanRefused` would have the hub end the list of calls too.
#[tokio::test]
async fn a_calls_text_off_the_plan_leaves_the_list_on() {
    let dates = json!([{"quarter": 3, "fiscalYear": 2026, "date": "2026-10-29"}]);
    let (_server, c) = serving([
        ("earning-call-transcript", text(402, RESTRICTED_BODY)),
        ("earning-call-transcript-dates", ok(&dates)),
    ])
    .await;
    let asked = of_zzz(DataProduct::Transcripts, &[("call", "2026Q3")]);
    let got = answer(&c, &asked).await;
    assert!(no_source(&got, RESTRICTED_BODY), "{got:?}");
    let list = answer(&c, &of_zzz(DataProduct::Transcripts, &[])).await;
    assert_eq!(list.unwrap()["rows"].as_array().map(Vec::len), Some(1));
}

#[tokio::test]
async fn an_ask_of_no_stock_or_another_word_is_unsent() {
    let (server, c) = answering(ok(&json!([]))).await;
    for asked in [
        ask(DataProduct::Estimates, None, &[]),
        ask(DataProduct::Transcripts, None, &[]),
        of_zzz(DataProduct::Estimates, &[("period", "ttm")]),
        of_zzz(DataProduct::Transcripts, &[("call", "Q3")]),
    ] {
        let got = answer(&c, &asked).await;
        assert!(matches!(got, Err(VendorError::Ask(_))), "{got:?}");
    }
    assert_eq!(sent(&server).await, 0);
}
