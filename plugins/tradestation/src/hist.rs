//! `TsBars` -- this crate's bar fetch as `taji_plugin::vendor::brokerage::HistoricalData`.
//!
//! The seam already existed ([`crate::bars::GetBars`] outbound,
//! [`crate::bars::decode_bars_response`] inbound, [`crate::stamp`] converting
//! both ways); this is only the neutral trait over it, so a chart engine can
//! hold `Arc<dyn HistoricalData>` and never name a TradeStation type.
//!
//! # Six timeframes, and the rest refuse
//!
//! `1m`, `5m`, `30m`, `1h`, `4h` and `D` are what this adapter sends; the
//! vendor's 5 and 30 minute bars equal the fold of its 1m
//! (`plugins/tradestation/README.md`). Every other word is an `Err`, not a near
//! neighbour: a caller asking for 15-minute bars and receiving 5-minute ones
//! would be a wrong answer that looks fine.
//!
//! `1h` and `4h` count from the session's open, as the vendor does, and are
//! served only where that is Taji's grid: the regular equity session
//! (`Default`, from 09:30), the extended one (`USEQ24Hour`, from 04:00) and
//! futures (from 18:00). Every other session refuses and the caller folds
//! from 30m: `USEQ24Hour` carries no overnight bar (measured 2026-11-01), so
//! it is the extended session, not the 24-hour one. The vendor
//! stamps a bar's end and a session's last bar is cut short by the close, so
//! the start is read off the grid ([`Grid::start`]), never end minus width.
//!
//! # No quotes
//!
//! The one-symbol `quote` and tick prints (which the vendor does not serve)
//! answer `Provider("not supported")` rather than a fabricated shape; the hub
//! reads quotes off [`crate::quotes`] directly.
//!
//! # The LIVE market-data host, on both arms
//!
//! [`crate::bars::GetBars::url`] builds against [`crate::API_BASE`], and the
//! crate invariant above it ("no market-data code ever resolves against
//! [`crate::SIM_API_BASE`]") is why this client is `Env::Live` even when the
//! ORDER path beside it is `Env::Sim`: a practice brokerage account is an
//! account fact, and market data is not account data.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use bytes::Bytes;
use chrono::{DateTime, Datelike, TimeZone, Utc};
use rust_decimal::Decimal;
use taji_plugin::vendor::brokerage::calendar::{et_wall_instant, session_open_utc};
use taji_plugin::vendor::brokerage::traits::{Raw, RawBars};
use taji_plugin::vendor::brokerage::{
    BrokerageError, EquitySession, HistoricalData, InstrumentClass, Subject,
};
use taji_plugin::vendor::types::{
    Adjustment, OHLCV, Timeframe, bar_start_from, enforce_canonical, px,
};

use crate::TsError;
use crate::auth::TokenStore;
use crate::bars::{self, Bound, GetBars, SessionTemplate};
use crate::futures_broker::map_err;
use crate::http::TsClient;
use crate::ratelimit::RateLimits;
use crate::stamp::{BarUnit, Unit};

/// [`Raw::format`] of a bars answer: one `{"Bars":[...]}` body per window, back to back.
pub const BARS_FORMAT: &str = "tradestation.bars.v1";

pub struct TsBars {
    client: TsClient,
}

/// Where an hour tier's session opens, which its bars count from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Grid {
    /// The regular equity session, 09:30 ET.
    Regular,
    /// The extended equity session, 04:00 ET.
    Extended,
    /// Globex, the latest 18:00 ET.
    Globex,
}

impl Grid {
    /// The start of the `timeframe` bar the vendor stamped `close`; `None`
    /// where no session opens that day.
    fn start(self, close: i64, timeframe: Timeframe) -> Option<i64> {
        let inside = close - 1;
        let ny = jiff::Timestamp::from_second(inside)
            .ok()?
            .in_tz("America/New_York")
            .ok()?;
        let open = match self {
            Self::Regular => session_open_utc(ny.date())?.as_second(),
            Self::Extended => {
                if !taji_plugin::vendor::brokerage::calendar::is_session_day(ny.date()) {
                    return None;
                }
                et_wall_instant(ny.date(), 4, 0)?.as_second()
            }
            Self::Globex => {
                let today = et_wall_instant(ny.date(), 18, 0)?.as_second();
                if today <= inside {
                    today
                } else {
                    et_wall_instant(ny.date().yesterday().ok()?, 18, 0)?.as_second()
                }
            }
        };
        Some(bar_start_from(inside, timeframe, open))
    }
}

/// How an hour tier is asked of `class` under `template`: the vendor's
/// template and the open its bars count from; any other pair refuses.
fn hour_session(
    class: Option<InstrumentClass>,
    template: Option<SessionTemplate>,
) -> Result<(Option<SessionTemplate>, Grid), BrokerageError> {
    match (class, template) {
        (Some(InstrumentClass::Equity), None) => {
            Ok((Some(SessionTemplate::Default), Grid::Regular))
        }
        (Some(InstrumentClass::Equity), Some(SessionTemplate::Useq24Hour)) => {
            Ok((template, Grid::Extended))
        }
        (Some(InstrumentClass::Future), None) => Ok((None, Grid::Globex)),
        _ => Err(BrokerageError::Unsupported(format!(
            "TsBars sends 1h and 4h for regular and extended equities and futures only; \
             {class:?} under {template:?} is folded from 30m"
        ))),
    }
}

impl TsBars {
    #[must_use]
    pub fn new(caller: impl Into<String>, tokens: TokenStore, limits: Arc<RateLimits>) -> Self {
        Self {
            client: TsClient::new(caller, tokens, limits),
        }
    }

    #[cfg(test)]
    fn with_test_base(mut self, base: impl Into<String>) -> Self {
        self.client = self.client.with_test_base(base);
        self
    }

    /// One vendor window, `[start, end]` (the vendor's bound is inclusive at
    /// both ends): its request entry and the answer as sent. `None` is the
    /// vendor's 404, which a window starting before the contract listed answers.
    async fn window(
        &self,
        symbol: &str,
        unit: BarUnit,
        (start, end): (i64, i64),
        session_template: Option<SessionTemplate>,
    ) -> Result<Option<(serde_json::Value, Bytes)>, BrokerageError> {
        let request = GetBars {
            symbol: symbol.to_string(),
            unit,
            bound: Bound::Window {
                start: instant(start, "start")?,
                end: instant(end, "end")?,
            },
            session_template,
        };
        let url = request.url().map_err(map_err)?;
        #[cfg(test)]
        let url = self
            .client
            .v3_url(url.strip_prefix(&crate::v3_url("")).unwrap_or(&url));
        match self.client.get_bytes(&url).await {
            Err(TsError::Api { status: 404, .. }) => Ok(None),
            answer => Ok(Some((request_entry(&url), answer.map_err(map_err)?))),
        }
    }
}

