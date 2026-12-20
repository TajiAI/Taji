//! What Legend's page loaded with a symbol it shows, read off the tap's kept bodies (RH7 X3): an equity's instrument
//! row, borrow and short-sale restriction, each received within 5 minutes, and the front contract of the future the
//! chart shows: its exchange off the page's dxLink spelling (`/MESH27:XCME`), its roll row and its sessions. A symbol the
//! page has not loaded is refused for that ask alone ([`not_loaded`]); nothing here steers.

use chrono::{DateTime, NaiveDate, Utc};
use serde_json::Value;

use super::stream::locked;
use super::{LOADED_MS, NOT_READY, Shared, tap};

/// Why an ask for a symbol whose body the page has not loaded is passed over.
pub(crate) fn not_loaded(symbol: &str) -> String {
    format!("Robinhood Legend: {symbol} is not loaded in the window")
}

/// The front contract the chart shows for a continuous future, with what the page loaded for it.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Front {
    /// As the chart's button shows it (`/MESH27`).
    pub(crate) contract: String,
    /// The MIC of its dxLink spelling.
    pub(crate) exchange: Option<String>,
    /// The last date its roll row holds it, `YYYY-MM-DD`.
    pub(crate) until: Option<String>,
    /// Its trading sessions, `YYYYMMDD:HHMM-YYYYMMDD:HHMM` in UTC, `;`-joined.
    pub(crate) sessions: Option<String>,
}

impl Shared {
    /// Each body kept under `prefix`, newest first, received within `within` ms where given; refused while not ready.
    fn kept(&self, prefix: &str, within: Option<u64>) -> Result<Vec<Value>, String> {
        let life = (locked(&self.snapshots).as_ref())
            .and_then(|(_, life)| life.upgrade())
            .filter(|_| self.ready())
            .ok_or(NOT_READY)?;
        let now = life.now_ms();
        let tap = locked(&life.tap);
        let mut kept: Vec<(u64, Value)> = (tap.kept(prefix))
            .filter(|(_, at)| within.is_none_or(|within| now.saturating_sub(*at) < within))
            .filter_map(|(body, at)| Some((at, serde_json::from_str(body).ok()?)))
            .collect();
        kept.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        Ok(kept.into_iter().map(|(_, body)| body).collect())
    }

    /// The equity `symbol`'s row of the newest instruments body the page loaded within 5 minutes.
    pub(crate) fn equity_instrument(&self, symbol: &str) -> Result<Value, String> {
        (self.kept(tap::INSTRUMENTS, Some(LOADED_MS))?.iter())
            .find_map(|body| instrument_row(body, symbol).cloned())
            .ok_or_else(|| not_loaded(symbol))
    }

    /// The equity `symbol`'s shorting body the page loaded within 5 minutes.
    pub(crate) fn shorting(&self, symbol: &str) -> Result<Value, String> {
        let id = self.equity_instrument(symbol)?["id"].clone();
        (self.kept(tap::SHORTING, Some(LOADED_MS))?.into_iter())
            .find(|body| !id.is_null() && body["instrument_id"] == id)
            .ok_or_else(|| not_loaded(symbol))
    }

    /// The equity `symbol`'s short-sale restriction row the page loaded within 5 minutes.
    pub(crate) fn ssr(&self, symbol: &str) -> Result<Value, String> {
        (self.kept(tap::SSR, Some(LOADED_MS))?.iter())
            .find_map(|body| ssr_row(body, symbol).cloned())
            .ok_or_else(|| not_loaded(symbol))
    }

    /// The front contract the chart shows for `root` (`/MES`), with its exchange, roll and sessions where the page
    /// loaded them; `None` for any other future, or while not ready.
    pub(crate) fn front(&self, root: &str) -> Option<Front> {
        let contract = self.front_contract(root)?;
        let life = locked(&self.snapshots).as_ref()?.1.upgrade()?;
        let subscribed = locked(&life.tap).subscribed();
        let exchange = mic(
            subscribed.since.keys().map(|(_, symbol)| symbol.as_str()),
            &contract,
            root,
        );
        let roll = (self.kept(tap::ROLLS, None).ok()?.iter())
            .find_map(|body| roll_row(body, &contract).cloned());
        let sessions = roll.as_ref().and_then(|roll| {
            let kept = self.kept(tap::SESSIONS, None).ok()?;
            (kept.iter())
                .find(|body| body["futuresContractId"] == roll["futuresContractId"])
                .and_then(session_hours)
        });
        Some(Front {
            exchange,
            until: roll.as_ref().and_then(|roll| date(&roll["endDate"])),
            sessions,
            contract,
        })
    }
}

