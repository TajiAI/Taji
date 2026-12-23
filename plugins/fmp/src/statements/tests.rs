use std::collections::BTreeMap;

use taji_plugin::vendor::assert_fills;
use taji_plugin::vendor::brokerage::read::Filled;
use taji_plugin::vendor::brokerage::reference::Unit as Of;
use taji_plugin::vendor::brokerage::reference::fundamentals::to_batch;
use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass, Subject};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::source::{FACTS, answer};
use crate::tests::{RESTRICTED_BODY, answering, client, past_limit, sent};

/// When a test's answer was fetched.
const SEEN: i64 = 1_797_863_400;

fn ask(kind: &str, item: &str) -> Unit {
    let item: Subject = item.parse().expect("an item");
    Unit {
        product: DataProduct::Fundamentals,
        class: item.class().expect("a class"),
        asked: Some(item),
        from: None,
        to: None,
        limit: None,
        words: BTreeMap::from([("kind".into(), kind.into())]),
        refresh: false,
    }
}

fn utc(text: &str) -> i64 {
    text.parse::<jiff::Timestamp>().unwrap().as_second()
}

/// A made-up statement row: `figures`, each `times` over, under the fields
/// every statement states.
fn filed(period: &str, times: i64, figures: &Value) -> Value {
    let mut row = json!({"date": "2026-06-30", "symbol": "ZZ-B", "reportedCurrency": "USD",
                         "cik": "0000000001", "filingDate": "2026-07-31",
                         "acceptedDate": "2026-07-31 16:05:09", "fiscalYear": "2026",
                         "period": period});
    for (field, figure) in figures.as_object().unwrap() {
        row[field] = json!(figure.as_i64().unwrap() * times);
    }
    row
}

fn body(kind: &str, annual: &[Value], quarterly: &[Value]) -> Value {
    json!({"symbol": "ZZ.B", "kind": kind, "annual": annual, "quarterly": quarterly})
}

/// The rows of one annual `figures`.
fn year(kind: &str, figures: &Value) -> Vec<Row> {
    rows(&body(kind, &[filed("FY", 1, figures)], &[]), SEEN)
}

fn value(rows: &[Row], line: Line) -> Option<i64> {
    let row = rows.iter().find(|row| row.line == Some(line))?;
    Some(row.value.unwrap().try_into().unwrap())
}

/// One year of `figures` and a third quarter of a quarter of them are exactly
/// `want`, and fill what [`FACTS`] declares.
fn maps(kind: &str, figures: &Value, want: &[(Line, i64)]) {
    let answer = body(kind, &[filed("FY", 4, figures)], &[filed("Q3", 1, figures)]);
    let rows = rows(&answer, SEEN);
    assert!(to_batch(&rows).is_ok());
    let period = |period| {
        let mut got: Vec<(&str, i64)> = (rows.iter().filter(|row| row.period == Some(period)))
            .map(|row| {
                let value = row.value.unwrap().try_into().unwrap();
                (row.line.unwrap().word(), value)
            })
            .collect();
        got.sort_unstable();
        got
    };
    let want = |times| {
        let mut want: Vec<(&str, i64)> = (want.iter())
            .map(|(line, value)| (line.word(), value * times))
            .collect();
        want.sort_unstable();
        want
    };
    assert_eq!(period(Period::Annual), want(4));
    assert_eq!(period(Period::Quarterly), want(1));
    for row in &rows {
        let annual = row.period == Some(Period::Annual);
        assert_eq!(row.symbol, "ZZ.B");
        assert_eq!(row.kind.unwrap().word(), kind);
        assert_eq!(row.fiscal_year, Some(2026));
        assert_eq!(row.fiscal_quarter, (!annual).then_some(3));
        assert_eq!(row.period_end_date, "2026-06-30".parse().ok());
        assert_eq!(row.unit, Some(Of::USD));
        assert_eq!(row.accession, None);
    }
    assert_fills(
        &FACTS,
        InstrumentClass::Equity,
        DataProduct::Fundamentals,
        rows.iter().flat_map(Row::filled),
    );
}

