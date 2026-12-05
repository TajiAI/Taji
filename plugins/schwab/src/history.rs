//! `pricehistory` bars: 1, 5, 15 and 30 minute, daily, weekly
//! and monthly candles, `startDate` and `endDate` always sent in ms and no
//! `period` beside them (schwaby: the two do not combine reliably).
//! One call has been seen to reach back ~48 days of 1-minute candles and ~260
//! of 5–30 minute ones, so a longer ask is cut into windows of those depths
//! (a future keeps its last 40,000 candles, ~41 days of 1-minute, whatever the
//! window). Equity, index, future and option symbols all ask this path.
//! A candle is stamped at its open; a daily or longer one is moved to UTC
//! midnight of its New York session date, Taji's canonical stamp.

use std::future::Future;
use std::pin::Pin;

use bytes::Bytes;
use serde_json::Value;
use taji_plugin::vendor::brokerage::traits::{HistoricalData, Raw, RawBars};
use taji_plugin::vendor::brokerage::{BrokerageError, EquitySession, Subject};
use taji_plugin::vendor::types::{OHLCV, Timeframe, bar_start, px};

use crate::{SchwabClient, SchwabError, market, symbol};

const DAY: i64 = 86_400;

/// One `pricehistory` cadence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frequency {
    /// Every 1, 5, 15 or 30 minutes.
    Minute(u8),
    Daily,
    Weekly,
    Monthly,
}

impl Frequency {
    /// The cadence a Taji timeframe asks, `None` for one Schwab has not.
    #[must_use]
    pub fn of(timeframe: Timeframe) -> Option<Self> {
        match timeframe {
            Timeframe::OneMinute => Some(Self::Minute(1)),
            Timeframe::FiveMinute => Some(Self::Minute(5)),
            Timeframe::FifteenMinute => Some(Self::Minute(15)),
            Timeframe::ThirtyMinute => Some(Self::Minute(30)),
            Timeframe::Daily => Some(Self::Daily),
            Timeframe::Weekly => Some(Self::Weekly),
            Timeframe::Monthly => Some(Self::Monthly),
            _ => None,
        }
    }

    /// `(periodType, frequencyType, frequency)`.
    fn params(self) -> (&'static str, &'static str, u8) {
        match self {
            Self::Minute(n) => ("day", "minute", n),
            Self::Daily => ("year", "daily", 1),
            Self::Weekly => ("year", "weekly", 1),
            Self::Monthly => ("year", "monthly", 1),
        }
    }

    /// The longest span one call is asked for; `None` is one call.
    fn window(self) -> Option<i64> {
        match self {
            Self::Minute(1) => Some(48 * DAY),
            Self::Minute(_) => Some(260 * DAY),
            Self::Daily | Self::Weekly | Self::Monthly => None,
        }
    }
}

/// [`Raw::format`] of a bars answer: one `pricehistory` body per page, the
/// latest window first.
pub const BARS_FORMAT: &str = "schwab.bars.v1";

const PRICE_HISTORY: &str = "/marketdata/v1/pricehistory";

/// Candles of `symbol` (Schwab's spelling) at `frequency` over `[from, to)`
/// Unix seconds, each call's window at most [`Frequency::window`], ascending
/// and deduplicated. An `empty` answer is no candles, not an error. The
/// latest window is asked first, so a refusal after some landed answers
/// them as `RateLimitedPart`, covering `[from', to)`.
///
/// # Errors
/// The client's; `Decode` for a candle the answer does not spell.
pub async fn candles(
    client: &SchwabClient,
    symbol: &str,
    frequency: Frequency,
    from: i64,
    to: i64,
    extended: bool,
) -> Result<Vec<OHLCV>, BrokerageError> {
    let raw = candles_raw(client, symbol, frequency, from, to, extended).await?;
    Ok(tidy(parse_pages(&raw.pages, frequency)?, from, to))
}

/// `bars` inside `[from, to)`.
fn tidy(mut bars: Vec<OHLCV>, from: i64, to: i64) -> Vec<OHLCV> {
    bars.retain(|bar| (from..to).contains(&bar.time));
    bars
}