/// `url`, a GET's `request` entry. The token travels in a header, never here.
pub(crate) fn request_entry(url: &str) -> serde_json::Value {
    let (path, query) = url.split_once('?').unwrap_or((url, ""));
    let params: serde_json::Map<String, serde_json::Value> = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .map(|(name, value)| (name.to_string(), value.into()))
        .collect();
    serde_json::json!({"method": "GET", "url": path, "params": params})
}

/// The vendor's template for `class` in `session`: the extended session is
/// an option's `USOptPreAndPost`, every other class's cut from `USEQ24Hour`;
/// every other session is the default.
fn session_template(
    class: Option<InstrumentClass>,
    session: EquitySession,
) -> Option<SessionTemplate> {
    (session == EquitySession::Extended).then_some(match class {
        Some(InstrumentClass::Option) => SessionTemplate::UsOptPreAndPost,
        _ => SessionTemplate::Useq24Hour,
    })
}

/// Why `session` at `timeframe` under `adjustment` is refused, if it is.
fn served(
    timeframe: Timeframe,
    adjustment: Adjustment,
    session: EquitySession,
) -> Result<(), BrokerageError> {
    let hours = matches!(timeframe, Timeframe::OneHour | Timeframe::FourHour);
    match session {
        EquitySession::H24 | EquitySession::Pre | EquitySession::Post if hours => Err(
            taji_plugin::vendor::brokerage::unserved_tier(timeframe, session),
        ),
        EquitySession::H24 | EquitySession::Pre | EquitySession::Post => {
            Err(taji_plugin::vendor::brokerage::unserved_session(session))
        }
        // The only basis sent.
        EquitySession::Regular | EquitySession::Extended
            if adjustment != Adjustment::SplitSpinoff =>
        {
            Err(BrokerageError::Provider(format!(
                "provider does not support adjustment basis {adjustment:?}; only SplitSpinoff"
            )))
        }
        EquitySession::Regular | EquitySession::Extended => Ok(()),
    }
}

/// How `item` is asked at `timeframe` in `session`: its unit, the template
/// sent and, for an hour tier, the grid its bars count from.
type Shape = (BarUnit, Option<SessionTemplate>, Option<(Grid, Timeframe)>);

fn shape(
    item: &Subject,
    timeframe: Timeframe,
    session: EquitySession,
) -> Result<Shape, BrokerageError> {
    let unit = bar_unit(timeframe, item.class())?;
    let template = session_template(item.class(), session);
    if matches!(timeframe, Timeframe::OneHour | Timeframe::FourHour) {
        let (template, grid) = hour_session(item.class(), template)?;
        Ok((unit, template, Some((grid, timeframe))))
    } else {
        Ok((unit, template, None))
    }
}

/// `item`'s settled bars over `[start, end)` in `pages` of `format`, ascending
/// and deduplicated at the seams of the windows they answer: a live read's and
/// a replay's one parse. A body holds its windows back to back.
///
/// # Errors
/// A format this does not read, a timeframe or session it does not send, a body
/// that is not bars, or a negative volume.
pub fn parse_bars(
    format: &str,
    pages: &[Bytes],
    item: &Subject,
    timeframe: Timeframe,
    session: EquitySession,
    (start, end): (i64, i64),
) -> Result<Vec<OHLCV>, BrokerageError> {
    if format != BARS_FORMAT {
        return Err(BrokerageError::Provider(format!(
            "tradestation reads no {format}"
        )));
    }
    let (unit, _, grid) = shape(item, timeframe, session)?;
    let coin = item.class() == Some(InstrumentClass::Crypto);
    let mut rows = Vec::new();
    for body in pages {
        for page in serde_json::Deserializer::from_slice(body).into_iter::<serde_json::Value>() {
            let page = page.map_err(|e| {
                BrokerageError::Provider(format!("TradeStation bars of {}: {e}", item.key()))
            })?;
            for bar in bars::decode_bars_response(&page, unit).map_err(map_err)? {
                // A forming bar is not a settled observation, and the last one
                // of an up-to-now window always is.
                if !bar.is_final() {
                    continue;
                }
                let mut row = ohlcv(&bar, coin)?;
                if let Some((grid, timeframe)) = grid {
                    // The decoded stamp is the close less one full width.
                    let close = row.time + i64::from(unit.interval) * 60;
                    row.time = grid.start(close, timeframe).unwrap_or(row.time);
                } else if unit.unit == Unit::Minute {
                    // The slot the close falls in or ends at: a session-end bar
                    // stamped short (crypto and forex 21:59Z, an option 16:15 ET)
                    // is its own slot, not the one before.
                    let width = i64::from(unit.interval) * 60;
                    row.time =
                        taji_plugin::vendor::types::bar_start(row.time + width - 1, timeframe);
                }
                rows.push(row);
            }
        }
    }
    rows.retain(|b| (start..end).contains(&b.time));
    // Two windows share the bar at their seam.
    rows.sort_by_key(|b| b.time);
    rows.dedup_by_key(|b| b.time);
    // An hour tier counts from its session's open, not the UTC hour.
    if grid.is_none() {
        enforce_canonical(&mut rows, timeframe, "tradestation");
    }
    Ok(rows)
}

/// A settled `bar`, its volume, tick count and up and down volume
/// [`px::count`]ed (rounded unless a coin's).
///
/// # Errors
/// A figure `px::count` refuses (a negative one).
fn ohlcv(bar: &bars::Bar, coin: bool) -> Result<OHLCV, BrokerageError> {
    let count = |n: Decimal| px::count("tradestation", n, coin).map_err(BrokerageError::Provider);
    Ok(OHLCV {
        time: bar.ts.timestamp(),
        open: bar.open,
        high: bar.high,
        low: bar.low,
        close: bar.close,
        volume: count(bar.volume)?,
        // The vendor's bar carries no VWAP.
        vwap: None,
        trade_count: bar.total_ticks.map(count).transpose()?,
        up_volume: bar.up_volume.map(count).transpose()?,
        down_volume: bar.down_volume.map(count).transpose()?,
    })
}

