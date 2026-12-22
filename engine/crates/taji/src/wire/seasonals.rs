//! `GET /read/seasonals?symbols=&years=`: one symbol's daily bars through the
//! hub, folded by [`crate::seasonals`]. Answered on the connection thread, as
//! `options::intercept` is: it is a hub read.

use schemars::JsonSchema;
use serde::Serialize;
use taji_brokerage::{DataProduct, Get, Got, Policy};
use taji_trading::hub::HistoryPlane;
use taji_types::Timeframe;

use super::Reply;
use super::data::{Words, bad_ask, fetch_first, read_refusal};

const DEFAULT_YEARS: usize = 3;
const MAX_YEARS: usize = 10;

/// One symbol's seasonals: each year's closes against the share of the year gone.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Seasonals {
    /// The item as `get/bars` takes it (`equity:AAPL`).
    pub symbol: String,
    /// Newest first; empty with no bars.
    pub years: Vec<crate::seasonals::Year>,
}

/// The route this module answers, `None` for any other.
#[must_use]
pub fn intercept(request: &super::Request, hub: &dyn HistoryPlane, now: i64) -> Option<Reply> {
    if request.method != "GET" {
        return None;
    }
    let (route, query) = request
        .path
        .split_once('?')
        .unwrap_or((request.path.as_str(), ""));
    (route == "/read/seasonals").then(|| read(query, hub, now).unwrap_or_else(|reply| reply))
}

fn read(query: &str, hub: &dyn HistoryPlane, now: i64) -> Result<Reply, Reply> {
    if let Some((key, _)) = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _)| !matches!(*key, "symbols" | "years"))
    {
        return Err(bad_ask(format!(
            "read/seasonals takes symbols, years; not {key}"
        )));
    }
    let words = Words::new(query);
    let symbol = words
        .field("symbols")
        .ok_or_else(|| bad_ask("read/seasonals needs symbols"))?;
    let items = taji_brokerage::parse_symbols(symbol).map_err(bad_ask)?;
    let [item] = items.as_slice() else {
        return Err(bad_ask(format!("symbols {symbol}: one symbol")));
    };
    let years = words.field("years").map_or(Ok(DEFAULT_YEARS), |raw| {
        raw.parse::<usize>()
            .ok()
            .filter(|n| (1..=MAX_YEARS).contains(n))
            .ok_or_else(|| bad_ask(format!("years {raw}: 1..{MAX_YEARS}")))
    })?;
    let (from, to) = crate::seasonals::span(now, years);
    let get = Get {
        product: DataProduct::Bars,
        provider: None,
        class: None,
        symbols: vec![item.clone()],
        timeframe: Some(Timeframe::Daily),
        adjustment: None,
        session: None,
        words: std::collections::BTreeMap::new(),
        limit: None,
        from: Some(from),
        to,
        at: None,
    };
    let clock = taji_types::clock::now().as_second();
    let got = crate::block_on(hub.get(&get, &Policy::default(), clock));
    let bars = match taji_trading::hub::got(get.product, got) {
        Err(refused) => return Err(read_refusal(refused)),
        Ok(Got::Miss(miss)) => return Err(read_refusal(fetch_first(&miss))),
        Ok(Got::Rows(rows)) => taji_brokerage::read::ohlcv(&rows),
    };
    Ok(Reply::of(
        200,
        &Seasonals {
            symbol: item.to_string(),
            years: crate::seasonals::seasonals(&bars, now, years),
        },
    ))
}

#[cfg(test)]
mod tests {
    use rust_decimal::Decimal;
    use serde_json::{Value, json};
    use taji_brokerage::{EquitySession, Interval};
    use taji_trading::hub::store::{Fetch, Series, Store};
    use taji_types::{Adjustment, OHLCV};

    use super::*;
    use crate::wire::Request;

    /// 2026-10-21 20:00 UTC.
    const NOW: i64 = 1_792_612_800;

    /// A plane over a store of held bars, read at [`NOW`] from the store alone.
    struct Held(Store);

    #[async_trait::async_trait]
    impl HistoryPlane for Held {
        async fn get(
            &self,
            g: &Get,
            policy: &Policy,
            _now: i64,
        ) -> Result<Result<taji_brokerage::Answer, taji_brokerage::Miss>, taji_brokerage::ReadError>
        {
            let policy = Policy {
                store_only: true,
                ..*policy
            };
            taji_trading::hub::answer(self, &self.0, g, &policy, NOW).await
        }

        async fn fetch(
            &self,
            g: &Get,
            policy: &Policy,
            _paid: &taji_trading::hub::store::Paid,
        ) -> Result<taji_brokerage::Answer, taji_brokerage::ReadError> {
            taji_trading::hub::held_bars(&self.0, g, policy, g.at.is_some())
        }
    }

    fn day(y: i16, m: i8, d: i8) -> i64 {
        jiff::civil::date(y, m, d)
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .unwrap()
            .timestamp()
            .as_second()
    }