#[test]
fn an_income_statement_maps_line_by_line() {
    let figures = json!({
        "revenue": 1000, "costOfRevenue": 400, "grossProfit": 600, "operatingExpenses": 350,
        "operatingIncome": 250, "totalOtherIncomeExpensesNet": -20, "incomeBeforeTax": 230,
        "incomeTaxExpense": 50, "netIncomeFromContinuingOperations": 180,
        "netIncomeFromDiscontinuedOperations": 10, "netIncome": 183, "bottomLineNetIncome": 181,
        // Read into no line.
        "ebitda": 300, "interestExpense": 30,
    });
    maps(
        "income",
        &figures,
        &[
            (Line::Revenue, 1000),
            (Line::CostOfRevenue, -400),
            (Line::GrossProfit, 600),
            (Line::TotalOperatingExpenses, -350),
            (Line::OperatingIncome, 250),
            (Line::TotalOtherIncomeExpense, -20),
            (Line::IncomeBeforeIncomeTaxes, 230),
            (Line::IncomeTaxes, -50),
            (Line::NetIncome, 190),
            (Line::NoncontrollingInterest, 7),
            (Line::NetIncomeCommon, 181),
            (Line::DiscontinuedOperations, 10),
        ],
    );
}

#[test]
fn a_balance_sheet_maps_line_by_line() {
    let figures = Value::from_iter([
        ("cashAndCashEquivalents", 101),
        ("shortTermInvestments", 102),
        ("accountsReceivables", 103),
        ("otherReceivables", 104),
        ("inventory", 105),
        ("prepaids", 6),
        ("otherCurrentAssets", 100),
        ("totalCurrentAssets", 621),
        ("longTermInvestments", 107),
        ("propertyPlantEquipmentNet", 108),
        ("taxAssets", 109),
        ("goodwill", 110),
        ("intangibleAssets", 111),
        ("otherNonCurrentAssets", 112),
        ("totalNonCurrentAssets", 657),
        ("totalAssets", 1278),
        ("shortTermDebt", 40),
        ("capitalLeaseObligationsCurrent", 5),
        ("accountPayables", 114),
        ("taxPayables", 115),
        ("deferredRevenue", 116),
        ("otherCurrentLiabilities", 117),
        ("totalCurrentLiabilities", 507),
        ("longTermDebt", 200),
        ("capitalLeaseObligationsNonCurrent", 30),
        ("deferredTaxLiabilitiesNonCurrent", 118),
        ("otherNonCurrentLiabilities", 119),
        ("totalNonCurrentLiabilities", 467),
        ("totalLiabilities", 974),
        ("preferredStock", 21),
        ("commonStock", 22),
        ("additionalPaidInCapital", 123),
        ("retainedEarnings", 224),
        ("treasuryStock", -90),
        ("accumulatedOtherComprehensiveIncomeLoss", -16),
        ("totalStockholdersEquity", 284),
        ("minorityInterest", 20),
        ("totalEquity", 304),
        ("totalLiabilitiesAndTotalEquity", 1278),
        // Read into no line.
        ("accruedExpenses", 9),
        ("totalDebt", 275),
        ("netDebt", 174),
    ]);
    maps(
        "balance",
        &figures,
        &[
            (Line::CashAndEquivalents, 101),
            (Line::ShortTermInvestments, 102),
            (Line::AccountsReceivable, 103),
            (Line::OtherReceivables, 104),
            (Line::Inventories, 105),
            (Line::OtherCurrentAssets, 106),
            (Line::TotalCurrentAssets, 621),
            (Line::LongTermInvestments, 107),
            (Line::PropertyPlantEquipmentNet, 108),
            (Line::DeferredTaxAssets, 109),
            (Line::Goodwill, 110),
            (Line::IntangibleAssetsNet, 111),
            (Line::OtherNonCurrentAssets, 112),
            (Line::TotalNonCurrentAssets, 657),
            (Line::TotalAssets, 1278),
            (Line::DebtCurrent, 45),
            (Line::AccountsPayable, 114),
            (Line::IncomeTaxPayable, 115),
            (Line::DeferredRevenueCurrent, 116),
            (Line::OtherCurrentLiabilities, 117),
            (Line::TotalCurrentLiabilities, 507),
            (Line::LongTermDebt, 230),
            (Line::DeferredTaxLiabilities, 118),
            (Line::OtherNonCurrentLiabilities, 119),
            (Line::TotalNonCurrentLiabilities, 467),
            (Line::TotalLiabilities, 974),
            (Line::PreferredStock, 21),
            (Line::CommonStock, 22),
            (Line::AdditionalPaidInCapital, 123),
            (Line::RetainedEarnings, 224),
            (Line::TreasuryStock, -90),
            (Line::AccumulatedOtherComprehensiveIncome, -16),
            (Line::ShareholdersEquity, 284),
            (Line::MinorityInterest, 20),
            (Line::TotalEquity, 304),
            (Line::TotalLiabilitiesAndEquity, 1278),
        ],
    );
}