/// `[start, end)` cut at UTC calendar-month ends: the unit a 1m history is
/// asked in, so each window ends on a month boundary the vendor serves (a
/// span ending mid-month would ask a partial month, which it can 404 when
/// the span has no session). The first window starts at `start`; the
/// caller trims the answer to `end`.
fn month_windows(start: i64, end: i64) -> Vec<(i64, i64)> {
    let month_start = |t: i64, ahead: i32| {
        let at = DateTime::from_timestamp(t, 0)?;
        let months = at.year() * 12 + at.month0() as i32 + ahead;
        Utc.with_ymd_and_hms(
            months.div_euclid(12),
            months.rem_euclid(12) as u32 + 1,
            1,
            0,
            0,
            0,
        )
        .single()
        .map(|t| t.timestamp())
    };
    let mut windows = Vec::new();
    let mut from = start;
    while from < end {
        let Some(next) = month_start(from, 1) else {
            break;
        };
        windows.push((from, next));
        from = next;
    }
    windows
}

/// The six words this adapter sends, and a refusal for every other. `class`
/// picks the daily stamp's arm.
fn bar_unit(
    timeframe: Timeframe,
    class: Option<InstrumentClass>,
) -> Result<BarUnit, BrokerageError> {
    match timeframe {
        Timeframe::OneMinute => Ok(BarUnit::one_minute()),
        Timeframe::FiveMinute => Ok(BarUnit {
            interval: 5,
            unit: Unit::Minute,
        }),
        Timeframe::ThirtyMinute => Ok(BarUnit {
            interval: 30,
            unit: Unit::Minute,
        }),
        Timeframe::OneHour => Ok(BarUnit {
            interval: 60,
            unit: Unit::Minute,
        }),
        Timeframe::FourHour => Ok(BarUnit {
            interval: 240,
            unit: Unit::Minute,
        }),
        Timeframe::Daily => Ok(BarUnit {
            interval: 1,
            unit: match class {
                Some(InstrumentClass::Future | InstrumentClass::FutureOption) => Unit::FuturesDaily,
                Some(InstrumentClass::Crypto | InstrumentClass::Forex) => Unit::CryptoDaily,
                _ => Unit::Daily,
            },
        }),
        other => Err(BrokerageError::Unsupported(format!(
            "TsBars sends 1m, 5m, 30m, 1h, 4h and D only; {other:?} has no TradeStation request \
             this adapter has measured"
        ))),
    }
}

/// The path segment `item` is asked under: [`crate::spell`], an option's
/// space encoded.
fn spelled(item: &Subject) -> Result<String, BrokerageError> {
    crate::spell(item)
        .map(|spelled| spelled.replace(' ', "%20"))
        .map_err(|e| BrokerageError::Provider(e.to_string()))
}

const DAY: i64 = 86_400;

fn not_found(symbol: &str) -> BrokerageError {
    BrokerageError::Provider(format!("tradestation 404: no bars for {symbol}"))
}

fn instant(seconds: i64, which: &str) -> Result<DateTime<Utc>, BrokerageError> {
    DateTime::from_timestamp(seconds, 0)
        .ok_or_else(|| BrokerageError::Provider(format!("{which} {seconds} is not a UTC instant")))
}

impl TsBars {
    async fn bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        span: (i64, i64),
        session: EquitySession,
    ) -> Result<Vec<OHLCV>, BrokerageError> {
        self.bars_at(
            item,
            timeframe,
            span,
            session,
            chrono::DateTime::<chrono::Utc>::from(taji_plugin::clock::system_now()).timestamp(),
        )
        .await
    }

    /// [`Self::bars`] with the instant "now" is read as.
    async fn bars_at(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        span: (i64, i64),
        session: EquitySession,
        now: i64,
    ) -> Result<Vec<OHLCV>, BrokerageError> {
        let raw = self.raw_at(item, timeframe, span, session, now).await?;
        parse_bars(raw.format, &raw.pages, item, timeframe, session, span)
    }

    /// The vendor's answers over `[start, end)` as sent, a window each in order.
    async fn raw_at(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        (start, end): (i64, i64),
        session: EquitySession,
        now: i64,
    ) -> Result<Raw, BrokerageError> {
        let symbol = spelled(item)?;
        let (unit, session_template, _) = shape(item, timeframe, session)?;
        // Minutes one whole UTC month per request, in order; each charges the
        // sign-in's barcharts budget and bar credits.
        let windows = match timeframe {
            Timeframe::OneMinute
            | Timeframe::FiveMinute
            | Timeframe::ThirtyMinute
            | Timeframe::OneHour
            | Timeframe::FourHour => month_windows(start, end),
            _ => vec![(start, end)],
        };
        // No page at all is every window's 404: a contract that has not traded
        // in the range, the vendor's "no bars", which the hub records as fetched, none.
        let mut raw = Raw {
            format: BARS_FORMAT,
            request: Vec::new(),
            pages: Vec::new(),
        };
        for (from, month_end) in windows {
            // The current month stops at now, never further past it than the
            // caller asked.
            let to = month_end.min(now).max(month_end.min(end));
            let mut found = self
                .window(&symbol, unit, (from, to), session_template)
                .await?;
            if found.is_none() && !raw.pages.is_empty() {
                // A window cut short of its month has no session yet.
                if to < month_end {
                    continue;
                }
                return Err(not_found(&symbol));
            }
            // Before the contract listed: bisect for the first start that
            // answers, so the history begins within a day of the listing.
            let (mut lo, mut hi) = (from, if found.is_none() { to } else { from });
            while hi - lo > DAY {
                let mid = lo + (hi - lo) / 2;
                match self
                    .window(&symbol, unit, (mid, to), session_template)
                    .await?
                {
                    Some(answer) => {
                        hi = mid;
                        found = Some(answer);
                    }
                    None => lo = mid,
                }
            }
            if let Some((request, page)) = found {
                raw.request.push(request);
                raw.pages.push(page);
            }
        }
        Ok(raw)
    }
}

impl HistoricalData for TsBars {
    fn get_bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>> {
        let item = item.clone();
        Box::pin(async move {
            self.bars(&item, timeframe, (start, end), EquitySession::Regular)
                .await
        })
    }

    /// The vendor's default template is the regular session; the extended one
    /// is cut from `USEQ24Hour`, which carries 04:00–20:00 ET and no overnight
    /// (measured).
    fn get_bars_session(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
        session: EquitySession,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>> {
        let item = item.clone();
        Box::pin(async move {
            served(timeframe, adjustment, session)?;
            self.bars(&item, timeframe, (start, end), session).await
        })
    }

    /// [`Self::get_bars_session`] as the vendor sent it.
    fn get_bars_session_raw(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
        session: EquitySession,
    ) -> Option<RawBars<'_>> {
        let item = item.clone();
        Some(Box::pin(async move {
            served(timeframe, adjustment, session)?;
            self.raw_at(
                &item,
                timeframe,
                (start, end),
                session,
                chrono::DateTime::<chrono::Utc>::from(taji_plugin::clock::system_now()).timestamp(),
            )
            .await
        }))
    }

