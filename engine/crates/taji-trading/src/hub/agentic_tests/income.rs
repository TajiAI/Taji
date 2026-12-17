//! Robinhood Agentic's income fundamentals read end to end over a fake session.

use serde_json::{Value, json};
use taji_brokerage::{DataProduct, InstrumentClass, Subject};
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::chain::{base, frame, robinhood};
use super::raw::held;
use crate::hub::Hub;
use crate::hub::products::Unit;
use crate::hub::read::sole_body;
use crate::hub::tests::{FakeStream, as_get, store as a_store};

async fn financials_tool(server: &MockServer, period: &str, data: &Value) {
    Mock::given(method("POST"))
        .and(path("/mcp/trading"))
        .and(body_partial_json(json!({
            "method": "tools/call",
            "params": {"name": "get_financials", "arguments": {"period": period}},
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(frame(data)))
        .mount(server)
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_income_read_serves_annual_and_quarterly_rows() {
    let both: Value = serde_json::from_str(include_str!(
        "../../../../../../plugins/robinhood-agentic/tests/fixtures/financials.json"
    ))
    .expect("the fixture frames");

    let server = base().await;
    for period in ["annual", "quarterly"] {
        financials_tool(&server, period, &both[period]["data"]).await;
    }

    let (_tmp, store) = a_store();
    let hub = Hub::sourced(
        vec![(taji_robinhood::provider(), FakeStream::new())],
        held(&server.uri()),
        tokio::runtime::Handle::current(),
        store,
    );
    let ask = Unit {
        product: DataProduct::Fundamentals,
        class: InstrumentClass::Equity,
        asked: Some(Subject::of_row(InstrumentClass::Equity, "AAPL").expect("an item")),
        from: None,
        to: None,
        limit: None,
        words: [("kind".to_string(), "income".to_string())].into(),
        refresh: false,
    };

    let body =
        sole_body(hub.fetch_cut(&as_get(&ask), &robinhood()).await).expect("income fundamentals");
    assert_eq!(body["provider"], "robinhood-agentic", "{body}");
    let rows = body["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 4, "{body}");

    let expected = [
        (
            "annual",
            2026,
            Value::Null,
            "2026-09-26",
            400_000_000_000.0,
            200_000_000_000.0,
            100_000_000_000.0,
        ),
        (
            "annual",
            2025,
            Value::Null,
            "2025-09-27",
            300_000_000_000.0,
            150_000_000_000.0,
            60_000_000_000.0,
        ),
        (
            "quarterly",
            2026,
            json!(4),
            "2026-09-26",
            100_000_000_000.0,
            50_000_000_000.0,
            25_000_000_000.0,
        ),
        (
            "quarterly",
            2026,
            json!(3),
            "2026-06-27",
            90_000_000_000.0,
            45_000_000_000.0,
            18_000_000_000.0,
        ),
    ];

    for (row, (period, year, quarter, end_date, revenue, gross_profit, net_income)) in
        rows.iter().zip(expected)
    {
        assert_eq!(row["symbol"], "AAPL", "{row}");
        assert_eq!(row["period"], period, "{row}");
        assert_eq!(row["fiscal_year"], year, "{row}");
        assert_eq!(row["fiscal_quarter"], quarter, "{row}");
        assert_eq!(row["period_end_date"], end_date, "{row}");
        assert_eq!(row["revenue"], revenue, "{row}");
        assert_eq!(row["gross_profit"], gross_profit, "{row}");
        assert_eq!(row["net_income"], net_income, "{row}");
        assert!(row.get("net_margin").is_none(), "no net_margin row: {row}");
    }
}