#[test]
fn a_cash_flow_statement_maps_line_by_line() {
    let figures = json!({
        "netIncome": 190, "depreciationAndAmortization": 60, "deferredIncomeTax": -11,
        "accountsReceivables": -12, "inventory": -13, "accountsPayables": 14,
        "netCashProvidedByOperatingActivities": 228, "capitalExpenditure": -70,
        "acquisitionsNet": -35, "otherInvestingActivities": 15,
        "netCashProvidedByInvestingActivities": -90, "commonStockIssuance": 16,
        "commonStockRepurchased": -80, "netDividendsPaid": -27, "commonDividendsPaid": -25,
        "netCashProvidedByFinancingActivities": -91,
        // Read into no line.
        "longTermNetDebtIssuance": 8, "freeCashFlow": 158,
    });
    maps(
        "cash_flow",
        &figures,
        &[
            (Line::CashFlowNetIncome, 190),
            (Line::DepreciationAndAmortization, 60),
            (Line::DeferredIncomeTaxes, -11),
            (Line::ChangeInAccountsReceivable, -12),
            (Line::ChangeInInventories, -13),
            (Line::ChangeInAccountsPayable, 14),
            (Line::OperatingCashFlow, 228),
            (Line::Capex, -70),
            (Line::PurchaseOfBusiness, -35),
            (Line::OtherInvestingActivities, 15),
            (Line::InvestingCashFlow, -90),
            (Line::SaleOfStock, 16),
            (Line::RepurchaseOfStock, -80),
            (Line::DividendsPaid, -27),
            (Line::CommonDividendsPaid, -25),
            (Line::FinancingCashFlow, -91),
        ],
    );
}

#[test]
fn a_figure_of_0_gives_no_row() {
    let rows = year(
        "balance",
        &json!({"totalAssets": 9, "goodwill": 0, "shortTermDebt": 0,
                "capitalLeaseObligationsCurrent": 0, "longTermDebt": 0,
                "capitalLeaseObligationsNonCurrent": 4}),
    );
    let lines: Vec<Line> = rows.iter().filter_map(|row| row.line).collect();
    assert_eq!(lines, [Line::TotalAssets, Line::LongTermDebt]);
    assert_eq!(value(&rows, Line::LongTermDebt), Some(4));
}

#[test]
fn a_noncontrolling_interest_is_stated_where_there_is_one() {
    let share = |whole: i64, parents: i64| {
        let figures = json!({"netIncomeFromContinuingOperations": whole, "netIncome": parents});
        value(&year("income", &figures), Line::NoncontrollingInterest)
    };
    assert_eq!(share(190, 183), Some(7));
    assert_eq!(share(190, 194), Some(-4), "its share of a loss");
    assert_eq!(share(190, 190), None);
    assert_eq!(share(190, 0), None, "a net income FMP does not hold");
    assert_eq!(share(0, 183), None);
}

#[test]
fn a_positive_acquisitions_net_buys_no_business() {
    let bought = |net: i64| {
        let figures = json!({"acquisitionsNet": net});
        value(&year("cash_flow", &figures), Line::PurchaseOfBusiness)
    };
    assert_eq!((bought(-35), bought(35)), (Some(-35), None));
}