    fn reach_share(&self, _item: &Subject) -> usize {
        crate::ratelimit::REACH_SHARE
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::Duration;

    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

    fn it(text: &str) -> Subject {
        text.parse().expect("an item")
    }

    fn d(v: f64) -> rust_decimal::Decimal {
        taji_plugin::vendor::types::px::from_f64(v).unwrap()
    }

    /// A bar's text reads exactly, past f64's 15 digits; a fractional share
    /// is refused naming the vendor, a coin's kept.
    #[test]
    fn a_bar_reads_exactly_and_a_share_is_whole() {
        let bar = |volume: &str| {
            let raw = serde_json::json!({
                "TimeStamp": "2026-08-03T13:31:00Z", "Open": "1234.56789012345678",
                "High": "1234.56789012345678", "Low": "0.1", "Close": "0.3",
                "TotalVolume": volume, "BarStatus": "Closed", "IsEndOfHistory": false,
            });
            bars::Bar::from_json(&raw, BarUnit::one_minute()).unwrap()
        };
        let read = ohlcv(&bar("100"), false).unwrap();
        assert_eq!(read.open.to_string(), "1234.56789012345678");
        assert_eq!(read.close.to_string(), "0.3");
        assert_eq!(ohlcv(&bar("10.5"), false).unwrap().volume, d(10.0));
        assert_eq!(ohlcv(&bar("0.25"), true).unwrap().volume, d(0.25));
    }

    /// The minute bar of `bars::tests::wire_bar` read as each class's
    /// history: `Bar` is one schema for every class (api.tradestation.com/docs/specification,
    /// fetched 2026-12-04).
    #[test]
    fn a_history_bar_fills_what_facts_declares() {
        use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass};
        let bar = bars::Bar::from_json(&bars::tests::wire_bar(), BarUnit::one_minute()).unwrap();
        for class in [
            InstrumentClass::Equity,
            InstrumentClass::Future,
            InstrumentClass::Index,
            InstrumentClass::Option,
            InstrumentClass::Crypto,
            InstrumentClass::Forex,
            InstrumentClass::FutureOption,
        ] {
            let row = ohlcv(&bar, class == InstrumentClass::Crypto).unwrap();
            crate::source::tests::holds(class, DataProduct::Bars, &[row]);
        }
    }

    fn et(day: i8, hour: i8, minute: i8) -> i64 {
        jiff::civil::date(2026, 10, day)
            .at(hour, minute, 0, 0)
            .in_tz("America/New_York")
            .unwrap()
            .timestamp()
            .as_second()
    }

    /// A bar stamped short at a session end gets its own slot, not the one
    /// before it: crypto and forex at the 17:00 ET roll (21:59Z), a SPY
    /// option's last 30m at 16:15 ET (`ts-final`, 2026-11-02).
    #[test]
    fn a_short_stamped_session_end_bar_keeps_its_own_slot() {
        let page = |stamps: &[&str]| {
            let bars: Vec<_> = stamps
                .iter()
                .map(|t| {
                    serde_json::json!({
                        "TimeStamp": t, "Open": "1", "High": "2", "Low": "1", "Close": "2",
                        "TotalVolume": "10", "BarStatus": "Closed", "IsEndOfHistory": false,
                    })
                })
                .collect();
            Bytes::from(serde_json::json!({"Bars": bars}).to_string())
        };
        let utc = |h: i64, m: i64| 1_793_577_600 + h * 3600 + m * 60; // 2026-11-02T00:00Z
        let read = |item: &str, tf, stamps: &[&str], span: (i64, i64)| {
            let rows = parse_bars(
                BARS_FORMAT,
                &[page(stamps)],
                &it(item),
                tf,
                EquitySession::Regular,
                span,
            )
            .unwrap();
            rows.iter().map(|b| b.time).collect::<Vec<_>>()
        };
        let day = (utc(0, 0), utc(24, 0));
        assert_eq!(
            read(
                "crypto:BTC/USD",
                Timeframe::FiveMinute,
                &[
                    "2026-11-02T21:55:00Z",
                    "2026-11-02T21:59:00Z",
                    "2026-11-02T22:05:00Z"
                ],
                day
            ),
            [utc(21, 50), utc(21, 55), utc(22, 0)]
        );
        assert_eq!(
            read(
                "forex:EUR/USD",
                Timeframe::ThirtyMinute,
                &["2026-11-02T21:30:00Z", "2026-11-02T21:59:00Z"],
                day
            ),
            [utc(21, 0), utc(21, 30)]
        );
        assert_eq!(
            read(
                "option:SPY 261113C735",
                Timeframe::ThirtyMinute,
                &["2026-11-02T21:00:00Z", "2026-11-02T21:15:00Z"],
                day
            ),
            [utc(20, 30), utc(21, 0)]
        );
    }

    /// The vendor's close stamp reads back as its session's bar start: the
    /// regular equity session's cut-short last bar included, a half day's one
    /// 4h bar, the extended session from 04:00 and a Globex session across
    /// midnight.
    #[test]
    fn a_close_stamp_is_read_as_its_grid_start() {
        let (one, four) = (Timeframe::OneHour, Timeframe::FourHour);
        let regular = Grid::Regular;
        assert_eq!(regular.start(et(29, 10, 30), one), Some(et(29, 9, 30)));
        assert_eq!(regular.start(et(29, 16, 0), one), Some(et(29, 15, 30)));
        assert_eq!(regular.start(et(29, 13, 30), four), Some(et(29, 9, 30)));
        assert_eq!(regular.start(et(29, 16, 0), four), Some(et(29, 13, 30)));
        // 2026-11-27, the day after Thanksgiving, closes at 13:00.
        let half = jiff::civil::date(2026, 11, 27)
            .at(13, 0, 0, 0)
            .in_tz("America/New_York")
            .unwrap()
            .timestamp()
            .as_second();
        assert_eq!(regular.start(half, four), Some(half - 3 * 3600 - 1800));
        // A Sunday has no session.
        assert_eq!(regular.start(et(25, 12, 0), one), None);

        // The extended session counts from 04:00: no 09:30 break, the 4h bar
        // closing at 20:00 starts 16:00, a half day's (17:00 close) too.
        let extended = Grid::Extended;
        assert_eq!(extended.start(et(29, 10, 0), one), Some(et(29, 9, 0)));
        assert_eq!(extended.start(et(29, 10, 30), one), Some(et(29, 10, 0)));
        assert_eq!(extended.start(et(29, 8, 0), four), Some(et(29, 4, 0)));
        assert_eq!(extended.start(et(29, 20, 0), four), Some(et(29, 16, 0)));
        let half_day = |h| {
            jiff::civil::date(2026, 11, 27)
                .at(h, 0, 0, 0)
                .in_tz("America/New_York")
                .unwrap()
                .timestamp()
                .as_second()
        };
        assert_eq!(extended.start(half_day(17), four), Some(half_day(16)));
        assert_eq!(extended.start(et(25, 12, 0), one), None);

        let globex = Grid::Globex;
        assert_eq!(globex.start(et(29, 19, 0), one), Some(et(29, 18, 0)));
        assert_eq!(globex.start(et(30, 2, 0), four), Some(et(29, 22, 0)));
        assert_eq!(globex.start(et(30, 17, 0), four), Some(et(30, 14, 0)));
    }