/// [`candles`] as Schwab sent them: each window's body, in the order asked.
///
/// # Errors
/// As [`candles`].
pub async fn candles_raw(
    client: &SchwabClient,
    symbol: &str,
    frequency: Frequency,
    from: i64,
    to: i64,
    extended: bool,
) -> Result<Raw, BrokerageError> {
    if let Frequency::Minute(n) = frequency
        && ![1, 5, 10, 15, 30].contains(&n)
    {
        return Err(SchwabError::Unsupported(format!("schwab has no {n} minute candles")).into());
    }
    let (period_type, frequency_type, every) = frequency.params();
    let width = frequency.window().unwrap_or(to - from).max(1);
    let mut windows = Vec::new();
    let mut start = from;
    while start < to {
        windows.push((start, (start + width).min(to)));
        start += width;
    }
    let mut raw = Raw {
        format: BARS_FORMAT,
        request: Vec::new(),
        pages: Vec::new(),
    };
    let mut covered = to;
    for (start, end) in windows.into_iter().rev() {
        let query = [
            ("symbol", symbol.to_string()),
            ("periodType", period_type.into()),
            ("frequencyType", frequency_type.into()),
            ("frequency", every.to_string()),
            ("startDate", (start * 1000).to_string()),
            ("endDate", (end * 1000).to_string()),
            ("needExtendedHoursData", extended.to_string()),
        ];
        match client.get_bytes(PRICE_HISTORY, &query).await {
            Ok(page) => raw.pages.push(page),
            Err(SchwabError::RateLimited(held)) if covered < to => {
                return Err(BrokerageError::RateLimitedPart {
                    retry_after_ms: held.retry_after_ms(),
                    bars: tidy(parse_pages(&raw.pages, frequency)?, covered, to),
                    from: covered,
                });
            }
            Err(e) => return Err(e.into()),
        }
        let params: serde_json::Map<String, Value> = query
            .into_iter()
            .map(|(name, value)| (name.to_string(), value.into()))
            .collect();
        raw.request.push(serde_json::json!({
            "method": "GET", "url": client.url(PRICE_HISTORY), "params": params,
        }));
        covered = start;
    }
    Ok(raw)
}

/// The bars of `pages` of [`BARS_FORMAT`] at `timeframe`, ascending and
/// deduplicated, the first answer of a candle kept: a live read's and a
/// replay's one parse. A page outside the ask's span is the caller's to clip.
///
/// # Errors
/// A format this does not read, a timeframe Schwab has no candles of, a body
/// that is not candles.
pub fn parse_bars(
    format: &str,
    pages: &[Bytes],
    timeframe: Timeframe,
) -> Result<Vec<OHLCV>, BrokerageError> {
    if format != BARS_FORMAT {
        return Err(BrokerageError::Provider(format!(
            "schwab reads no {format}"
        )));
    }
    let frequency = Frequency::of(timeframe)
        .ok_or_else(|| BrokerageError::Unsupported(format!("schwab has no {timeframe:?} bars")))?;
    parse_pages(pages, frequency)
}

fn parse_pages(pages: &[Bytes], frequency: Frequency) -> Result<Vec<OHLCV>, BrokerageError> {
    let mut bars = Vec::new();
    for page in pages {
        for body in serde_json::Deserializer::from_slice(page).into_iter::<Value>() {
            let body = body.map_err(|e| SchwabError::Decode(format!("{PRICE_HISTORY}: {e}")))?;
            for candle in body["candles"].as_array().into_iter().flatten() {
                bars.push(bar(candle, frequency)?);
            }
        }
    }
    bars.sort_by_key(|bar| bar.time);
    bars.dedup_by_key(|bar| bar.time);
    Ok(bars)
}

/// One `pricehistory` ask as Schwab's own words: a period of a type, or a
/// window in epoch ms, at a frequency, with the extended session and the
/// previous close on request.
#[derive(Debug, Clone, Copy)]
pub struct PriceHistory<'a> {
    pub symbol: &'a str,
    /// `day`, `month`, `year` or `ytd`.
    pub period_type: &'a str,
    /// How many of `period_type`; `None` is Schwab's default.
    pub period: Option<u8>,
    /// `minute`, `daily`, `weekly` or `monthly`.
    pub frequency_type: &'a str,
    pub frequency: u8,
    pub start_ms: Option<i64>,
    pub end_ms: Option<i64>,
    pub extended: bool,
    /// `needPreviousClose`: the answer's `previousClose` and its date.
    pub previous_close: bool,
}

impl PriceHistory<'_> {
    /// Whether Schwab takes the combination (the portal's table).
    fn valid(&self) -> bool {
        let periods: &[u8] = match self.period_type {
            "day" => &[1, 2, 3, 4, 5, 10],
            "month" => &[1, 2, 3, 6],
            "year" => &[1, 2, 3, 5, 10, 15, 20],
            "ytd" => &[1],
            _ => return false,
        };
        let types: &[&str] = match self.period_type {
            "day" => &["minute"],
            "month" | "ytd" => &["daily", "weekly"],
            _ => &["daily", "weekly", "monthly"],
        };
        let frequencies: &[u8] = if self.frequency_type == "minute" {
            &[1, 5, 10, 15, 30]
        } else {
            &[1]
        };
        self.period.is_none_or(|p| periods.contains(&p))
            && types.contains(&self.frequency_type)
            && frequencies.contains(&self.frequency)
    }
}

