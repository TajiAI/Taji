//! Databento's billed reads (the contract: `taji-live`'s header):
//! `DATABENTO_LIVE=1 cargo test -p taji-databento --test live -- --ignored
//! --test-threads=1`. Every test is a SKIP unless `DATABENTO_LIVE=1` is in the
//! process environment (`vendor_live.sh` never sets it) and `DATABENTO_API_KEY`
//! is set (the process or the `.env` `TAJI_LIVE_ENV` names).
//!
//! `equity_bars_1d` is the smallest request the plugin makes: SPY, one UTC day
//! (2026-10-28), `ohlcv-1d` on `EQUS.SUMMARY`, one record of about 56 bytes.
//! Estimated cost: well under $0.01. `metadata.get_cost` (unbilled) prices it
//! first and the test fails, buying nothing, above a $1.00 cap.
//!
//! `opra_option_flow_hour_is_recorded` prices an hour of `SPY.OPT` `tcbbo` and
//! its day's `definition`, and buys only with `DATABENTO_BUY_OK=1`, your
//! yes on the printed cost.

use std::path::Path;

use rust_decimal::Decimal;
use taji_brokerage::egress::{Egress, Grant};
use taji_databento::{DatabentoClient, HOSTS, KEY, SUMMARY, Stype, bar_of, decode, definition_of};
use zeroize::Zeroizing;

const CAP: Decimal = Decimal::ONE;

/// The client of the process's key, or the cell's SKIP.
fn client(cell: &dyn Fn(&str)) -> Option<DatabentoClient> {
    if std::env::var("DATABENTO_LIVE").as_deref() != Ok("1") {
        cell("SKIP DATABENTO_LIVE_unset");
        return None;
    }
    let Some(key) = taji_live::env::secret("DATABENTO_API_KEY").filter(|k| !k.trim().is_empty())
    else {
        cell("SKIP no_credentials");
        return None;
    };
    let login = Egress::new().admit(Grant {
        plugin: "databento",
        record: "databento",
        identity: &[KEY],
        fields: vec![(KEY, Zeroizing::new(key.trim().to_owned()))],
        hosts: HOSTS,
        reveal: &[KEY],
    });
    Some(DatabentoClient::new(login))
}

#[tokio::test]
#[ignore = "billed: needs DATABENTO_LIVE=1 and DATABENTO_API_KEY"]
async fn equity_bars_1d() {
    let cell = |outcome: &str| taji_live::cell("databento", "equity", "bars_1d", outcome);
    let Some(client) = client(&cell) else {
        return;
    };
    let start = jiff::civil::date(2026, 10, 28)
        .at(0, 0, 0, 0)
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .expect("a UTC time")
        .timestamp()
        .as_second();
    let end = start + 86_400;
    let cost = client
        .get_cost(SUMMARY, "ohlcv-1d", Stype::RawSymbol, "SPY", start, end)
        .await
        .unwrap_or_else(|e| panic!("SPY cost: {e}"));
    assert!(cost <= CAP, "SPY priced {cost}, over the {CAP} cap");
    let rows = client
        .get_range(
            SUMMARY,
            "ohlcv-1d",
            Stype::RawSymbol,
            "SPY",
            start,
            end,
            bar_of,
        )
        .await
        .unwrap_or_else(|e| panic!("SPY bars: {e}"));
    assert_eq!(rows.len(), 1, "SPY 2026-10-28: one daily bar");
    cell("PASS");
}

/// 2026-11-25 15:00 UTC, the hour's start; its day's midnight is where the definitions run from.
const HOUR: i64 = 1_795_618_800;
const DAY: i64 = HOUR - 15 * 3_600;

#[tokio::test]
#[ignore = "billed: needs DATABENTO_LIVE=1, DATABENTO_API_KEY and DATABENTO_BUY_OK=1"]
async fn opra_option_flow_hour_is_recorded() {
    let cell = |outcome: &str| taji_live::cell("databento", "option", "option_flow", outcome);
    let Some(client) = client(&cell) else {
        return;
    };
    let asks = [("tcbbo", HOUR), ("definition", DAY)];
    // `DATABENTO_FLOW_MINUTES` shortens the span from 15:00 (60 when unset).
    let minutes: i64 =
        std::env::var("DATABENTO_FLOW_MINUTES").map_or(60, |m| m.parse().expect("minutes"));
    let end = HOUR + 60 * minutes;
    let mut cost = Decimal::ZERO;
    for (schema, from) in asks {
        let part = client
            .get_cost("OPRA.PILLAR", schema, Stype::Parent, "SPY.OPT", from, end)
            .await
            .unwrap_or_else(|e| panic!("SPY.OPT {schema} cost: {e}"));
        taji_live::note(&format!("{schema}: {part} USD"));
        cost += part;
    }
    taji_live::note(&format!("option_flow recording priced at {cost} USD"));
    if std::env::var("DATABENTO_BUY_OK").as_deref() != Ok("1") {
        cell(&format!("SKIP buy_unconfirmed cost={cost}"));
        return;
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/option_flow/recorded");
    std::fs::create_dir_all(&dir).expect("the recorded dir");
    let mut definitions = Vec::new();
    for (schema, from) in asks {
        let (body, _) = client
            .get_range_bytes("OPRA.PILLAR", schema, Stype::Parent, "SPY.OPT", from, end)
            .await
            .unwrap_or_else(|e| panic!("SPY.OPT {schema}: {e}"));
        std::fs::write(dir.join(format!("{schema}.dbn.zst")), &body).expect("a recorded body");
        if schema == "definition" {
            definitions = decode(&body[..], definition_of).expect("the definitions");
        }
    }
    let span = format!(r#"{{"symbols": "equity:SPY", "from": {HOUR}, "to": {end}}}"#);
    std::fs::write(dir.join("span.json"), span).expect("span.json");
    let stated: std::collections::BTreeSet<_> =
        definitions.iter().filter_map(|d| d.multiplier).collect();
    let bare = definitions
        .iter()
        .filter(|d| d.multiplier.is_none())
        .count();
    taji_live::note(&format!(
        "{} definitions; multipliers {stated:?}; {bare} state none",
        definitions.len()
    ));
    // The 2026-11-25 recording's 12,540 definitions left every multiplier field undefined, so premiums are null.
    cell("PASS");
}
