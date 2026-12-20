//! EUR/USD 1m, 5m, 30m and D through `hub::serve` and the real Yahoo adapter
//! (`EURUSD=X`): each asked at its own size, stored, volume 0 as Yahoo states
//! it. Read-only, no key, `#[ignore]`d; needs a debug build's Python
//! (`make setup`):
//!
//! ```text
//! cargo test -p taji-open --test yahoo_forex_live -- --ignored --nocapture --test-threads=1
//! ```

use std::sync::{Arc, Mutex};

use rust_decimal::Decimal;
use taji_brokerage::{EquitySession, HistoricalData, InstrumentClass, Subject};
use taji_trading::TradingError;
use taji_trading::hub::grants::Grants;
use taji_trading::hub::store::{Paid, Store};
use taji_trading::hub::{HistoryAsk, serve};
use taji_types::{Adjustment, Timeframe};

fn utc(year: i16, month: i8, day: i8) -> i64 {
    jiff::civil::date(year, month, day)
        .at(0, 0, 0, 0)
        .in_tz("UTC")
        .expect("a UTC time")
        .timestamp()
        .as_second()
}

#[tokio::test]
#[ignore = "reads Yahoo, no key"]
async fn eur_usd_is_served_at_every_size() {
    let data = std::env::temp_dir().join(format!("yahoo-forex-live-{}", std::process::id()));
    let worker = taji_python::Worker::direct(&taji_python::dev_home(), &[], &data);
    let client = taji_yahoo::Client::new(worker.expect("a worker"));
    let adapter: Arc<dyn HistoricalData> =
        Arc::new(taji_yahoo::source::YahooBars(Arc::new(client)));
    let item = Subject::of_row(InstrumentClass::Forex, "EUR/USD").expect("an item");
    // Monday to Friday of the last full week (2026-10-26..30), and daily back to 2010.
    let week = (utc(2026, 10, 26), utc(2026, 10, 31));
    for (timeframe, (from, to)) in [
        (Timeframe::OneMinute, week),
        (Timeframe::FiveMinute, week),
        (Timeframe::ThirtyMinute, week),
        (Timeframe::Daily, (utc(2010, 1, 1), utc(2026, 10, 31))),
    ] {
        let ask = HistoryAsk {
            item: item.clone(),
            timeframe,
            from,
            to,
            adjustment: Adjustment::Split,
            session: EquitySession::Regular,
            limit: None,
        };
        let tmp = tempfile::tempdir().expect("a temp store");
        let store = Store::new(tmp.path().join("store"));
        let asked = Mutex::new(Vec::new());
        let history = serve(
            &ask,
            taji_yahoo::provider(),
            &Grants::default(),
            &store,
            &Paid::default(),
            taji_types::clock::now().as_second(),
            (None, None),
            false,
            |tf, from, to| {
                asked.lock().expect("log").push(tf);
                let (adapter, item) = (adapter.clone(), item.clone());
                async move {
                    adapter
                        .get_bars_session(
                            &item,
                            tf,
                            from,
                            to,
                            Adjustment::Split,
                            EquitySession::Regular,
                        )
                        .await
                        .map_err(|e| TradingError::Vendor(e.to_string()))
                }
            },
        )
        .await
        .expect("the bars");
        let asked = asked.lock().expect("log").clone();
        assert!(
            !asked.is_empty() && asked.iter().all(|&t| t == timeframe),
            "{timeframe}: asked {asked:?}"
        );
        assert!(!history.rows.is_empty(), "{timeframe}: no bars");
        assert!(
            history.rows.iter().all(|b| b.volume == Decimal::ZERO),
            "{timeframe}: volume"
        );
        let (first, last) = (&history.rows[0], history.rows.last().expect("a last"));
        println!(
            "EUR/USD {timeframe}: {} bars, first {} (o {} c {}), last {} (o {} c {}), asked {asked:?}",
            history.rows.len(),
            first.time,
            first.open,
            first.close,
            last.time,
            last.open,
            last.close,
        );
    }
}