/// `pricehistory` as asked, the answer as sent (`candles`, `symbol`,
/// `empty`, and `previousClose`/`previousCloseDate` when asked).
///
/// # Errors
/// A combination Schwab does not take; the client's.
pub async fn price_history(
    client: &SchwabClient,
    ask: &PriceHistory<'_>,
) -> Result<Value, SchwabError> {
    if !ask.valid() {
        return Err(SchwabError::Unsupported(format!(
            "schwab pricehistory takes no {:?} {} of {} every {} {}",
            ask.period, ask.period_type, ask.symbol, ask.frequency, ask.frequency_type
        )));
    }
    let mut query = vec![
        ("symbol", ask.symbol.to_string()),
        ("periodType", ask.period_type.to_string()),
        ("frequencyType", ask.frequency_type.to_string()),
        ("frequency", ask.frequency.to_string()),
        ("needExtendedHoursData", ask.extended.to_string()),
        ("needPreviousClose", ask.previous_close.to_string()),
    ];
    if let Some(period) = ask.period {
        query.push(("period", period.to_string()));
    }
    if let Some(start) = ask.start_ms {
        query.push(("startDate", start.to_string()));
    }
    if let Some(end) = ask.end_ms {
        query.push(("endDate", end.to_string()));
    }
    client.get("/marketdata/v1/pricehistory", &query).await
}

/// One candle. Daily and longer move to their session date's UTC midnight,
/// then to the period's start.
fn bar(candle: &Value, frequency: Frequency) -> Result<OHLCV, SchwabError> {
    let unread = || SchwabError::Decode(format!("a candle unread: {candle}"));
    let price = |key: &str| px::from_json(&candle[key]).ok_or_else(unread);
    let opened = candle["datetime"].as_i64().ok_or_else(unread)? / 1000;
    let time = match frequency {
        Frequency::Minute(_) => opened,
        Frequency::Daily | Frequency::Weekly | Frequency::Monthly => {
            let d = jiff::Timestamp::from_second(opened)
                .ok()
                .and_then(|ts| ts.in_tz("America/New_York").ok())
                .ok_or_else(unread)?
                .date();
            let midnight = d
                .at(0, 0, 0, 0)
                .to_zoned_datetime(jiff::tz::TimeZone::UTC)
                .map_err(|_| unread())?;
            let timeframe = match frequency {
                Frequency::Weekly => Timeframe::Weekly,
                Frequency::Monthly => Timeframe::Monthly,
                _ => Timeframe::Daily,
            };
            bar_start(midnight.timestamp().as_second(), timeframe)
        }
    };
    Ok(OHLCV {
        time,
        open: price("open")?,
        high: price("high")?,
        low: price("low")?,
        close: price("close")?,
        // Schwab serves no coin: a volume is whole.
        volume: px::count(
            "schwab",
            px::from_json(&candle["volume"]).unwrap_or_default(),
            false,
        )
        .map_err(SchwabError::Decode)?,
        vwap: None,
        ..OHLCV::default()
    })
}

/// The hub's bars client over one sign-in. Schwab states no adjustment basis;
/// the provider table assumes split-spinoff, as it does TradeStation's.
#[derive(Debug, Clone)]
pub struct SchwabBars(SchwabClient, Fronts);

/// How long a dated future's answer stands: a roll moves the front.
const FRONT_FOR: std::time::Duration = std::time::Duration::from_secs(3600);

/// Whether each dated future was its root's front, and when that was read.
type Fronts =
    std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, (std::time::Instant, bool)>>>;

impl SchwabBars {
    #[must_use]
    pub fn new(client: SchwabClient) -> Self {
        Self(client, Fronts::default())
    }

    /// `pricehistory` answers a future's front whichever month it is asked
    /// (M, 2026-11-04: `/NQH27` and `/NQZ27` the candles of `/NQZ26`), so a
    /// dated future `/quotes` does not call active is refused, for a source
    /// that has its own to serve it.
    async fn its_own_candles(&self, item: &Subject, spelled: &str) -> Result<(), BrokerageError> {
        if !matches!(
            item,
            Subject::Instrument(taji_plugin::vendor::brokerage::Instrument::Future { .. })
        ) {
            return Ok(());
        }
        let held = (self.1.lock().expect("the fronts").get(spelled))
            .filter(|(at, _)| at.elapsed() < FRONT_FOR)
            .map(|(_, front)| *front);
        let front = match held {
            Some(front) => front,
            None => {
                let body = market::quotes_with(&self.0, &[spelled.to_string()], &["reference"])
                    .await
                    .map_err(BrokerageError::from)?;
                let front = body[spelled]["reference"]["futureIsActive"] != false;
                (self.1.lock().expect("the fronts"))
                    .insert(spelled.to_string(), (std::time::Instant::now(), front));
                front
            }
        };
        if front {
            return Ok(());
        }
        Err(BrokerageError::Unsupported(format!(
            "schwab's candles of {spelled} are its front's"
        )))
    }

    /// What `item` at `timeframe` in `session` asks Schwab: its spelling, the
    /// cadence and whether the extended session rides.
    fn ask(
        item: &Subject,
        timeframe: Timeframe,
        session: EquitySession,
    ) -> Result<(String, Frequency, bool), BrokerageError> {
        let frequency = Frequency::of(timeframe).ok_or_else(|| {
            BrokerageError::Unsupported(format!("schwab has no {timeframe:?} bars"))
        })?;
        let extended = match session {
            EquitySession::Regular => false,
            EquitySession::Extended => true,
            other => {
                return Err(taji_plugin::vendor::brokerage::traits::unserved_session(
                    other,
                ));
            }
        };
        let spelled = symbol::spell(item)
            .ok_or_else(|| BrokerageError::Unsupported(format!("schwab has no {item}")))?;
        Ok((spelled, frequency, extended))
    }