    /// An hour tier is asked of the sessions whose grid is Taji's and refused
    /// for every other.
    #[test]
    fn an_hour_tier_is_asked_only_where_the_grid_is_taji_s() {
        use InstrumentClass::{Crypto, Equity, Future};
        assert_eq!(
            hour_session(Some(Equity), None).unwrap(),
            (Some(SessionTemplate::Default), Grid::Regular)
        );
        assert_eq!(
            hour_session(Some(Future), None).unwrap(),
            (None, Grid::Globex)
        );
        assert_eq!(
            hour_session(Some(Equity), Some(SessionTemplate::Useq24Hour)).unwrap(),
            (Some(SessionTemplate::Useq24Hour), Grid::Extended)
        );
        assert!(hour_session(Some(Equity), Some(SessionTemplate::UseqPre)).is_err());
        assert!(hour_session(Some(Crypto), None).is_err());
        assert!(hour_session(Some(Future), Some(SessionTemplate::Useq24Hour)).is_err());
    }

    /// An option's extended session is asked of `USOptPreAndPost`, an
    /// equity's of `USEQ24Hour`; the regular session of either sends none.
    #[test]
    fn the_extended_template_is_the_class_s_own() {
        let template = |item, session| shape(&it(item), Timeframe::OneMinute, session).unwrap().1;
        let option = "option:SPY261203C00739000";
        assert_eq!(
            template(option, EquitySession::Extended),
            Some(SessionTemplate::UsOptPreAndPost)
        );
        assert_eq!(template(option, EquitySession::Regular), None);
        assert_eq!(
            template("equity:AAPL", EquitySession::Extended),
            Some(SessionTemplate::Useq24Hour)
        );
        assert_eq!(template("equity:AAPL", EquitySession::Regular), None);
    }

    /// Answers each window with a closed bar at its first and last archive
    /// minute, so a seam two windows share would come back twice if the drop
    /// of the inclusive end were lost. Records the bounds it was asked.
    #[derive(Clone)]
    struct Seams(Arc<Mutex<Vec<(String, String)>>>);

    impl Respond for Seams {
        fn respond(&self, request: &Request) -> ResponseTemplate {
            let param = |key: &str| {
                request
                    .url
                    .query_pairs()
                    .find(|(k, _)| k == key)
                    .map(|(_, v)| v.into_owned())
                    .unwrap_or_default()
            };
            let (first, last) = (param("firstdate"), param("lastdate"));
            self.0.lock().unwrap().push((first.clone(), last.clone()));
            let first: DateTime<Utc> = first.parse().unwrap();
            // Close-stamped on the wire: the first archive minute closes a
            // minute after the exclusive `firstdate`.
            let bar = |close: DateTime<Utc>| {
                serde_json::json!({
                    "High":"2","Low":"1","Open":"1","Close":"2",
                    "TimeStamp": stamp_param(close),"TotalVolume":"5","DownTicks":1,
                    "DownVolume":2,"OpenInterest":"0","IsRealtime":false,
                    "IsEndOfHistory":false,"TotalTicks":2,"UnchangedTicks":0,
                    "UnchangedVolume":0,"UpTicks":1,"UpVolume":3,
                    "Epoch": close.timestamp_millis(),"BarStatus":"Closed"
                })
            };
            let bars = vec![
                bar(first + chrono::Duration::minutes(1)),
                bar(last.parse().unwrap()),
            ];
            ResponseTemplate::new(200).set_body_json(serde_json::json!({ "Bars": bars }))
        }
    }

    fn stamp_param(t: DateTime<Utc>) -> String {
        crate::stamp::fmt_param(t)
    }

    fn utc(y: i32, m: u32, d: u32) -> i64 {
        Utc.with_ymd_and_hms(y, m, d, 0, 0, 0).unwrap().timestamp()
    }

    /// A 1m window over four calendar months is four vendor requests, one per
    /// month, each ending on a UTC month end, answered in order with no seam
    /// twice and the rows trimmed to the asked span.
    #[tokio::test]
    async fn a_minute_window_is_one_request_per_calendar_month() {
        let server = MockServer::start().await;
        let seams = Seams(Arc::default());
        Mock::given(method("GET"))
            .and(path("/v3/marketdata/barcharts/NQU26"))
            .respond_with(seams.clone())
            .mount(&server)
            .await;
        let mut tokens = TokenStore::new(crate::test_login("tok"), reqwest::Client::new());
        tokens.seed_for_test(Duration::from_secs(1200));
        let bars =
            TsBars::new("test", tokens, Arc::new(RateLimits::new())).with_test_base(server.uri());

        let (start, end) = (utc(2026, 6, 15), utc(2026, 9, 10));
        let rows = bars
            .get_bars(&it("future:NQU26"), Timeframe::OneMinute, start, end)
            .await
            .unwrap();

        let months = [
            (start, utc(2026, 7, 1)),
            (utc(2026, 7, 1), utc(2026, 8, 1)),
            (utc(2026, 8, 1), utc(2026, 9, 1)),
            (utc(2026, 9, 1), utc(2026, 10, 1)),
        ];
        let asked = seams.0.lock().unwrap().clone();
        let expected: Vec<(String, String)> = months
            .iter()
            .map(|(from, to)| {
                (
                    stamp_param(DateTime::from_timestamp(*from, 0).unwrap()),
                    stamp_param(DateTime::from_timestamp(to + 60, 0).unwrap()),
                )
            })
            .collect();
        assert_eq!(asked, expected);
        let times: Vec<i64> = rows.iter().map(|bar| bar.time).collect();
        assert_eq!(
            times,
            [start, utc(2026, 7, 1), utc(2026, 8, 1), utc(2026, 9, 1)]
        );
        assert!(times.iter().all(|t| (start..end).contains(t)));
    }