#[test]
fn a_statement_is_known_when_its_filing_was_accepted() {
    let known = |accepted: Value, filed_on: Value| {
        let mut row = filed("FY", 1, &json!({"revenue": 1}));
        row["acceptedDate"] = accepted;
        row["filingDate"] = filed_on;
        rows(&body("income", &[row], &[]), SEEN)[0].knowable_utc
    };
    let day = json!("2026-07-31");
    assert_eq!(
        known(json!("2026-01-30 06:01:26"), json!("2026-01-30")),
        utc("2026-01-30T11:01:26Z"),
        "winter"
    );
    assert_eq!(
        known(json!("2026-07-31 16:05:09"), day.clone()),
        utc("2026-07-31T20:05:09Z"),
        "summer"
    );
    assert_eq!(
        known(Value::Null, day),
        utc("2026-08-01T04:00:00Z"),
        "once its filing day has ended"
    );
    assert_eq!(known(Value::Null, Value::Null), SEEN);
    assert!(
        !(FACTS.now_only).contains(&(InstrumentClass::Equity, DataProduct::Fundamentals)),
        "a past `at` is answered"
    );
}

#[test]
fn a_statement_is_in_the_currency_it_reports() {
    let mut row = filed("FY", 1, &json!({"revenue": 1}));
    row["reportedCurrency"] = json!("JPY");
    let unit = |row: &Value| {
        let rows = rows(&body("income", std::slice::from_ref(row), &[]), SEEN);
        rows.first().map(|row| row.unit.unwrap().word().to_string())
    };
    assert_eq!(unit(&row).as_deref(), Some("jpy"));
    row["reportedCurrency"] = Value::Null;
    assert_eq!(unit(&row), None, "a figure in no currency is not served");
}

#[tokio::test]
async fn a_statement_asks_its_own_route_at_the_limit_the_plan_allows() {
    let figures = json!({"revenue": 1, "totalAssets": 1, "netIncome": 1});
    for (kind, route) in [
        ("income", "/stable/income-statement"),
        ("balance", "/stable/balance-sheet-statement"),
        ("cash_flow", "/stable/cash-flow-statement"),
    ] {
        let server = MockServer::start().await;
        for (period, of) in [("annual", "FY"), ("quarter", "Q3")] {
            Mock::given(path(route))
                .and(query_param("symbol", "ZZ-B"))
                .and(query_param("period", period))
                .and(query_param("limit", "5"))
                .respond_with(ResponseTemplate::new(200).set_body_json([filed(of, 1, &figures)]))
                .expect(1)
                .mount(&server)
                .await;
        }
        Mock::given(query_param("limit", "30"))
            .respond_with(past_limit(5))
            .expect(1)
            .mount(&server)
            .await;
        let got = read(&client(&server), &ask(kind, "equity:ZZ.B"))
            .await
            .unwrap();
        assert_eq!(
            got,
            body(
                kind,
                &[filed("FY", 1, &figures)],
                &[filed("Q3", 1, &figures)]
            )
        );
        assert_eq!(sent(&server).await, 3, "{kind}");
    }
}

#[tokio::test]
async fn a_kind_off_the_plan_ends_that_ask_alone_in_fmps_words_and_an_empty_answer_is_no_source() {
    let restricted = ResponseTemplate::new(402).set_body_string("Restricted Endpoint: no");
    let empty = ResponseTemplate::new(200).set_body_json(json!([]));
    let unheld = [filed("FY", 1, &json!({"revenue": 0}))];
    let unheld = ResponseTemplate::new(200).set_body_json(unheld);
    for kind in KINDS {
        let ask = ask(kind.word(), "equity:ZZZ");
        let (_server, c) = answering(restricted.clone()).await;
        let got = read(&c, &ask).await;
        assert!(
            matches!(&got, Err(VendorError::NoSource(why)) if why.contains("Restricted Endpoint")),
            "{got:?}"
        );
        for none in [&empty, &unheld] {
            let (_server, c) = answering(none.clone()).await;
            let got = read(&c, &ask).await;
            assert!(matches!(got, Err(VendorError::NoSource(_))), "{got:?}");
        }
    }
}