/// `symbol`'s row of an instruments body (`{results: [{id, symbol, margin_initial_ratio, list_date, ...}]}`).
pub(crate) fn instrument_row<'a>(body: &'a Value, symbol: &str) -> Option<&'a Value> {
    (body["results"].as_array()?.iter()).find(|row| row["symbol"] == symbol)
}

/// `symbol`'s row of a short-sale restriction body (`{data: [{data: {symbol, ssr_on, ...}}]}`).
fn ssr_row<'a>(body: &'a Value, symbol: &str) -> Option<&'a Value> {
    (body["data"].as_array()?.iter())
        .map(|entry| &entry["data"])
        .find(|row| row["symbol"] == symbol)
}

/// The MIC of the first dxLink symbol spelling `contract` or `root` (`/MESH27:XCME`, `/MES:XCME{=m}`).
fn mic<'a>(
    symbols: impl IntoIterator<Item = &'a str>,
    contract: &str,
    root: &str,
) -> Option<String> {
    symbols.into_iter().find_map(|symbol| {
        let bare = symbol.split('{').next()?;
        let (named, mic) = bare.split_once(':')?;
        ((named == contract || named == root)
            && mic.len() == 4
            && mic
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()))
        .then(|| mic.to_string())
    })
}

/// `contract`'s row of a roll schedule body (`{results: [{futuresContractId, symbol, startDate, rollTime, endDate}]}`),
/// its symbol read with or without its leading `/` and `:<MIC>`.
fn roll_row<'a>(body: &'a Value, contract: &str) -> Option<&'a Value> {
    (body["results"].as_array()?.iter()).find(|row| {
        row["symbol"].as_str().is_some_and(|symbol| {
            let bare = symbol.split(':').next().unwrap_or(symbol);
            bare.trim_start_matches('/') == contract.trim_start_matches('/')
        })
    })
}

/// A `YYYY-MM-DD` date, or the date of a timestamp that starts with one.
fn date(value: &Value) -> Option<String> {
    let day = value.as_str()?.get(..10)?;
    day.parse::<NaiveDate>().ok().map(|_| day.to_string())
}

