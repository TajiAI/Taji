//! RH7 T3: an equity's `statistics` `iv` history off the chart's `{=d}` `Candle` rows, over the fake page and the fake
//! Legend MCP on a paused clock, entered through the source's read.

use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::{Value, json};
use taji_plugin::vendor::VendorError;
use taji_plugin::vendor::brokerage::data_request::Interval;
use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass};
use tokio::time::{Instant, sleep};

use super::deep_history::{intervals, reloads, rig_on, until_reloads};
use super::tests::{clicks, md_add, md_row_iv};
use crate::source::implied_volatility;
use taji_plugin::vendor::Unit;

const SPY_D: &str = "SPY{=d,a=m}";
const DAY_MS: i64 = 86_400_000;
const BEGIN: u64 = 0x04;
const END: u64 = 0x08;

fn ask(symbol: &str, from: Option<i64>) -> Unit {
    Unit {
        product: DataProduct::Statistics,
        class: InstrumentClass::Equity,
        asked: Some(format!("equity:{symbol}").parse().unwrap()),
        from,
        to: Some(10_000_000),
        limit: None,
        words: BTreeMap::new(),
        refresh: false,
    }
}

/// The page's daily snapshot of SPY: days 1 to 4, the third stating no volatility (`NaN`), the last a string.
fn serve(chrome: &super::tests::Chrome) {
    md_add(chrome, SPY_D);
    let ivs = [json!(0.25), json!(0.5), json!("NaN"), json!("0.125")];
    for (n, iv) in ivs.iter().enumerate() {
        let begin = if n == 0 { BEGIN } else { 0 };
        let end = if n + 1 == ivs.len() { END } else { 0 };
        md_row_iv(chrome, SPY_D, (n as i64 + 1) * DAY_MS, begin | end, iv);
    }
}

fn read(body: Result<Value, VendorError>) -> Vec<(i64, String)> {
    let body = body.expect("answered");
    (body["rows"].as_array().unwrap().iter())
        .map(|row| {
            assert_eq!(
                (row["symbol"].as_str(), row["stat"].as_str()),
                (Some("SPY"), Some("iv"))
            );
            (
                row["ts_utc"].as_i64().unwrap(),
                row["price"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

/// A free chart already on SPY: set to D through the MCP, reloaded once, answered with the days that state a figure; a
/// second ask is carried, and one with no start answers the newest day alone.
#[tokio::test(start_paused = true)]
async fn daily_iv_is_read_off_the_daily_candles() {
    let r = rig_on("SPY").await;
    let first = ask("SPY", Some(0));
    let (body, ()) = tokio::join!(implied_volatility(&r.rh, &first, 0), async {
        until_reloads(&r.chrome, 2).await;
        serve(&r.chrome);
    });
    assert_eq!(
        read(body),
        [
            (86_400, "0.25".into()),
            (86_400 * 2, "0.5".into()),
            (86_400 * 4, "0.125".into())
        ],
        "the NaN day has no row"
    );
    assert_eq!(intervals(r.legend), [Interval::Daily]);
    assert_eq!((reloads(&r.chrome), clicks(&r.chrome)), (2, 0));
    assert_eq!(
        read(implied_volatility(&r.rh, &ask("SPY", Some(86_400 * 2)), 0).await),
        [(86_400 * 2, "0.5".into()), (86_400 * 4, "0.125".into())],
        "carried, from the second day"
    );
    assert_eq!(reloads(&r.chrome), 2);
    assert_eq!(
        read(implied_volatility(&r.rh, &ask("SPY", None), 0).await),
        [(86_400 * 4, "0.125".into())],
        "no start: the newest"
    );
}

/// The chart takes one equity at D: another asked while the first is read is passed over at once, naming the cap, and
/// spends no write or reload; once the first is answered, the next is needed at once.
#[tokio::test(start_paused = true)]
async fn daily_iv_of_a_second_equity_waits_for_the_first_read() {
    let r = rig_on("SPY").await;
    let (first, next) = (ask("SPY", Some(0)), ask("QQQ", Some(0)));
    let (_, refused) = tokio::join!(implied_volatility(&r.rh, &first, 0), async {
        until_reloads(&r.chrome, 2).await;
        let at = Instant::now();
        let refused = match implied_volatility(&r.rh, &next, 0).await {
            Err(VendorError::NoSource(why)) => why,
            other => panic!("{other:?}"),
        };
        assert_eq!(at.elapsed(), Duration::ZERO);
        serve(&r.chrome);
        refused
    });
    assert_eq!(
        refused,
        "Robinhood Legend's charts carry 1 equities at most"
    );
    assert_eq!(reloads(&r.chrome), 2);
    let (_, ()) = tokio::join!(implied_volatility(&r.rh, &next, 0), async {
        sleep(Duration::from_secs(1)).await;
        let implied = r.stream.chart_holds().implied;
        assert_eq!(
            implied,
            ["QQQ".to_string()].into(),
            "SPY's need ended at its answer"
        );
    });
}