    /// A raw read is a window's bytes and request each, in order, with the
    /// token nowhere in them, and parses back to the very bars a live read
    /// answers.
    #[tokio::test]
    async fn a_raw_read_keeps_each_windows_bytes_and_parses_to_the_live_bars() {
        const TOKEN: &str = "SECRETTOKEN123";
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v3/marketdata/barcharts/NQU26"))
            .respond_with(Seams(Arc::default()))
            .mount(&server)
            .await;
        let mut tokens = TokenStore::new(crate::test_login(TOKEN), reqwest::Client::new());
        tokens.seed_for_test(Duration::from_secs(1200));
        let bars = TsBars::new("raw-test", tokens, Arc::new(RateLimits::new()))
            .with_test_base(server.uri());
        let item = it("future:NQU26");
        let (start, end) = (utc(2026, 6, 15), utc(2026, 8, 10));
        let (adjustment, session) = (Adjustment::SplitSpinoff, EquitySession::Regular);

        let raw = bars
            .get_bars_session_raw(&item, Timeframe::OneMinute, start, end, adjustment, session)
            .expect("offered")
            .await
            .unwrap();
        assert_eq!(raw.format, BARS_FORMAT);
        assert_eq!(raw.pages.len(), 3);
        assert_eq!(raw.request.len(), 3);
        for (page, request) in raw.pages.iter().zip(&raw.request) {
            let body: serde_json::Value = serde_json::from_slice(page).unwrap();
            assert_eq!(body["Bars"].as_array().map(Vec::len), Some(2));
            assert_eq!(request["method"], "GET");
            assert!(request["url"].as_str().unwrap().ends_with("/NQU26"));
            assert_eq!(request["params"]["unit"], "Minute");
            assert_eq!(request["params"]["interval"], "1");
        }
        assert_eq!(
            raw.request[0]["params"]["firstdate"],
            "2026-06-15T00:00:00Z"
        );
        let text = raw
            .request
            .iter()
            .map(ToString::to_string)
            .collect::<String>();
        assert!(!text.contains(TOKEN) && !text.to_lowercase().contains("bearer"));

        let span = (start, end);
        let read = parse_bars(
            raw.format,
            &raw.pages,
            &item,
            Timeframe::OneMinute,
            session,
            span,
        )
        .unwrap();
        let joined = Bytes::from(raw.pages.concat());
        let again = parse_bars(
            raw.format,
            &[joined],
            &item,
            Timeframe::OneMinute,
            session,
            span,
        )
        .unwrap();
        let live = bars
            .get_bars(&item, Timeframe::OneMinute, start, end)
            .await
            .unwrap();
        assert_eq!(read.len(), 3);
        assert_eq!(format!("{read:?}"), format!("{live:?}"));
        assert_eq!(format!("{again:?}"), format!("{live:?}"), "back to back");
        assert!(
            parse_bars(
                "alpaca.bars.v1",
                &raw.pages,
                &item,
                Timeframe::OneMinute,
                session,
                span
            )
            .is_err()
        );
        assert!(
            bars.get_bars_session_raw(
                &item,
                Timeframe::OneMinute,
                start,
                end,
                adjustment,
                EquitySession::H24
            )
            .expect("offered")
            .await
            .is_err()
        );
    }

    /// A query's `interval`, `unit`, `firstdate` and `lastdate`.
    type Query = (String, String, String, String);

    /// Answers each request with one closed bar of the asked width, closing a
    /// width after the exclusive `firstdate`; records the query.
    #[derive(Clone)]
    struct Native(Arc<Mutex<Vec<Query>>>);

    impl Respond for Native {
        fn respond(&self, request: &Request) -> ResponseTemplate {
            let param = |key: &str| {
                request
                    .url
                    .query_pairs()
                    .find(|(k, _)| k == key)
                    .map(|(_, v)| v.into_owned())
                    .unwrap_or_default()
            };
            self.0.lock().unwrap().push((
                param("interval"),
                param("unit"),
                param("firstdate"),
                param("lastdate"),
            ));
            let width: i64 = param("interval").parse().unwrap();
            let first: DateTime<Utc> = param("firstdate").parse().unwrap();
            let close = first + chrono::Duration::minutes(width);
            let bar = serde_json::json!({
                "High":"2","Low":"1","Open":"1","Close":"2",
                "TimeStamp": stamp_param(close),"TotalVolume":"5","DownTicks":1,
                "DownVolume":2,"OpenInterest":"0","IsRealtime":false,
                "IsEndOfHistory":false,"TotalTicks":2,"UnchangedTicks":0,
                "UnchangedVolume":0,"UpTicks":1,"UpVolume":3,
                "Epoch": close.timestamp_millis(),"BarStatus":"Closed"
            });
            ResponseTemplate::new(200).set_body_json(serde_json::json!({ "Bars": [bar] }))
        }
    }

    /// 5m and 30m go to the vendor at their own interval, a month a request
    /// like 1m, `lastdate` a bar past the month end, and the close-stamped bar
    /// comes back at its open.
    #[tokio::test]
    async fn five_and_thirty_minute_asks_send_their_own_interval_by_month() {
        for (timeframe, width) in [(Timeframe::FiveMinute, 5), (Timeframe::ThirtyMinute, 30)] {
            let server = MockServer::start().await;
            let native = Native(Arc::default());
            Mock::given(method("GET"))
                .and(path("/v3/marketdata/barcharts/SPY"))
                .respond_with(native.clone())
                .mount(&server)
                .await;
            let mut tokens = TokenStore::new(crate::test_login("tok"), reqwest::Client::new());
            tokens.seed_for_test(Duration::from_secs(1200));
            let bars = TsBars::new("native-test", tokens, Arc::new(RateLimits::new()))
                .with_test_base(server.uri());

            let (start, end) = (utc(2026, 8, 10), utc(2026, 9, 10));
            let rows = bars
                .get_bars(&it("equity:SPY"), timeframe, start, end)
                .await
                .unwrap();

            let at = |t: i64| stamp_param(DateTime::from_timestamp(t, 0).unwrap());
            let asked = native.0.lock().unwrap().clone();
            let interval = width.to_string();
            let month = |from: i64, to: i64| {
                (
                    interval.clone(),
                    "Minute".to_string(),
                    at(from),
                    at(to + width * 60),
                )
            };
            assert_eq!(
                asked,
                [
                    month(start, utc(2026, 9, 1)),
                    month(utc(2026, 9, 1), utc(2026, 10, 1))
                ],
                "{timeframe:?}"
            );
            let times: Vec<i64> = rows.iter().map(|bar| bar.time).collect();
            assert_eq!(times, [start, utc(2026, 9, 1)], "{timeframe:?}");
        }
    }

