//! What Legend's page loaded with a symbol it shows, read off the tap's kept bodies: an equity's instrument
//! row, borrow and short-sale restriction, each received within 5 minutes, and the front contract of the future the
//! chart shows: its exchange off the page's dxLink spelling (`/MESH27:XCME`), its roll row and its sessions, each received
//! on the current CME trading day ([`futures_day`]). A symbol the page has not loaded is refused for that ask alone
//! ([`not_loaded`]); nothing here steers. The futures search ([`Shared::futures_search`]) is the one ask that types: it
//! queues for the ready loop, which does.

use chrono::{DateTime, NaiveDate, Utc};
use serde_json::{Value, json};
use taji_plugin::vendor::ticks;

use tokio::sync::oneshot;
use tokio::time::timeout;

use super::stream::locked;
use super::{
    Ask, LOADED_MS, NOT_READY, QUEUE_WAIT, SEARCH_FRESH_MS, SearchAsk, Shared, legend, tap,
};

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
    /// Each body kept under `prefix`, newest first, whose age in ms is `fresh`; refused while not ready.
    fn kept(&self, prefix: &str, fresh: impl Fn(u64) -> bool) -> Result<Vec<Value>, String> {
        let life = (locked(&self.snapshots).as_ref())
            .and_then(|(_, life)| life.upgrade())
            .filter(|_| self.ready())
            .ok_or(NOT_READY)?;
        let now = life.now_ms();
        let tap = locked(&life.tap);
        let mut kept: Vec<(u64, Value)> = (tap.kept(prefix))
            .filter(|(_, at)| fresh(now.saturating_sub(*at)))
            .filter_map(|(body, at)| Some((at, serde_json::from_str(body).ok()?)))
            .collect();
        kept.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        Ok(kept.into_iter().map(|(_, body)| body).collect())
    }

    /// The equity `symbol`'s row of the newest instruments body the page loaded within 5 minutes.
    pub(crate) fn equity_instrument(&self, symbol: &str) -> Result<Value, String> {
        (self.kept(tap::INSTRUMENTS, within_loaded)?.iter())
            .find_map(|body| instrument_row(body, symbol).cloned())
            .ok_or_else(|| not_loaded(symbol))
    }

    /// The equity `symbol`'s shorting body the page loaded within 5 minutes.
    pub(crate) fn shorting(&self, symbol: &str) -> Result<Value, String> {
        let id = self.equity_instrument(symbol)?["id"].clone();
        (self.kept(tap::SHORTING, within_loaded)?.into_iter())
            .find(|body| !id.is_null() && body["instrument_id"] == id)
            .ok_or_else(|| not_loaded(symbol))
    }

    /// The equity `symbol`'s short-sale restriction row the page loaded within 5 minutes.
    pub(crate) fn ssr(&self, symbol: &str) -> Result<Value, String> {
        (self.kept(tap::SSR, within_loaded)?.iter())
            .find_map(|body| ssr_row(body, symbol).cloned())
            .ok_or_else(|| not_loaded(symbol))
    }

    /// The futures `bonfire` lists for `word` under the `Futures` class, as rows (`{symbol, name, exchange,
    /// expiry_date}`): a body received within 10 s, else what the ready loop's one typing of `word` into a chart's
    /// search loads; otherwise why not. A listed root is `@MES`, a contract `MESH27`; the exchange is the MIC of the
    /// page's dxLink spelling where it subscribes the root or contract, else none.
    pub(crate) async fn futures_search(&self, word: &str) -> Result<Vec<Value>, String> {
        let query = legend::search_query(word).ok_or_else(|| {
            format!("Robinhood Legend's futures search takes 1 to 16 letters, digits, / or . , not \"{word}\"")
        })?;
        if !self.ready() {
            return Err(NOT_READY.into());
        }
        let Some((asks, life)) = locked(&self.snapshots).clone() else {
            return Err(NOT_READY.into());
        };
        let life = life.upgrade().ok_or(NOT_READY)?;
        let mut at = life
            .loaded_within(tap::SEARCH, &query, 0, SEARCH_FRESH_MS)
            .map(|(_, at)| at);
        if at.is_none() {
            let (reply, told) = oneshot::channel();
            let ask = SearchAsk {
                query: query.clone(),
                reply,
            };
            asks.send(Ask::Search(ask))
                .map_err(|_| NOT_READY.to_string())?;
            let told = timeout(QUEUE_WAIT, told).await.map_err(|_| {
                format!(
                    "Robinhood Legend's chart kept steering, so its search could not take {query} within 30 s"
                )
            })?;
            at = Some(told.map_err(|_| NOT_READY.to_string())??);
        }
        let (body, _) = life
            .loaded_within(tap::SEARCH, &query, at.unwrap_or(0), LOADED_MS)
            .ok_or_else(|| format!("Robinhood Legend's search for {query} was not kept"))?;
        let body: Value = serde_json::from_str(&body)
            .map_err(|e| format!("Robinhood Legend's search for {query} is not JSON: {e}"))?;
        let subscribed = locked(&life.tap).subscribed();
        let spelled: Vec<&str> = (subscribed.since.keys())
            .map(|(_, symbol)| symbol.as_str())
            .collect();
        Ok(search_rows(&body, &spelled))
    }

    /// The front contract the chart shows for `root` (`/MES`), with its exchange, and its roll and sessions where the
    /// page loaded them on the current trading day; `None` for any other future, or while not ready.
    pub(crate) fn front(&self, root: &str) -> Option<Front> {
        let contract = self.front_contract(root)?;
        let life = locked(&self.snapshots).as_ref()?.1.upgrade()?;
        let subscribed = locked(&life.tap).subscribed();
        let exchange = mic(
            subscribed.since.keys().map(|(_, symbol)| symbol.as_str()),
            &contract,
            root,
        );
        let now = ticks::now_ns() / 1_000_000;
        let today = |age: u64| on_the_day(age, now);
        let roll = (self.kept(tap::ROLLS, today).ok()?.iter())
            .find_map(|body| roll_row(body, &contract).cloned());
        let sessions = roll.as_ref().and_then(|roll| {
            let kept = self.kept(tap::SESSIONS, today).ok()?;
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

fn within_loaded(age: u64) -> bool {
    age < LOADED_MS
}

/// The CME trading day of the instant `ms` (UTC): its New York date, the next from 18:00 New York, when a session opens.
fn futures_day(ms: i64) -> Option<jiff::civil::Date> {
    let at = jiff::Timestamp::from_millisecond(ms)
        .ok()?
        .in_tz("America/New_York")
        .ok()?;
    match at.hour() >= 18 {
        true => at.date().tomorrow().ok(),
        false => Some(at.date()),
    }
}

/// Whether a body `age` ms old at `now` (UTC ms) was received on `now`'s trading day ([`futures_day`]): a session's
/// hours and a roll row are a day's.
fn on_the_day(age: u64, now: i64) -> bool {
    let today = futures_day(now);
    today.is_some()
        && futures_day(now.saturating_sub(i64::try_from(age).unwrap_or(i64::MAX))) == today
}

/// A futures search body's listings (`{results: [{content: {content_type, data: [{item: {display_symbol,
/// simple_name, product_description, expiration_mmy}}]}}]}`) as rows, each symbol once: a `futures_products` item a
/// root (`@MES`), an `active_futures` or `non_active_futures` item a contract (`MESH27`). `spelled` are the dxLink
/// symbols the page subscribes, which name each one's exchange; the expiry is a day the listing states (`YYYYMMDD`).
fn search_rows(body: &Value, spelled: &[&str]) -> Vec<Value> {
    let mut rows: Vec<Value> = Vec::new();
    for result in body["results"].as_array().into_iter().flatten() {
        let content = &result["content"];
        let root = match content["content_type"].as_str() {
            Some("futures_products") => true,
            Some("active_futures" | "non_active_futures") => false,
            _ => continue,
        };
        for entry in content["data"].as_array().into_iter().flatten() {
            let item = &entry["item"];
            let Some(display) = item["display_symbol"].as_str().filter(|d| d.len() > 1) else {
                continue;
            };
            let bare = display.trim_start_matches('/');
            let (symbol, family) = match root {
                true => (format!("@{bare}"), display),
                false => (bare.to_string(), root_of(display)),
            };
            if rows.iter().any(|row| row["symbol"] == symbol.as_str()) {
                continue;
            }
            let named = |key: &str| item[key].as_str().filter(|name| !name.is_empty());
            rows.push(json!({
                "symbol": symbol,
                "name": named("simple_name").or_else(|| named("product_description")),
                "exchange": mic(spelled.iter().copied(), display, family),
                "expiry_date": date(&item["expiration_mmy"]),
            }));
        }
    }
    rows
}

/// Whether a search's `body` lists `symbol`, as the window's tap spells it, in its own class, the one a steer presses: a
/// future's root and an equity by name, a pair as `BTC-USD`; `None` for a body of another shape.
pub(crate) fn lists(body: &str, symbol: &str) -> Option<bool> {
    let body: Value = serde_json::from_str(body).ok()?;
    let spelled = symbol.split(':').next()?;
    let (class, name) = match spelled.find('/') {
        Some(0) => ("futures_products", spelled.to_string()),
        Some(_) => ("currency_pairs", spelled.replace('/', "-")),
        None => ("instruments", spelled.to_string()),
    };
    let content = (body["results"].as_array()?.iter())
        .map(|result| &result["content"])
        .find(|content| content["content_type"] == class)?;
    let mut listed = false;
    for entry in content["data"].as_array()? {
        let item = &entry["item"];
        let shown = [&item["display_symbol"], &item["symbol"]].map(Value::as_str);
        listed |= shown.contains(&Some(name.as_str()));
        if shown == [None, None] {
            return None;
        }
    }
    Some(listed)
}

/// The root of a contract `display` (`/MESH27`: `/MES`); `display` itself where it names no month and year.
fn root_of(display: &str) -> &str {
    let b = display.as_bytes();
    match b.len().checked_sub(3) {
        Some(at)
            if at > 1
                && b"FGHJKMNQUVXZ".contains(&b[at])
                && b[at + 1..].iter().all(u8::is_ascii_digit) =>
        {
            &display[..at]
        }
        _ => display,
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

/// A `YYYY-MM-DD` date, or the date of a timestamp that starts with one, or a `YYYYMMDD` day; a month alone states
/// none.
fn date(value: &Value) -> Option<String> {
    let text = value.as_str()?;
    if text.len() == 8 && text.bytes().all(|b| b.is_ascii_digit()) {
        return NaiveDate::parse_from_str(text, "%Y%m%d")
            .ok()
            .map(|day| day.to_string());
    }
    let day = text.get(..10)?;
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

    use super::super::futures_search::listing;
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
    fn futures_search_bodies_list_roots_and_contracts_with_the_exchange_the_page_spells() {
        let spelled = ["AAPL", "/MES:XCME{=m,tho=false,a=m}", "/METZ26:XCBT"];
        let rows = search_rows(&listing(), &spelled);
        let stated: Vec<_> = (rows.iter())
            .map(|r| {
                (
                    r["symbol"].as_str().unwrap(),
                    r["name"].as_str(),
                    r["exchange"].as_str(),
                    r["expiry_date"].as_str(),
                )
            })
            .collect();
        assert_eq!(
            stated,
            [
                ("@MES", Some("Micro E-mini S&P 500"), Some("XCME"), None),
                ("@MET", Some("Micro Ether"), None, None),
                (
                    "MESH27",
                    Some("Micro E-mini S&P 500 Mar 2027"),
                    Some("XCME"),
                    None
                ),
                (
                    "METZ26",
                    Some("Micro Ether"),
                    Some("XCBT"),
                    Some("2026-12-25")
                ),
            ],
            "a month states no day; a contract of a spelled root takes its exchange; a symbol lists once"
        );
        assert!(search_rows(&json!({"results": []}), &spelled).is_empty());
        assert!(search_rows(&json!({}), &spelled).is_empty());
    }

    #[test]
    fn a_contracts_root_drops_its_month_and_year() {
        assert_eq!(root_of("/MESH27"), "/MES");
        assert_eq!(root_of("/ZNZ26"), "/ZN");
        assert_eq!(root_of("/6EH27"), "/6E");
        assert_eq!(root_of("/MES"), "/MES");
        assert_eq!(root_of("/M2K"), "/M2K");
        assert_eq!(root_of("/H27"), "/H27", "no root left");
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

    /// A future's roll and sessions bodies serve the CME trading day they were loaded on, which opens at 18:00 New York.
    #[test]
    fn a_futures_body_serves_the_trading_day_it_was_loaded_on() {
        let ms = |at: &str| at.parse::<jiff::Timestamp>().unwrap().as_millisecond();
        let day = |at: &str| futures_day(ms(at)).map(|d| d.to_string());
        assert_eq!(day("2026-12-21T22:59:00Z").as_deref(), Some("2026-12-21"));
        assert_eq!(
            day("2026-12-21T23:00:00Z").as_deref(),
            Some("2026-12-22"),
            "18:00 New York"
        );
        assert_eq!(
            day("2026-07-21T22:00:00Z").as_deref(),
            Some("2026-07-22"),
            "summer time"
        );
        let hour = 3_600_000;
        let now = ms("2026-12-21T20:00:00Z");
        assert!(on_the_day(0, now));
        assert!(on_the_day(5 * hour, now), "loaded 10:00 New York");
        assert!(
            on_the_day(18 * hour, now),
            "loaded 21:00 New York the evening before: this session"
        );
        assert!(!on_the_day(24 * hour, now), "loaded the day before");
        assert!(!on_the_day(48 * hour, now));
        assert!(
            !on_the_day(2 * hour, ms("2026-12-21T23:30:00Z")),
            "the session rolled since"
        );
    }

    /// The body reads through the source, over the fake page on a paused clock: a ready window whose chart holds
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
                locked(&life.tap).body(prefix, key.into(), 0, body.to_string(), now);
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
                    "hv",
                    "iv_high_52w",
                    "iv_low_52w",
                    "hv_high_52w",
                    "hv_low_52w",
                    "iv_percentile",
                    "call_volume",
                    "put_volume",
                    "put_call_volume",
                    "vwap",
                    "call_at_bid",
                    "call_at_mid",
                    "call_at_ask",
                    "put_at_bid",
                    "put_at_mid",
                    "put_at_ask",
                    "option_at_bid",
                    "option_at_mid",
                    "option_at_ask",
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