    fn hold(store: &Store, symbol: &str, closes: &[(i64, i64)]) {
        let bars: Vec<OHLCV> = closes
            .iter()
            .map(|&(time, close)| {
                let close = Decimal::from(close);
                OHLCV {
                    time,
                    open: close,
                    high: close,
                    low: close,
                    close,
                    volume: Decimal::ONE,
                    vwap: None,
                    ..OHLCV::default()
                }
            })
            .collect();
        let series = Series {
            symbol: symbol.to_string(),
            class: taji_brokerage::InstrumentClass::Equity,
            interval: Interval::Daily,
            adjustment: Adjustment::SplitSpinoff,
            provider: taji_alpaca::provider(),
            session: EquitySession::Regular,
        };
        let piece = (day(2020, 1, 1), day(2026, 10, 23));
        let fetch = Fetch {
            at_utc: NOW,
            from: piece.0,
            to: piece.1,
            rows: bars.len(),
            cost_usd: Decimal::ZERO,
        };
        store
            .seed(&series, &bars, piece, false, fetch, None, None)
            .expect("the bars are held");
    }

    fn plane() -> (tempfile::TempDir, Held) {
        let _vendors = crate::wire::fixture::composed();
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().to_path_buf());
        hold(
            &store,
            "AAPL",
            &[
                (day(2024, 6, 3), 100),
                (day(2024, 6, 4), 110),
                (day(2025, 1, 2), 50),
                (day(2025, 1, 3), 55),
                (day(2026, 1, 2), 200),
                (day(2026, 10, 20), 250),
            ],
        );
        hold(&store, "EMPTY", &[]);
        (dir, Held(store))
    }

    fn ask(hub: &Held, path: &str) -> Reply {
        let request = Request {
            method: "GET".into(),
            path: path.into(),
            body: Vec::new(),
            token: None,
            scope: taji_plugin::Scope::Local,
            hand: false,
            nonce: None,
            origin: None,
            upgrade: None,
            ws_key: None,
            accept_encoding: None,
            chat: None,
            client: None,
            by: None,
            asked: None,
            pane: None,
        };
        let reply = intercept(&request, hub, NOW).expect("a seasonals route");
        crate::wire::answers::conforms(
            "GET",
            path,
            "",
            reply.status,
            "application/json",
            &String::from_utf8_lossy(&reply.body),
        )
        .unwrap_or_else(|fault| panic!("{fault}"));
        reply
    }

    fn body(reply: &Reply) -> Value {
        serde_json::from_slice(&reply.body).expect("JSON")
    }

    #[test]
    fn held_bars_answer_the_years_newest_first() {
        let (_dir, hub) = plane();
        let reply = ask(&hub, "/read/seasonals?symbols=equity:aapl");
        assert_eq!(reply.status, 200, "{}", body(&reply));
        let body = body(&reply);
        assert_eq!(body["symbol"], "equity:AAPL");
        let years = body["years"].as_array().unwrap();
        let shape: Vec<(i64, bool)> = years
            .iter()
            .map(|y| (y["year"].as_i64().unwrap(), y["current"].as_bool().unwrap()))
            .collect();
        assert_eq!(shape, [(2026, true), (2025, false), (2024, false)]);
        assert_eq!(years[0]["points"][1][1], "25.000000");
        assert_eq!(years[1]["points"][0], json!([1.0 / 365.0, "0.000000"]));
        assert_eq!(years[2]["points"][1][1], "10.000000");
    }

    #[test]
    fn years_cuts_the_span_and_the_cap() {
        let (_dir, hub) = plane();
        let body = body(&ask(&hub, "/read/seasonals?symbols=equity:AAPL&years=1"));
        assert_eq!(body["years"].as_array().unwrap().len(), 1);
        assert_eq!(body["years"][0]["year"], 2026);
    }

    #[test]
    fn no_bars_is_no_years() {
        let (_dir, hub) = plane();
        let reply = ask(&hub, "/read/seasonals?symbols=equity:EMPTY");
        assert_eq!(reply.status, 200, "{}", body(&reply));
        assert_eq!(body(&reply)["years"], json!([]));
    }

    #[test]
    fn a_span_not_held_is_refused_as_every_bars_read_refuses_it() {
        let (_dir, hub) = plane();
        let reply = ask(&hub, "/read/seasonals?symbols=equity:MSFT");
        assert_ne!(reply.status, 200);
        assert!(body(&reply)["error"].is_string(), "{}", body(&reply));
    }

    #[test]
    fn a_bad_ask_is_400() {
        let (_dir, hub) = plane();
        for path in [
            "/read/seasonals",
            "/read/seasonals?symbols=equity:AAPL,equity:MSFT",
            "/read/seasonals?symbol=AAPL",
            "/read/seasonals?symbols=equity:AAPL&years=0",
            "/read/seasonals?symbols=equity:AAPL&years=11",
            "/read/seasonals?symbols=equity:AAPL&years=x",
            "/read/seasonals?symbols=equity:AAPL&from=1",
        ] {
            let reply = ask(&hub, path);
            assert_eq!(reply.status, 400, "{path}");
            assert_eq!(body(&reply)["error"], "bad_ask", "{path}");
        }
    }
}