/// The trading sessions of a sessions body (`{sessions: [{isTrading, startTime, endTime, sessionType}]}`) as
/// `YYYYMMDD:HHMM-YYYYMMDD:HHMM` in UTC, `;`-joined; `None` where it states none.
fn session_hours(body: &Value) -> Option<String> {
    let at = |value: &Value| {
        let at = DateTime::parse_from_rfc3339(value.as_str()?).ok()?;
        Some(at.with_timezone(&Utc).format("%Y%m%d:%H%M").to_string())
    };
    let spans: Vec<String> = (body["sessions"].as_array()?.iter())
        .filter(|session| session["isTrading"] == true)
        .filter_map(|session| {
            Some(format!(
                "{}-{}",
                at(&session["startTime"])?,
                at(&session["endTime"])?
            ))
        })
        .collect();
    (!spans.is_empty()).then(|| spans.join(";"))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const AAPL_ID: &str = "11111111-2222-4333-8444-555555555555";

    /// A synthetic `/instruments/?ids=` body, the measured shape.
    fn instruments() -> Value {
        json!({"next": null, "previous": null, "results": [
            {"id": "other", "symbol": "MSFT", "margin_initial_ratio": "0.5000", "list_date": "1987-09-17"},
            {"id": AAPL_ID, "symbol": "AAPL", "margin_initial_ratio": "0.5000", "maintenance_ratio": "0.2500",
                "day_trade_ratio": "0.2500", "list_date": "1990-01-02", "splits": "https://api.robinhood.com/instruments/x/splits/"},
        ]})
    }

    #[test]
    fn an_equity_row_is_found_by_symbol() {
        let body = instruments();
        assert_eq!(instrument_row(&body, "AAPL").unwrap()["id"], AAPL_ID);
        assert_eq!(instrument_row(&body, "TSLA"), None);
    }

    #[test]
    fn an_ssr_row_is_found_by_symbol() {
        let body = json!({"status": "SUCCESS", "data": [
            {"status": "SUCCESS", "data": {"symbol": "AAPL", "instrument_id": AAPL_ID, "ssr_code": 1, "ssr_on": true,
                "updated_at": "2026-12-18T14:30:00Z", "code_status_valid": true}},
        ]});
        assert_eq!(ssr_row(&body, "AAPL").unwrap()["ssr_on"], true);
        assert_eq!(ssr_row(&body, "MSFT"), None);
    }

    #[test]
    fn futures_instrument_exchange_is_the_dxlink_mic_of_the_contract_or_root() {
        let subscribed = [
            "AAPL",
            "/MNQH27:XCME",
            "/MES:XCME{=m,tho=false,a=m,cfmc=category}",
            "/ZNH27:XCBT",
        ];
        assert_eq!(mic(subscribed, "/MESH27", "/MES").as_deref(), Some("XCME"));
        assert_eq!(mic(subscribed, "/ZNH27", "/ZN").as_deref(), Some("XCBT"));
        assert_eq!(mic(subscribed, "/GCG27", "/GC"), None, "not spelled");
        assert_eq!(
            mic(["BTC/USD:CXBITS"], "BTC/USD", "BTC/USD"),
            None,
            "no MIC"
        );
    }

    #[test]
    fn roll_bodies_state_the_front_contracts_last_date() {
        let body = json!({"results": [
            {"futuresContractId": "c-z26", "symbol": "/MESZ26:XCME", "startDate": "2026-09-12",
                "rollTime": "2026-12-12T14:30:00Z", "endDate": "2026-12-12", "productId": "p"},
            {"futuresContractId": "c-h27", "symbol": "/MESH27:XCME", "startDate": "2026-12-12",
                "rollTime": "2027-03-13T13:30:00Z", "endDate": "2027-03-13", "productId": "p"},
        ]});
        let row = roll_row(&body, "/MESH27").unwrap();
        assert_eq!(row["futuresContractId"], "c-h27");
        assert_eq!(date(&row["endDate"]).as_deref(), Some("2027-03-13"));
        assert_eq!(roll_row(&body, "/MESM27"), None);
        assert!(roll_row(&json!({"results": [{"symbol": "MESH27"}]}), "/MESH27").is_some());
        assert_eq!(
            date(&json!("2027-03-13T00:00:00Z")).as_deref(),
            Some("2027-03-13")
        );
        assert_eq!(date(&json!("soon")), None);
    }

    #[test]
    fn roll_bodies_state_trading_sessions_in_utc() {
        let body = json!({"date": "2026-12-21", "futuresContractId": "c-h27", "isHoliday": false,
        "startTime": "2026-12-20T23:00:00Z", "endTime": "2026-12-21T22:00:00Z",
        "sessions": [
            {"tradingDate": "2026-12-21", "isTrading": true, "startTime": "2026-12-20T23:00:00Z",
                "endTime": "2026-12-21T21:00:00Z", "sessionType": "REGULAR"},
            {"tradingDate": "2026-12-21", "isTrading": false, "startTime": "2026-12-21T21:00:00Z",
                "endTime": "2026-12-21T21:15:00Z", "sessionType": "MAINTENANCE"},
            {"tradingDate": "2026-12-21", "isTrading": true, "startTime": "2026-12-21T16:15:00-05:00",
                "endTime": "2026-12-21T17:00:00-05:00", "sessionType": "EXTENDED"},
        ]});
        assert_eq!(
            session_hours(&body).as_deref(),
            Some("20261220:2300-20261221:2100;20261221:2115-20261221:2200")
        );
        assert_eq!(session_hours(&json!({"sessions": []})), None);
    }

    /// RH7's body reads through the source, over the fake page on a paused clock: a ready window whose chart holds
    /// `/MES` (its button `/MESH27`), each body put in its tap as the page's load would.
    mod read {
        use std::sync::Arc;

        use serde_json::{Value, json};
        use taji_plugin::vendor::brokerage::traits::LiveStream;
        use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass, Subject};
        use taji_plugin::vendor::types::Timeframe;
        use taji_plugin::vendor::{Rows, Source, Unit, VendorError};

        use super::super::super::stream::{WindowStream, locked};
        use super::super::super::tests::{
            Chrome, LAYOUT, keep_layout, md_add, md_open, poll, start, to_ready, window,
        };
        use super::super::super::{Shared, tap};
        use super::AAPL_ID;
        use crate::source::tests::holds;
        use crate::source::{RobinhoodAgentic, read};

        const MES: &str = "continuous:@MES";

        struct Rig {
            shared: Arc<Shared>,
            rh: Arc<RobinhoodAgentic>,
            cx: taji_plugin::Cx,
            _stream: Arc<WindowStream>,
            _dir: tempfile::TempDir,
        }

        async fn rig() -> Rig {
            let chrome = Chrome::at(LAYOUT);
            *chrome.symbol.lock().unwrap() = "/MESH27".into();
            let (shared, dir) = window(&chrome);
            keep_layout(&dir);
            start(&shared, &Arc::default());
            to_ready(&chrome).await;
            assert!(shared.ready(), "{:?}", shared.down());
            let stream = Arc::new(WindowStream::window(shared.end()));
            shared.seat(&stream);
            md_open(&chrome);
            let _rx = (stream.subscribe_bars(&MES.parse().unwrap(), Timeframe::OneMinute, None))
                .await
                .unwrap();
            poll(&chrome, 5).await;
            md_add(&chrome, "/MES:XCME{=m,tho=false,a=m,cfmc=category}");
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            let rh = Arc::new(RobinhoodAgentic::with_window(shared.clone()));
            let hub = taji_trading::hub::Hub::sourced(
                Vec::new(),
                vec![rh.clone()],
                tokio::runtime::Handle::current(),
                taji_trading::hub::store::Store::temp(),
            );
            let cx = taji_trading::hub::fake::cx(&hub, crate::provider());
            Rig {
                shared,
                rh,
                cx,
                _stream: stream,
                _dir: dir,
            }
        }

        impl Rig {
            /// `body` received now under `prefix` and `key`, as the page's load leaves it.
            fn load(&self, prefix: &'static str, key: &str, body: &Value) {
                let life = locked(&self.shared.snapshots)
                    .as_ref()
                    .unwrap()
                    .1
                    .upgrade()
                    .unwrap();
                let now = life.now_ms();
                locked(&life.tap).body(prefix, key.into(), body.to_string(), now);
            }

            async fn read(
                &self,
                product: DataProduct,
                class: InstrumentClass,
                item: &str,
            ) -> Result<Value, VendorError> {
                self.read_words(product, class, item, &[]).await
            }

            async fn read_words(
                &self,
                product: DataProduct,
                class: InstrumentClass,
                item: &str,
                words: &[(&str, &str)],
            ) -> Result<Value, VendorError> {
                let ask = Unit {
                    product,
                    class,
                    asked: Some(item.parse().unwrap()),
                    from: None,
                    to: None,
                    limit: None,
                    words: (words.iter())
                        .map(|(k, v)| (k.to_string(), v.to_string()))
                        .collect(),
                    refresh: false,
                };
                read(&self.rh, &self.cx, &ask).await
            }
        }

        /// `body`'s typed rows of `product`, as the hub maps them.
        fn rows(product: DataProduct, body: &Value) -> Vec<Rows> {
            let facts = &crate::source::FACTS;
            ((facts.inputs)(product, body).iter())
                .map(|raw| (facts.rows)(product, raw, 7))
                .collect()
        }

        fn passed_over(read: Result<Value, VendorError>) {
            match read {
                Err(VendorError::NoSource(why)) => {
                    assert!(why.contains("not loaded in the window"), "{why}")
                }
                other => panic!("not passed over: {other:?}"),
            }
        }

        fn rolls() -> Value {
            json!({"results": [
                {"futuresContractId": "c-z26", "symbol": "/MESZ26:XCME", "startDate": "2026-09-12",
                    "rollTime": "2026-12-12T14:30:00Z", "endDate": "2026-12-12", "productId": "p"},
                {"futuresContractId": "c-h27", "symbol": "/MESH27:XCME", "startDate": "2026-12-12",
                    "rollTime": "2027-03-13T13:30:00Z", "endDate": "2027-03-13", "productId": "p"},
            ]})
        }

        fn equity_bodies(rig: &Rig) {
            rig.load(tap::INSTRUMENTS, AAPL_ID, &super::instruments());
            rig.load(tap::SHORTING, AAPL_ID, &json!({"instrument": "https://api.robinhood.com/instruments/x/",
                "instrument_id": AAPL_ID, "fee": "0.3000", "fee_timestamp": "2026-12-18T14:30:00Z",
                "inventory_range": "x", "inventory_timestamp": "2026-12-18T14:30:00Z", "daily_fee": "0.0008",
                "created_at": "2026-01-01T00:00:00Z", "updated_at": "2026-12-18T14:30:00Z"}));
            rig.load(
                tap::SSR,
                AAPL_ID,
                &json!({"status": "SUCCESS", "data": [{"status": "SUCCESS", "data": {
                "symbol": "AAPL", "instrument_id": AAPL_ID, "ssr_code": 1, "ssr_on": true,
                "updated_at": "2026-12-18T14:30:00Z", "code_status_valid": true}}]}),
            );
        }

        #[tokio::test(start_paused = true)]
        async fn futures_instrument_states_kind_exchange_and_roll_of_the_front_contract() {
            let rig = rig().await;
            let body = rig
                .read(DataProduct::Instrument, InstrumentClass::Future, MES)
                .await
                .unwrap();
            assert_eq!(body["rows"][0]["until"], Value::Null, "no roll body loaded");
            rig.load(tap::ROLLS, "p", &rolls());
            let body = rig
                .read(DataProduct::Instrument, InstrumentClass::Future, MES)
                .await
                .unwrap();
            let stated = &body["rows"][0];
            assert_eq!(
                (&stated["trades_as"], &stated["until"]),
                (&json!("future:MESH27"), &json!("2027-03-13"))
            );
            let rows: Vec<_> = (rows(DataProduct::Instrument, &body).into_iter())
                .flat_map(|rows| match rows {
                    Rows::Instrument(rows) => rows,
                    _ => Vec::new(),
                })
                .collect();
            assert_eq!(
                rows.iter()
                    .map(|r| (r.kind.as_deref(), r.exchange.as_deref()))
                    .collect::<Vec<_>>(),
                [(Some("future"), Some("XCME"))]
            );
            holds(InstrumentClass::Future, DataProduct::Instrument, &rows);
        }

        #[tokio::test(start_paused = true)]
        async fn roll_bodies_state_the_front_contracts_sessions() {
            let rig = rig().await;
            let mes: Subject = MES.parse().unwrap();
            let es: Subject = "continuous:@ES".parse().unwrap();
            assert!(
                rig.rh.details(&rig.cx, &mes, 7).await.is_err(),
                "no sessions body loaded"
            );
            rig.load(tap::ROLLS, "p", &rolls());
            rig.load(tap::SESSIONS, "c-h27", &json!({"date": "2026-12-21", "futuresContractId": "c-h27",
                "isHoliday": false, "startTime": "2026-12-20T23:00:00Z", "endTime": "2026-12-21T22:00:00Z",
                "sessions": [{"tradingDate": "2026-12-21", "isTrading": true, "startTime": "2026-12-20T23:00:00Z",
                    "endTime": "2026-12-21T22:00:00Z", "sessionType": "REGULAR"}]}));
            let rows = rig.rh.details(&rig.cx, &mes, 7).await.unwrap();
            assert_eq!(
                rows.iter()
                    .map(|r| (
                        r.item.as_str(),
                        r.session_hours.as_deref(),
                        r.session_time_zone.as_deref()
                    ))
                    .collect::<Vec<_>>(),
                [(MES, Some("20261220:2300-20261221:2200"), Some("UTC"))]
            );
            holds(InstrumentClass::Future, DataProduct::Details, &rows);
            assert!(
                rig.rh.details(&rig.cx, &es, 7).await.is_err(),
                "another future"
            );
        }

        #[tokio::test(start_paused = true)]
        async fn status_bodies_state_a_loaded_equitys_short_sale_restriction() {
            let rig = rig().await;
            passed_over(
                rig.read(DataProduct::Status, InstrumentClass::Equity, "equity:AAPL")
                    .await,
            );
            equity_bodies(&rig);
            let body = rig
                .read(DataProduct::Status, InstrumentClass::Equity, "equity:AAPL")
                .await
                .unwrap();
            let rows: Vec<_> = (rows(DataProduct::Status, &body).into_iter())
                .flat_map(|rows| match rows {
                    Rows::Status(rows) => rows,
                    _ => Vec::new(),
                })
                .collect();
            assert_eq!(
                rows.iter()
                    .map(|r| (r.symbol.as_str(), r.is_short_restricted))
                    .collect::<Vec<_>>(),
                [("AAPL", Some(true))]
            );
            holds(InstrumentClass::Equity, DataProduct::Status, &rows);
            passed_over(
                rig.read(DataProduct::Status, InstrumentClass::Equity, "equity:MSFT")
                    .await,
            );
        }

        #[tokio::test(start_paused = true)]
        async fn fee_rate_is_a_loaded_equitys_borrow_fee() {
            let rig = rig().await;
            passed_over(
                rig.read_words(
                    DataProduct::Statistics,
                    InstrumentClass::Equity,
                    "equity:AAPL",
                    &[("kind", "fee_rate")],
                )
                .await,
            );
            equity_bodies(&rig);
            let body = rig
                .read_words(
                    DataProduct::Statistics,
                    InstrumentClass::Equity,
                    "equity:AAPL",
                    &[("kind", "fee_rate")],
                )
                .await
                .unwrap();
            let rows: Vec<_> = (rows(DataProduct::Statistics, &body).into_iter())
                .flat_map(|rows| match rows {
                    Rows::Statistics(rows) => rows,
                    _ => Vec::new(),
                })
                .collect();
            assert_eq!(
                rows.iter()
                    .map(|r| (r.symbol.as_str(), r.stat.map(|s| s.word()), r.price))
                    .collect::<Vec<_>>(),
                [(
                    "AAPL",
                    Some("fee_rate"),
                    Some(rust_decimal::Decimal::new(3, 1))
                )]
            );
            assert_eq!(rows[0].ts_event, 1_797_604_200 * 1_000_000_000);
            // `iv` is the daily chart's, the rest the live statistics'.
            crate::source::tests::holds_but(
                InstrumentClass::Equity,
                DataProduct::Statistics,
                &rows,
                &[
                    "iv",
                    "call_volume",
                    "put_volume",
                    "expiry_iv",
                    "open",
                    "high",
                    "low",
                ],
            );
            // MSFT's instrument row is loaded, its shorting body is not.
            passed_over(
                rig.read_words(
                    DataProduct::Statistics,
                    InstrumentClass::Equity,
                    "equity:MSFT",
                    &[("kind", "fee_rate")],
                )
                .await,
            );
            passed_over(
                rig.read_words(
                    DataProduct::Statistics,
                    InstrumentClass::Equity,
                    "equity:TSLA",
                    &[("kind", "fee_rate")],
                )
                .await,
            );
        }

        #[tokio::test(start_paused = true)]
        async fn instrument_bodies_answer_a_loaded_equitys_row_alone() {
            let rig = rig().await;
            assert!(rig.shared.equity_instrument("AAPL").is_err());
            equity_bodies(&rig);
            assert_eq!(
                rig.shared.equity_instrument("AAPL").unwrap()["list_date"],
                "1990-01-02"
            );
            assert!(
                rig.shared
                    .equity_instrument("TSLA")
                    .unwrap_err()
                    .contains("not loaded in the window")
            );
        }
    }
}