    async fn bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        session: EquitySession,
    ) -> Result<Vec<OHLCV>, BrokerageError> {
        let (spelled, frequency, extended) = Self::ask(item, timeframe, session)?;
        self.its_own_candles(item, &spelled).await?;
        candles(&self.0, &spelled, frequency, start, end, extended).await
    }

    async fn bars_raw(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        span: (i64, i64),
        adjustment: taji_plugin::vendor::types::Adjustment,
        session: EquitySession,
    ) -> Result<Raw, BrokerageError> {
        basis(adjustment)?;
        let (spelled, frequency, extended) = Self::ask(item, timeframe, session)?;
        self.its_own_candles(item, &spelled).await?;
        candles_raw(&self.0, &spelled, frequency, span.0, span.1, extended).await
    }
}

/// Schwab states no adjustment basis; only the table's split-spinoff is served.
fn basis(adjustment: taji_plugin::vendor::types::Adjustment) -> Result<(), BrokerageError> {
    if adjustment == taji_plugin::vendor::types::Adjustment::SplitSpinoff {
        return Ok(());
    }
    Err(BrokerageError::Provider(format!(
        "schwab states no {adjustment:?} basis"
    )))
}

type Bars<'a> = Pin<Box<dyn Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + 'a>>;

impl HistoricalData for SchwabBars {
    fn get_bars(&self, item: &Subject, timeframe: Timeframe, start: i64, end: i64) -> Bars<'_> {
        let item = item.clone();
        Box::pin(async move {
            self.bars(&item, timeframe, start, end, EquitySession::Regular)
                .await
        })
    }

    fn get_bars_session(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: taji_plugin::vendor::types::Adjustment,
        session: EquitySession,
    ) -> Bars<'_> {
        let item = item.clone();
        Box::pin(async move {
            basis(adjustment)?;
            self.bars(&item, timeframe, start, end, session).await
        })
    }

    fn get_bars_session_raw(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: taji_plugin::vendor::types::Adjustment,
        session: EquitySession,
    ) -> Option<RawBars<'_>> {
        let item = item.clone();
        Some(Box::pin(async move {
            self.bars_raw(&item, timeframe, (start, end), adjustment, session)
                .await
        }))
    }

    /// One `/quotes` ask: `Some(false)` only when the answer names `item`
    /// in `errors.invalidSymbols` and sends no entry for it; a refused or
    /// failed ask, or an answer that says neither, is `None`.
    fn reach_share(&self, _item: &Subject) -> usize {
        crate::ratelimit::REACH_SHARE
    }

    fn listed(&self, item: &Subject) -> Pin<Box<dyn Future<Output = Option<bool>> + Send + '_>> {
        let spelled = symbol::spell(item);
        Box::pin(async move {
            let spelled = spelled?;
            let body = market::quotes_with(&self.0, std::slice::from_ref(&spelled), &["quote"])
                .await
                .ok()?;
            if body[&spelled].is_object() {
                return Some(true);
            }
            body["errors"]["invalidSymbols"]
                .as_array()?
                .iter()
                .any(|s| s.as_str() == Some(&spelled))
                .then_some(false)
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass};

    use super::*;
    use crate::http::tests::client;

    fn it(text: &str) -> Subject {
        text.parse().expect("an item")
    }

    /// 2024-01-02 14:30 UTC, 09:30 ET.
    const OPEN: i64 = 1_704_205_800;

    fn dated_quote(symbol: &str, active: bool) -> Mock {
        Mock::given(method("GET"))
            .and(path("/marketdata/v1/quotes"))
            .and(query_param("symbols", symbol))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                symbol: {"reference": {"futureIsActive": active}},
            })))
    }

    /// Schwab answers any month of a root with its front's candles: a later
    /// month is refused before it can be stored under the wrong name, its
    /// answer read once.
    #[tokio::test]
    async fn a_later_month_is_refused_its_fronts_candles() {
        let server = MockServer::start().await;
        dated_quote("/NQH27", false).expect(1).mount(&server).await;
        let bars = SchwabBars::new(client(&server));
        for _ in 0..2 {
            let refused = bars
                .bars(
                    &it("future:NQH27"),
                    Timeframe::Daily,
                    OPEN,
                    OPEN + 86_400,
                    EquitySession::Regular,
                )
                .await
                .expect_err("not its own candles");
            assert!(
                matches!(refused, BrokerageError::Unsupported(_)),
                "{refused:?}"
            );
        }
    }

    /// The front, and a future's root, read on: no price history refused.
    #[tokio::test]
    async fn the_front_and_a_root_keep_their_candles() {
        let server = MockServer::start().await;
        dated_quote("/NQZ26", true).mount(&server).await;
        Mock::given(method("GET"))
            .and(path("/marketdata/v1/pricehistory"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "symbol": "/NQZ26", "empty": true, "candles": [],
            })))
            .mount(&server)
            .await;
        let bars = SchwabBars::new(client(&server));
        for item in ["future:NQZ26", "continuous:@NQ"] {
            bars.bars(
                &it(item),
                Timeframe::Daily,
                OPEN,
                OPEN + 86_400,
                EquitySession::Regular,
            )
            .await
            .unwrap_or_else(|e| panic!("{item}: {e:?}"));
        }
    }

    /// Every period and frequency the portal's table allows is sent as
    /// asked, the previous close with it; any other is refused before HTTP.
    #[tokio::test]
    async fn price_history_sends_each_combination_and_the_previous_close() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/marketdata/v1/pricehistory"))
            .and(query_param("needPreviousClose", "true"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "symbol": "AAPL", "empty": false, "candles": [],
                "previousClose": 190.5, "previousCloseDate": 1_704_153_600_000_i64,
            })))
            .mount(&server)
            .await;
        let c = client(&server);
        let ask = |period_type, period, frequency_type, frequency| PriceHistory {
            symbol: "AAPL",
            period_type,
            period,
            frequency_type,
            frequency,
            start_ms: None,
            end_ms: None,
            extended: false,
            previous_close: true,
        };
        let mut sent = 0;
        for (period_type, periods, types) in [
            ("day", &[1, 2, 3, 4, 5, 10][..], &["minute"][..]),
            ("month", &[1, 2, 3, 6][..], &["daily", "weekly"][..]),
            (
                "year",
                &[1, 2, 3, 5, 10, 15, 20][..],
                &["daily", "weekly", "monthly"][..],
            ),
            ("ytd", &[1][..], &["daily", "weekly"][..]),
        ] {
            for period in periods {
                for frequency_type in types {
                    let frequencies: &[u8] = if *frequency_type == "minute" {
                        &[1, 5, 10, 15, 30]
                    } else {
                        &[1]
                    };
                    for frequency in frequencies {
                        let body = price_history(
                            &c,
                            &ask(period_type, Some(*period), frequency_type, *frequency),
                        )
                        .await
                        .unwrap();
                        assert_eq!(body["previousClose"], 190.5);
                        sent += 1;
                    }
                }
            }
        }
        assert_eq!(sent, 30 + 8 + 21 + 2);
        for refused in [
            ask("day", Some(6), "minute", 1),
            ask("day", Some(1), "daily", 1),
            ask("month", Some(1), "minute", 5),
            ask("year", Some(1), "daily", 5),
            ask("ytd", Some(1), "monthly", 1),
            ask("week", None, "daily", 1),
        ] {
            assert!(price_history(&c, &refused).await.is_err(), "{refused:?}");
        }
        assert_eq!(server.received_requests().await.unwrap().len(), sent);
    }

    fn candle(ms: i64, close: f64) -> Value {
        json!({"open": 1.0, "high": 2.0, "low": 0.5, "close": close, "volume": 100, "datetime": ms})
    }

    #[tokio::test]
    async fn each_cadence_asks_its_own_params_with_the_range_in_ms() {
        for (frequency, period_type, frequency_type, every) in [
            (Frequency::Minute(1), "day", "minute", "1"),
            (Frequency::Minute(5), "day", "minute", "5"),
            (Frequency::Minute(10), "day", "minute", "10"),
            (Frequency::Minute(15), "day", "minute", "15"),
            (Frequency::Minute(30), "day", "minute", "30"),
            (Frequency::Daily, "year", "daily", "1"),
            (Frequency::Weekly, "year", "weekly", "1"),
            (Frequency::Monthly, "year", "monthly", "1"),
        ] {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/marketdata/v1/pricehistory"))
                .and(query_param("symbol", "AAPL"))
                .and(query_param("periodType", period_type))
                .and(query_param("frequencyType", frequency_type))
                .and(query_param("frequency", every))
                .and(query_param("startDate", (OPEN * 1000).to_string()))
                .and(query_param("endDate", ((OPEN + 3600) * 1000).to_string()))
                .and(query_param("needExtendedHoursData", "false"))
                .respond_with(ResponseTemplate::new(200).set_body_json(
                    json!({"candles": [candle(OPEN * 1000, 1.5)], "symbol": "AAPL", "empty": false}),
                ))
                .expect(1)
                .mount(&server)
                .await;
            candles(
                &client(&server),
                "AAPL",
                frequency,
                OPEN,
                OPEN + 3600,
                false,
            )
            .await
            .unwrap_or_else(|e| panic!("{frequency:?}: {e}"));
        }
    }

    #[tokio::test]
    async fn a_long_minute_ask_is_cut_to_the_depth_one_call_reaches() {
        let server = MockServer::start().await;
        let second = OPEN + 48 * DAY;
        Mock::given(method("GET"))
            .and(path("/marketdata/v1/pricehistory"))
            .and(query_param("startDate", (OPEN * 1000).to_string()))
            .and(query_param("endDate", (second * 1000).to_string()))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "candles": [candle(OPEN * 1000, 1.0), candle(second * 1000, 9.0)],
                "empty": false,
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/marketdata/v1/pricehistory"))
            .and(query_param("startDate", (second * 1000).to_string()))
            .and(query_param(
                "endDate",
                ((second + 2 * DAY) * 1000).to_string(),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "candles": [candle(second * 1000, 2.0), candle((second + 60) * 1000, 3.0)],
                "empty": false,
            })))
            .expect(1)
            .mount(&server)
            .await;
        let bars = candles(
            &client(&server),
            "AAPL",
            Frequency::Minute(1),
            OPEN,
            second + 2 * DAY,
            false,
        )
        .await
        .unwrap();
        assert_eq!(
            bars.iter().map(|b| b.time).collect::<Vec<_>>(),
            [OPEN, second, second + 60]
        );
    }

    /// A 429 on the earlier window keeps the later one, as the part of the
    /// ask that landed.
    #[tokio::test]
    async fn a_429_after_a_window_keeps_the_windows_that_landed() {
        let server = MockServer::start().await;
        let second = OPEN + 48 * DAY;
        Mock::given(method("GET"))
            .and(query_param("startDate", (second * 1000).to_string()))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "candles": [candle(second * 1000, 2.0), candle((second + 60) * 1000, 3.0)],
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(query_param("startDate", (OPEN * 1000).to_string()))
            .respond_with(ResponseTemplate::new(429))
            .expect(1)
            .mount(&server)
            .await;
        let got = SchwabBars::new(client(&server))
            .get_bars(
                &it("equity:AAPL"),
                Timeframe::OneMinute,
                OPEN,
                second + 2 * DAY,
            )
            .await;
        let Err(BrokerageError::RateLimitedPart { bars, from, .. }) = got else {
            panic!("{got:?}");
        };
        assert_eq!(from, second);
        assert_eq!(
            bars.iter().map(|b| b.time).collect::<Vec<_>>(),
            [second, second + 60]
        );
    }

    /// A pull keeps each window's body as sent, the latest first, with one
    /// `request` entry apiece and no token; the read is those pages parsed.
    #[tokio::test]
    async fn a_raw_pull_keeps_each_windows_bytes_and_the_read_is_their_parse() {
        use wiremock::matchers::header;

        let server = MockServer::start().await;
        let second = OPEN + 48 * DAY;
        let page = |ms: i64, close: &str| {
            format!(
                r#"{{ "symbol":"AAPL", "empty":false, "candles":[{{"open":1.0,"high":2.0,"low":0.5,"close":{close},"volume":100,"datetime":{ms}}}] }}"#
            )
        };
        let (early, late) = (page(OPEN * 1000, "1.25"), page(second * 1000, "2.5"));
        for (start, body) in [(OPEN, &early), (second, &late)] {
            Mock::given(method("GET"))
                .and(path("/marketdata/v1/pricehistory"))
                .and(header("Authorization", "Bearer test-access"))
                .and(query_param("startDate", (start * 1000).to_string()))
                .respond_with(ResponseTemplate::new(200).set_body_string(body.clone()))
                .expect(2)
                .mount(&server)
                .await;
        }
        let bars = SchwabBars::new(client(&server));
        let ask = (
            &it("equity:AAPL"),
            Timeframe::OneMinute,
            OPEN,
            second + 2 * DAY,
        );
        let raw = bars
            .get_bars_session_raw(
                ask.0,
                ask.1,
                ask.2,
                ask.3,
                taji_plugin::vendor::types::Adjustment::SplitSpinoff,
                EquitySession::Regular,
            )
            .expect("offered")
            .await
            .unwrap();
        assert_eq!(raw.format, BARS_FORMAT);
        assert_eq!(
            raw.pages,
            [Bytes::from(late.clone()), Bytes::from(early.clone())]
        );
        assert_eq!(raw.request.len(), 2);
        for (entry, start) in raw.request.iter().zip([second, OPEN]) {
            assert_eq!(entry["method"], "GET");
            assert!(
                entry["url"]
                    .as_str()
                    .is_some_and(|url| url.ends_with("/marketdata/v1/pricehistory"))
            );
            assert_eq!(entry["params"]["symbol"], "AAPL");
            assert_eq!(entry["params"]["startDate"], (start * 1000).to_string());
        }
        let request = serde_json::Value::Array(raw.request.clone()).to_string();
        for secret in [
            "test-access",
            "test-key",
            "test-secret",
            "Bearer",
            "Authorization",
        ] {
            assert!(!request.contains(secret), "{secret} in {request}");
        }
        let parsed = parse_bars(raw.format, &raw.pages, Timeframe::OneMinute).unwrap();
        assert_eq!(
            parsed.iter().map(|b| b.time).collect::<Vec<_>>(),
            [OPEN, second]
        );
        let read = bars.get_bars(ask.0, ask.1, ask.2, ask.3).await.unwrap();
        assert_eq!(read, parsed);
    }

    /// A stored body is its pages back to back; its parse is the pages' parse.
    #[test]
    fn parse_bars_reads_a_body_of_pages_back_to_back() {
        let page = |ms: i64| {
            Bytes::from(format!(
                r#"{{"symbol":"AAPL","empty":false,"candles":[{{"open":1.0,"high":2.0,"low":0.5,"close":1.5,"volume":100,"datetime":{ms}}}]}}"#
            ))
        };
        let pages = [page(1_704_175_200_000), page(1_704_261_600_000)];
        let apart = parse_bars(BARS_FORMAT, &pages, Timeframe::Daily).unwrap();
        assert_eq!(apart.len(), 2);
        let joined = Bytes::from(pages.concat());
        assert_eq!(
            parse_bars(BARS_FORMAT, &[joined], Timeframe::Daily).unwrap(),
            apart
        );
        // One candle shape serves every class `pricehistory` answers.
        for class in [
            InstrumentClass::Equity,
            InstrumentClass::Index,
            InstrumentClass::Future,
            InstrumentClass::Option,
        ] {
            crate::source::tests::holds(class, DataProduct::Bars, &apart);
        }
    }

    #[test]
    fn parse_bars_refuses_a_format_it_does_not_read_and_a_timeframe_schwab_lacks() {
        let page = [Bytes::from_static(br#"{"candles":[]}"#)];
        assert!(parse_bars("alpaca.bars.v1", &page, Timeframe::Daily).is_err());
        assert!(parse_bars(BARS_FORMAT, &page, Timeframe::OneHour).is_err());
        assert!(
            parse_bars(BARS_FORMAT, &page, Timeframe::Daily)
                .unwrap()
                .is_empty()
        );
        assert!(
            parse_bars(
                BARS_FORMAT,
                &[Bytes::from_static(b"<html>")],
                Timeframe::Daily
            )
            .is_err()
        );
    }

    #[tokio::test]
    async fn an_empty_answer_is_no_bars() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/marketdata/v1/pricehistory"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"candles": [], "symbol": "AAPL", "empty": true})),
            )
            .mount(&server)
            .await;
        let bars = SchwabBars::new(client(&server))
            .get_bars(&it("equity:AAPL"), Timeframe::OneMinute, OPEN, OPEN + 60)
            .await
            .unwrap();
        assert!(bars.is_empty());
    }

    /// A daily candle stamped at its date's Central midnight (06:00 UTC in
    /// winter) is kept at UTC midnight of the same date.
    #[tokio::test]
    async fn a_daily_candle_lands_on_its_session_dates_utc_midnight() {
        let server = MockServer::start().await;
        let jan_2 = 1_704_153_600;
        Mock::given(method("GET"))
            .and(path("/marketdata/v1/pricehistory"))
            .and(query_param("frequencyType", "daily"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "candles": [candle((jan_2 + 6 * 3600) * 1000, 185.64)],
                "empty": false,
            })))
            .mount(&server)
            .await;
        let bars = SchwabBars::new(client(&server))
            .get_bars(&it("equity:AAPL"), Timeframe::Daily, jan_2, jan_2 + DAY)
            .await
            .unwrap();
        assert_eq!(bars.len(), 1);
        assert_eq!(bars[0].time, jan_2);
        assert!(bars[0].is_canonical(Timeframe::Daily));
    }

    /// A candle's price reads as its text; a fractional share volume is
    /// refused, naming the vendor and the value.
    #[test]
    fn a_candle_reads_exactly_and_a_share_is_whole() {
        let row = |volume: f64| {
            json!({"datetime": OPEN * 1000, "open": 1234.5678901, "high": 1234.5678901,
                   "low": 1234.5678901, "close": 1234.5678901, "volume": volume})
        };
        let read = bar(&row(100.0), Frequency::Minute(1)).unwrap();
        assert_eq!(read.close.to_string(), "1234.5678901");
        assert_eq!(read.volume, rust_decimal::Decimal::from(100));
        let rounded = bar(&row(10.5), Frequency::Minute(1)).unwrap();
        assert_eq!(rounded.volume, rust_decimal::Decimal::from(10));
    }

    /// Each class asks `pricehistory` in Schwab's spelling and reads its
    /// answer shaped as Schwab's, its figures made up: an index (`$SPX`) whose candles carry no
    /// volume, a dated future (`/ESZ26`) and its continuous `/ES`, and an
    /// option under its padded OCC (daily stamps to the session date).
    #[tokio::test]
    async fn each_class_asks_in_schwabs_spelling_and_reads_its_answer() {
        let server = MockServer::start().await;
        dated_quote("/ESZ26", true).mount(&server).await;
        let answers = [
            (
                "$SPX",
                "minute",
                json!([
                {"open": 6000.5, "high": 6010.5, "low": 6000.5, "close": 6005.5, "volume": 0, "datetime": 1_793_021_400_000_i64},
                {"open": 6005.0, "high": 6005.0, "low": 5995.5, "close": 5995.5, "volume": 0, "datetime": 1_793_021_460_000_i64}]),
            ),
            (
                "/ESZ26",
                "minute",
                json!([
                {"open": 6000.0, "high": 6000.5, "low": 5999.25, "close": 5999.5, "volume": 100, "datetime": 1_793_019_000_000_i64},
                {"open": 5999.25, "high": 6000.5, "low": 5999.0, "close": 6000.5, "volume": 200, "datetime": 1_793_019_060_000_i64}]),
            ),
            (
                "/ES",
                "minute",
                json!([
                {"open": 6000.0, "high": 6000.5, "low": 5999.25, "close": 5999.5, "volume": 100, "datetime": 1_793_019_000_000_i64}]),
            ),
            (
                "AAPL  261218C00250000",
                "daily",
                json!([
                {"open": 90.5, "high": 95.5, "low": 88.5, "close": 88.5, "volume": 10, "datetime": 1_790_571_600_000_i64},
                {"open": 85.5, "high": 86.5, "low": 84.5, "close": 86.0, "volume": 20, "datetime": 1_790_658_000_000_i64}]),
            ),
        ];
        for (symbol, frequency, candles) in answers {
            Mock::given(method("GET"))
                .and(path("/marketdata/v1/pricehistory"))
                .and(query_param("symbol", symbol))
                .and(query_param("frequencyType", frequency))
                .respond_with(
                    ResponseTemplate::new(200).set_body_json(
                        json!({"symbol": symbol, "empty": false, "candles": candles}),
                    ),
                )
                .expect(1)
                .mount(&server)
                .await;
        }
        let bars = SchwabBars::new(client(&server));
        let read = |item: &str, timeframe, from| {
            let bars = &bars;
            let item = it(item);
            async move {
                bars.get_bars(&item, timeframe, from, from + 3 * DAY)
                    .await
                    .unwrap()
            }
        };
        let spx = read("index:$SPX.X", Timeframe::OneMinute, 1_793_021_400).await;
        assert_eq!(
            spx.iter()
                .map(|b| (b.time, b.close.to_string(), b.volume.to_string()))
                .collect::<Vec<_>>(),
            [
                (1_793_021_400, "6005.5".to_string(), "0".to_string()),
                (1_793_021_460, "5995.5".to_string(), "0".to_string())
            ]
        );
        let dated = read("future:ESZ26", Timeframe::OneMinute, 1_793_019_000).await;
        assert_eq!(
            dated
                .iter()
                .map(|b| (b.time, b.volume.to_string()))
                .collect::<Vec<_>>(),
            [
                (1_793_019_000, "100".to_string()),
                (1_793_019_060, "200".to_string())
            ]
        );
        let front = read("continuous:@ES", Timeframe::OneMinute, 1_793_019_000).await;
        assert_eq!(front.len(), 1);
        let option = read(
            "option:AAPL261218C00250000",
            Timeframe::Daily,
            1_790_553_600,
        )
        .await;
        assert_eq!(
            option
                .iter()
                .map(|b| (b.time, b.high.to_string()))
                .collect::<Vec<_>>(),
            [
                (1_790_553_600, "95.5".to_string()),
                (1_790_640_000, "86.5".to_string())
            ]
        );
        assert!(option.iter().all(|b| b.is_canonical(Timeframe::Daily)));
    }

    /// `listed` asks `/quotes` once: an entry is listed, a name in
    /// `invalidSymbols` is not, and a refusal or a silent answer is unknown.
    #[tokio::test]
    async fn listed_reads_quotes_for_an_entry_an_invalid_name_and_a_failure() {
        let ask = |body: ResponseTemplate, symbol: &'static str| async move {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/marketdata/v1/quotes"))
                .and(query_param("symbols", "AAPL"))
                .respond_with(body)
                .expect(1)
                .mount(&server)
                .await;
            SchwabBars::new(client(&server))
                .listed(&it(&format!("equity:{symbol}")))
                .await
        };
        let ok = |body| ResponseTemplate::new(200).set_body_json::<Value>(body);
        assert_eq!(
            ask(ok(json!({"AAPL": {"symbol": "AAPL", "quote": {}}})), "aapl").await,
            Some(true)
        );
        assert_eq!(
            ask(ok(json!({"errors": {"invalidSymbols": ["AAPL"]}})), "AAPL").await,
            Some(false)
        );
        assert_eq!(ask(ok(json!({})), "AAPL").await, None);
        assert_eq!(
            ask(ok(json!({"errors": {"invalidSymbols": ["MSFT"]}})), "AAPL").await,
            None
        );
        for status in [401, 404, 429, 500] {
            assert_eq!(
                ask(ResponseTemplate::new(status), "AAPL").await,
                None,
                "{status}"
            );
        }
    }

    #[tokio::test]
    async fn extended_hours_are_asked_and_24h_refused() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(query_param("needExtendedHoursData", "true"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"candles": []})))
            .expect(1)
            .mount(&server)
            .await;
        let bars = SchwabBars::new(client(&server));
        let at = |session| {
            bars.get_bars_session(
                &it("equity:AAPL"),
                Timeframe::OneMinute,
                OPEN,
                OPEN + 60,
                taji_plugin::vendor::types::Adjustment::SplitSpinoff,
                session,
            )
        };
        assert!(at(EquitySession::Extended).await.is_ok());
        assert!(at(EquitySession::H24).await.is_err());
        assert!(
            bars.get_bars(&it("equity:AAPL"), Timeframe::OneHour, OPEN, OPEN + 60)
                .await
                .is_err()
        );
    }
}