    /// 404s any request spanning three days or less, standing in for a window
    /// with no session, else answers as [`Seams`] does.
    #[derive(Clone)]
    struct WholeMonths(Seams);

    impl Respond for WholeMonths {
        fn respond(&self, request: &Request) -> ResponseTemplate {
            let param = |key: &str| -> DateTime<Utc> {
                request
                    .url
                    .query_pairs()
                    .find(|(k, _)| k == key)
                    .map(|(_, v)| v.parse().unwrap())
                    .unwrap()
            };
            if (param("lastdate") - param("firstdate")).num_days() <= 3 {
                return ResponseTemplate::new(404).set_body_json(
                    serde_json::json!({ "Error": "NotFound", "Message": "No data" }),
                );
            }
            self.0.respond(request)
        }
    }

    /// An ask ending the day after a holiday still ends its windows on month
    /// ends, and the answer is cut to the span asked.
    #[tokio::test]
    async fn a_minute_ask_ending_on_a_holiday_reads_whole_months() {
        let server = MockServer::start().await;
        let seams = Seams(Arc::default());
        Mock::given(method("GET"))
            .and(path("/v3/marketdata/barcharts/SPY"))
            .respond_with(WholeMonths(seams.clone()))
            .mount(&server)
            .await;
        let mut tokens = TokenStore::new(crate::test_login("tok"), reqwest::Client::new());
        tokens.seed_for_test(Duration::from_secs(1200));
        let bars = TsBars::new("holiday-test", tokens, Arc::new(RateLimits::new()))
            .with_test_base(server.uri());

        let (start, end) = (utc(2007, 11, 15), utc(2008, 1, 2));
        let rows = bars
            .get_bars(&it("equity:SPY"), Timeframe::OneMinute, start, end)
            .await
            .expect("whole months answer");

        let months = [
            (start, utc(2007, 12, 1)),
            (utc(2007, 12, 1), utc(2008, 1, 1)),
            (utc(2008, 1, 1), utc(2008, 2, 1)),
        ];
        let expected: Vec<(String, String)> = months
            .iter()
            .map(|(from, to)| {
                (
                    stamp_param(DateTime::from_timestamp(*from, 0).unwrap()),
                    stamp_param(DateTime::from_timestamp(to + 60, 0).unwrap()),
                )
            })
            .collect();
        assert_eq!(*seams.0.lock().unwrap(), expected);
        let times: Vec<i64> = rows.iter().map(|bar| bar.time).collect();
        assert_eq!(times, [start, utc(2007, 12, 1), utc(2008, 1, 1)]);
    }

    /// The current month, cut at now, that has no session yet is an empty
    /// window after an answered month, not a missing one; its 404 adds no bars
    /// and keeps the boundary bar the earlier window returned.
    #[tokio::test]
    async fn a_later_windows_404_keeps_the_boundary_bar_the_earlier_one_returned() {
        let server = MockServer::start().await;
        let seams = Seams(Arc::default());
        Mock::given(method("GET"))
            .and(path("/v3/marketdata/barcharts/SPY"))
            .respond_with(WholeMonths(seams.clone()))
            .mount(&server)
            .await;
        let mut tokens = TokenStore::new(crate::test_login("tok"), reqwest::Client::new());
        tokens.seed_for_test(Duration::from_secs(1200));
        let bars = TsBars::new("now-test", tokens, Arc::new(RateLimits::new()))
            .with_test_base(server.uri());

        let (start, end) = (utc(2026, 10, 15), utc(2026, 11, 2));
        let rows = bars
            .bars_at(
                &it("equity:SPY"),
                Timeframe::OneMinute,
                (start, end),
                EquitySession::Regular,
                end,
            )
            .await
            .expect("the answered month stands");
        let times: Vec<i64> = rows.iter().map(|bar| bar.time).collect();
        // The first window's inclusive-end bar stands: no later window holds it again.
        assert_eq!(times, [start, utc(2026, 11, 1)]);
    }

    /// 404s a window that starts before `listed`, as the vendor does for a
    /// contract's span before its listing (`AAPL 261218C330` on SIM,
    /// 2026-09-29), else answers as [`Seams`] does.
    #[derive(Clone)]
    struct Listed(Seams, i64);

    impl Respond for Listed {
        fn respond(&self, request: &Request) -> ResponseTemplate {
            let first: DateTime<Utc> = request
                .url
                .query_pairs()
                .find(|(k, _)| k == "firstdate")
                .map(|(_, v)| v.parse().unwrap())
                .unwrap();
            if first.timestamp() < self.1 {
                return ResponseTemplate::new(404).set_body_json(
                    serde_json::json!({ "Error": "NotFound", "Message": "No data" }),
                );
            }
            self.0.respond(request)
        }
    }

    /// A 404 on the span before a contract listed clamps the history to the
    /// span that exists, within a day; a symbol that 404s everywhere has no
    /// bars, and a 5xx is a refusal.
    #[tokio::test]
    async fn a_span_before_the_listing_clamps_to_what_exists() {
        let server = MockServer::start().await;
        let listed = utc(2026, 9, 20);
        Mock::given(method("GET"))
            .and(path("/v3/marketdata/barcharts/NQZ26"))
            .respond_with(Listed(Seams(Arc::default()), listed))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v3/marketdata/barcharts/NQH27"))
            .respond_with(Listed(Seams(Arc::default()), i64::MAX))
            .mount(&server)
            .await;
        let mut tokens = TokenStore::new(crate::test_login("tok"), reqwest::Client::new());
        tokens.seed_for_test(Duration::from_secs(1200));
        let bars = TsBars::new("listed-test", tokens, Arc::new(RateLimits::new()))
            .with_test_base(server.uri());
        let (start, end) = (utc(2026, 8, 15), utc(2026, 9, 29));

        let rows = bars
            .get_bars(&it("future:NQZ26"), Timeframe::OneMinute, start, end)
            .await
            .expect("the listed span");
        let first = rows.first().expect("bars after the listing").time;
        assert!(
            (listed..listed + 86_400).contains(&first),
            "first bar {first}, listed {listed}"
        );

        let none = bars
            .get_bars(&it("future:NQH27"), Timeframe::OneMinute, start, end)
            .await
            .expect("never traded is no bars");
        assert!(none.is_empty(), "{none:?}");

        Mock::given(method("GET"))
            .and(path("/v3/marketdata/barcharts/NQM27"))
            .respond_with(ResponseTemplate::new(503))
            .mount(&server)
            .await;
        let refused = bars
            .get_bars(&it("future:NQM27"), Timeframe::OneMinute, start, end)
            .await
            .expect_err("a 5xx is no answer");
        assert!(refused.to_string().contains("503"), "{refused}");
    }