#[tokio::test]
async fn a_float_is_a_snapshot_known_when_fetched() {
    let server = MockServer::start().await;
    let stated = json!([{"symbol": "ZZ-B", "date": "2026-12-20 04:00:00", "freeFloat": 90.0,
                         "floatShares": 900, "outstandingShares": 1000, "source": null}]);
    Mock::given(path("/stable/shares-float"))
        .and(query_param("symbol", "ZZ-B"))
        .respond_with(ResponseTemplate::new(200).set_body_json(stated))
        .expect(1)
        .mount(&server)
        .await;
    let got = read(&client(&server), &ask("float", "equity:ZZ.B"))
        .await
        .unwrap();
    let want = Row {
        symbol: "ZZ.B".into(),
        knowable_utc: SEEN,
        kind: Some(FundamentalKind::Float),
        period: Some(Period::Snapshot),
        line: Some(Line::Float),
        value: Some(900.into()),
        unit: Some(Of::Shares),
        ..Row::default()
    };
    assert_eq!(rows(&got, SEEN), [want]);
}

/// The first case's plan has both routes, the next lacks one, the last each.
#[tokio::test]
async fn analysts_views_are_counts_and_targets_and_a_route_off_the_plan_is_left_out() {
    let targets = json!([{"symbol": "ZZ-B", "targetHigh": 15.0, "targetLow": 9.5,
                          "targetConsensus": 12.25, "targetMedian": 12.0}]);
    let grades = json!([{"symbol": "ZZ-B", "strongBuy": 1, "buy": 7, "hold": 3, "sell": 0,
                         "strongSell": 0, "consensus": "Buy"}]);
    let gated = || ResponseTemplate::new(402).set_body_string(RESTRICTED_BODY);
    let ok = |rows: &Value| ResponseTemplate::new(200).set_body_json(rows);
    let target = [
        (Line::TargetPrice, "12.25"),
        (Line::TargetHigh, "15.0"),
        (Line::TargetLow, "9.5"),
    ];
    let views = [
        (Line::AnalystBuy, "8"),
        (Line::AnalystHold, "3"),
        (Line::AnalystSell, "0"),
    ];
    for (target_answer, grades_answer, want) in [
        (ok(&targets), ok(&grades), [target, views].concat()),
        (gated(), ok(&grades), views.to_vec()),
        (gated(), gated(), Vec::new()),
    ] {
        let server = MockServer::start().await;
        for (route, answer) in [
            ("/stable/price-target-consensus", target_answer),
            ("/stable/grades-consensus", grades_answer),
        ] {
            Mock::given(path(route))
                .and(query_param("symbol", "ZZ-B"))
                .respond_with(answer)
                .mount(&server)
                .await;
        }
        let got = read(&client(&server), &ask("analyst", "equity:ZZ.B")).await;
        if want.is_empty() {
            let Err(VendorError::NoSource(why)) = got else {
                panic!("{got:?}")
            };
            assert!(why.contains("Restricted Endpoint"), "{why}");
            continue;
        }
        let rows = rows(&got.unwrap(), SEEN);
        let held: Vec<_> = (rows.iter())
            .map(|row| (row.line.unwrap(), row.value.unwrap()))
            .collect();
        let want: Vec<_> = (want.iter())
            .map(|(line, value)| (*line, value.parse().unwrap()))
            .collect();
        assert_eq!(held, want);
        assert!(rows.iter().all(|row| row.knowable_utc == SEEN
            && row.period == Some(Period::Snapshot)
            && row.kind == Some(FundamentalKind::Analyst)));
    }
}

#[tokio::test]
async fn a_kind_or_an_item_fmp_lacks_is_no_source_unsent() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;
    let c = client(&server);
    for (kind, item) in [
        ("ratios", "equity:ZZZ"),
        ("short_interest", "equity:ZZZ"),
        ("income", "index:$SPX"),
    ] {
        let got = answer(&c, &ask(kind, item)).await;
        assert!(matches!(got, Err(VendorError::NoSource(_))), "{got:?}");
    }
    assert_eq!(sent(&server).await, 0);
}
