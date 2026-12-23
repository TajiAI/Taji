use taji_plugin::vendor::releases::events_ask;
use wiremock::ResponseTemplate;

use super::*;
use crate::source::answer;
use crate::tests::{RESTRICTED_BODY, answering, sent, text};

/// 2026-12-18 13:30Z.
const AT: i64 = 1_797_600_600;

fn row(event: &str, country: &str, unit: Value, [previous, estimate, actual]: [Value; 3]) -> Value {
    json!({"date": "2026-12-18 13:30:00", "country": country, "event": event, "currency": "USD",
           "previous": previous, "estimate": estimate, "actual": actual, "change": 0.1,
           "impact": "High", "changePercentage": 1.5, "unit": unit})
}

fn asked(countries: &[&str]) -> Unit {
    let day = |text: &str| text.parse().expect("a date");
    let countries: Vec<String> = countries.iter().map(ToString::to_string).collect();
    events_ask(day("2026-12-14"), day("2026-12-18"), &countries)
}

async fn events(rows: Value, countries: &[&str]) -> Vec<Event> {
    let (_server, client) = answering(ResponseTemplate::new(200).set_body_json(rows)).await;
    let body = answer(&client, &asked(countries)).await.expect("events");
    releases::events_of(&body).expect("the kernel's rows")
}

#[tokio::test]
async fn an_event_is_its_name_its_period_and_its_figures_in_ones() {
    let got = events(
        json!([
            row(
                "Non Farm Payrolls (Nov)",
                "US",
                json!("K"),
                [json!(120), json!(150.5), json!(-6)]
            ),
            row(
                "Balance of Trade (Q3)",
                "UK",
                json!("B"),
                [json!(-61.2), json!(null), json!(-60)]
            ),
            row(
                "Initial Jobless Claims (Dec/12)",
                "US",
                json!("K"),
                [json!(220), json!(null), json!(null)]
            ),
            row(
                "Inflation Rate MoM (Nov)",
                "US",
                json!("%"),
                [json!(0.3), json!(0.25), json!(0.2)]
            ),
            row(
                "Services PMI (Dec)",
                "US",
                json!(null),
                [json!(51.1), json!(null), json!(52.4)]
            ),
            row(
                "Full Year GDP Growth (2025)",
                "DE",
                json!("%"),
                [json!(1), json!(null), json!(2)]
            ),
        ]),
        &[],
    )
    .await;
    let of = |e: &Event| {
        let figures = [&e.prior, &e.estimate, &e.actual].map(|f| f.clone().unwrap_or_default());
        let period = e.period.clone().unwrap_or_default();
        (
            e.name.clone(),
            e.country.clone(),
            period,
            figures.join(" "),
            e.measure,
        )
    };
    let row = |name: &str, country: &str, period: &str, figures: &str, measure| {
        (
            name.to_string(),
            country.to_string(),
            period.to_string(),
            figures.to_string(),
            measure,
        )
    };
    let (count, percent) = (Some(Measure::Count), Some(Measure::Percent));
    assert_eq!(
        got.iter().map(of).collect::<Vec<_>>(),
        [
            row(
                "Non Farm Payrolls",
                "US",
                "Nov",
                "120000 150500 -6000",
                count
            ),
            row(
                "Balance of Trade",
                "GB",
                "Q3",
                "-61200000000  -60000000000",
                count
            ),
            row("Initial Jobless Claims", "US", "Dec/12", "220000  ", count),
            row("Inflation Rate MoM", "US", "Nov", "0.3 0.25 0.2", percent),
            row("Services PMI", "US", "Dec", "51.1  52.4", None),
            row("Full Year GDP Growth (2025)", "DE", "", "1  2", percent),
        ]
    );
    assert!(got.iter().all(|event| event.time == AT));
}

/// U-6 has no period beside the unemployment rate's; a decision has none and
/// is alone, and so is another country's rate.
#[tokio::test]
async fn an_undated_row_beside_a_dated_one_of_its_name_is_another_series() {
    let rate = |event, country, figure| {
        row(
            event,
            country,
            json!("%"),
            [json!(4), json!(4), json!(figure)],
        )
    };
    let got = events(
        json!([
            rate("Unemployment Rate", "US", 7.9),
            rate("Unemployment Rate (Nov)", "US", 4.1),
            rate("Unemployment Rate", "CA", 6.2),
            rate("Fed Interest Rate Decision", "US", 3.75),
        ]),
        &[],
    )
    .await;
    let figures: Vec<_> = (got.iter())
        .filter_map(|event| event.actual.as_deref())
        .collect();
    assert_eq!(figures, ["4.1", "6.2", "3.75"]);
}

#[tokio::test]
async fn the_countries_asked_are_kept_by_their_iso_codes() {
    let of = |country| {
        row(
            "Retail Sales MoM (Nov)",
            country,
            json!("%"),
            [json!(1), json!(1), json!(1)],
        )
    };
    let rows = json!([of("US"), of("UK"), of("JP")]);
    let got = events(rows, &["GB", "JP"]).await;
    let countries: Vec<_> = got.iter().map(|event| event.country.as_str()).collect();
    assert_eq!(countries, ["GB", "JP"]);
}

#[tokio::test]
async fn a_calendar_off_the_plan_is_refused_and_asked_once() {
    let (server, client) = answering(text(402, RESTRICTED_BODY)).await;
    for _ in 0..2 {
        let refused = answer(&client, &asked(&[])).await;
        assert!(
            matches!(refused, Err(VendorError::PlanRefused(_))),
            "{refused:?}"
        );
    }
    assert_eq!(sent(&server).await, 1);
}

/// An ask for release dates or a series' vintages is another role's.
#[tokio::test]
async fn an_ask_for_anything_but_the_calendar_is_no_source_unsent() {
    let (server, client) = answering(text(200, "[]")).await;
    let day = "2026-12-14".parse().expect("a date");
    let refused = answer(&client, &releases::dates_ask(day, day)).await;
    assert!(
        matches!(refused, Err(VendorError::NoSource(_))),
        "{refused:?}"
    );
    assert_eq!(sent(&server).await, 0);
}