    /// Records each request's query and answers no bars.
    #[derive(Clone)]
    struct Queries(Arc<Mutex<Vec<String>>>);

    impl Respond for Queries {
        fn respond(&self, request: &Request) -> ResponseTemplate {
            self.0
                .lock()
                .unwrap()
                .push(request.url.query().unwrap_or_default().to_string());
            ResponseTemplate::new(200).set_body_json(serde_json::json!({ "Bars": [] }))
        }
    }

    /// Extended asks the vendor's pre-and-post template; regular sends the
    /// request it always did, with no template at all.
    #[tokio::test]
    async fn extended_asks_the_pre_and_post_template_and_regular_asks_none() {
        let server = MockServer::start().await;
        let queries = Queries(Arc::default());
        Mock::given(method("GET"))
            .and(path("/v3/marketdata/barcharts/AAPL"))
            .respond_with(queries.clone())
            .mount(&server)
            .await;
        let mut tokens = TokenStore::new(crate::test_login("tok"), reqwest::Client::new());
        tokens.seed_for_test(Duration::from_secs(1200));
        let bars = TsBars::new("session-test", tokens, Arc::new(RateLimits::new()))
            .with_test_base(server.uri());
        let (start, end) = (utc(2026, 9, 1), utc(2026, 9, 2));
        let adjustment = Adjustment::SplitSpinoff;
        for session in [EquitySession::Regular, EquitySession::Extended] {
            bars.get_bars_session(
                &it("equity:AAPL"),
                Timeframe::OneMinute,
                start,
                end,
                adjustment,
                session,
            )
            .await
            .unwrap();
        }
        bars.get_bars(&it("equity:AAPL"), Timeframe::OneMinute, start, end)
            .await
            .unwrap();
        assert!(
            bars.get_bars_session(
                &it("equity:AAPL"),
                Timeframe::OneMinute,
                start,
                end,
                adjustment,
                EquitySession::H24
            )
            .await
            .is_err()
        );
        let asked = queries.0.lock().unwrap().clone();
        assert_eq!(
            asked[0],
            "interval=1&unit=Minute&firstdate=2026-09-01T00:00:00Z&lastdate=2026-10-01T00:01:00Z"
        );
        assert_eq!(asked[2], asked[0]);
        assert_eq!(asked[1], format!("{}&sessiontemplate=USEQ24Hour", asked[0]));
    }

    /// A crypto pair is asked as TradeStation spells it, `BTCUSD`.
    #[tokio::test]
    async fn a_crypto_pair_is_asked_without_its_slash() {
        let server = MockServer::start().await;
        let queries = Queries(Arc::default());
        Mock::given(method("GET"))
            .and(path("/v3/marketdata/barcharts/BTCUSD"))
            .respond_with(queries.clone())
            .mount(&server)
            .await;
        let mut tokens = TokenStore::new(crate::test_login("tok"), reqwest::Client::new());
        tokens.seed_for_test(Duration::from_secs(1200));
        let bars = TsBars::new("crypto-test", tokens, Arc::new(RateLimits::new()))
            .with_test_base(server.uri());
        bars.get_bars(
            &it("crypto:BTC/USD"),
            Timeframe::OneMinute,
            utc(2026, 9, 1),
            utc(2026, 9, 2),
        )
        .await
        .unwrap();
        assert_eq!(queries.0.lock().unwrap().len(), 1);
    }

    #[test]
    fn forex_and_future_option_daily_pick_their_stamp_arms() {
        let unit = |class| bar_unit(Timeframe::Daily, Some(class)).unwrap().unit;
        assert_eq!(unit(InstrumentClass::Forex), Unit::CryptoDaily);
        assert_eq!(unit(InstrumentClass::FutureOption), Unit::FuturesDaily);
    }

    #[test]
    fn an_occ_contract_is_asked_in_tradestations_spelling() {
        assert_eq!(
            spelled(&it("option:SPY260925C00770000")).unwrap(),
            "SPY%20260925C770"
        );
        assert_eq!(spelled(&it("index:$SPX")).unwrap(), "$SPX.X");
        assert_eq!(spelled(&it("index:$SPX.X")).unwrap(), "$SPX.X");
        assert_eq!(spelled(&it("equity:AAPL")).unwrap(), "AAPL");
    }

    /// The one decision in this file that could be silently wrong: a timeframe
    /// mapped to the wrong unit returns bars that look fine and are not the
    /// ones asked for.
    #[test]
    fn only_six_words_map_and_every_other_word_refuses() {
        assert_eq!(
            bar_unit(Timeframe::OneMinute, Some(InstrumentClass::Future)).unwrap(),
            BarUnit::one_minute()
        );
        let daily = bar_unit(Timeframe::Daily, Some(InstrumentClass::Equity)).unwrap();
        assert_eq!(daily.unit, Unit::Daily);
        assert_eq!(daily.interval, 1);
        let future = bar_unit(Timeframe::Daily, Some(InstrumentClass::Future)).unwrap();
        assert_eq!(future.unit, Unit::FuturesDaily);
        for (tf, width) in [
            (Timeframe::FiveMinute, 5),
            (Timeframe::ThirtyMinute, 30),
            (Timeframe::OneHour, 60),
            (Timeframe::FourHour, 240),
        ] {
            let unit = bar_unit(tf, Some(InstrumentClass::Equity)).unwrap();
            assert_eq!((unit.interval, unit.unit), (width, Unit::Minute));
        }
        for tf in [
            Timeframe::FifteenMinute,
            Timeframe::Weekly,
            Timeframe::Monthly,
            Timeframe::Yearly,
        ] {
            assert!(
                matches!(
                    bar_unit(tf, Some(InstrumentClass::Equity)),
                    Err(BrokerageError::Unsupported(_))
                ),
                "{tf:?} must refuse rather than answer with a near neighbour"
            );
        }
    }
}
