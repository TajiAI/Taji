//! Bars: every class's days off `/stable/historical-price-eod/…`, each at its
//! date's UTC midnight, and an equity's and an index's regular minutes off
//! `/stable/historical-chart/…`, whose stamps are New York's clock.

use bytes::Bytes;
use jiff::civil::Date;
use serde_json::Value;
use taji_plugin::vendor::brokerage::reference::new_york;
use taji_plugin::vendor::brokerage::traits::{HistoricalData, Raw, RawBars};
use taji_plugin::vendor::brokerage::{
    BrokerageError, EquitySession, InstrumentClass, Subject, unserved_session,
};
use taji_plugin::vendor::read::trade_session;
use taji_plugin::vendor::types::{Adjustment, OHLCV, Timeframe, px};

use crate::{Client, FmpError, ID, spell};

/// [`Raw::format`] of a bars answer: one answer per page, the latest first.
pub const BARS_FORMAT: &str = "fmp.bars.v1";

/// The most rows a daily answer holds; FMP cuts it there with no marker.
const PAGE: usize = 5_000;

const DAY: i64 = 86_400;

/// The daily route every class shares, the one whose refusal speaks for all its
/// bars.
const FULL: &str = "/stable/historical-price-eod/full";

/// The zone a daily row's date is kept in.
const UTC: &str = "UTC";

/// The zone an equity's and an index's minutes are stamped and asked in.
const NEW_YORK: &str = "America/New_York";

/// The route of `class`'s bars and what it takes beside the symbol and dates;
/// `None` where FMP serves none or their clock is unmeasured. Only an equity
/// has a price basis.
fn route(
    class: InstrumentClass,
    timeframe: Timeframe,
    adjustment: Adjustment,
) -> Option<(&'static str, Option<(&'static str, String)>)> {
    let basis = match class {
        InstrumentClass::Equity => adjustment,
        _ => Adjustment::SplitSpinoff,
    };
    if timeframe == Timeframe::Daily {
        let route = match basis {
            Adjustment::SplitSpinoff => FULL,
            Adjustment::Raw => "/stable/historical-price-eod/non-split-adjusted",
            Adjustment::SplitDividendSpinoff => "/stable/historical-price-eod/dividend-adjusted",
            Adjustment::Split => return None,
        };
        return Some((route, None));
    }
    if !matches!(class, InstrumentClass::Equity | InstrumentClass::Index) {
        return None;
    }
    let route = match timeframe {
        Timeframe::OneMinute => "/stable/historical-chart/1min",
        Timeframe::FiveMinute => "/stable/historical-chart/5min",
        Timeframe::FifteenMinute => "/stable/historical-chart/15min",
        Timeframe::ThirtyMinute => "/stable/historical-chart/30min",
        _ => return None,
    };
    match basis {
        Adjustment::SplitSpinoff => Some((route, None)),
        Adjustment::Raw => Some((route, Some(("nonadjusted", "true".into())))),
        Adjustment::Split | Adjustment::SplitDividendSpinoff => None,
    }
}

impl Client {
    /// `item`'s bars inside `[from, to)` (Unix seconds) as FMP sent them, the
    /// latest page first. A daily page of [`PAGE`] rows is followed by one
    /// ending the day before its oldest; an intraday page, whose cap is
    /// unmeasured, by one ending on its oldest day, which the cap may have cut,
    /// or the day before a page of one day alone, until one reaches the first
    /// regular minute asked or is empty.
    ///
    /// # Errors
    /// `Unsupported`, unsent, for bars FMP does not serve, and for a route but
    /// [`FULL`] the plan lacks, in FMP's words;
    /// `RateLimitedPart` where a later page is rate limited; else
    /// [`FmpError`]'s.
    pub async fn bars_raw(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        (from, to): (i64, i64),
        adjustment: Adjustment,
    ) -> Result<Raw, BrokerageError> {
        let (symbol, (route, basis)) = spell(item)
            .zip((item.class()).and_then(|class| route(class, timeframe, adjustment)))
            .ok_or_else(|| {
                BrokerageError::Unsupported(format!(
                    "fmp serves no {timeframe} {adjustment:?} bars of {item}"
                ))
            })?;
        let mut raw = Raw {
            format: BARS_FORMAT,
            request: Vec::new(),
            pages: Vec::new(),
        };
        let intraday = timeframe.is_intraday();
        let (zone, start) = if intraday {
            (NEW_YORK, first_minute(item, from))
        } else {
            (UTC, from + DAY - 1)
        };
        let first = date(start, zone)?;
        let mut last = date(to - 1, zone)?;
        while first <= last {
            let mut query = vec![
                ("symbol", symbol.clone()),
                ("from", first.to_string()),
                ("to", last.to_string()),
            ];
            query.extend(basis.clone());
            let (body, rows) = match self.get(route, &query).await {
                Ok(page) => page,
                Err(FmpError::RateLimited { retry_after_s }) if !raw.pages.is_empty() => {
                    let from = (last.tomorrow())
                        .and_then(|day| day.in_tz(zone))
                        .map_err(undated)?
                        .timestamp()
                        .as_second();
                    return Err(BrokerageError::RateLimitedPart {
                        retry_after_ms: retry_after_s.saturating_mul(1000),
                        bars: parse_bars(raw.format, &raw.pages, item, timeframe, (from, to))
                            .map_err(BrokerageError::Provider)?,
                        from,
                    });
                }
                // `PlanRefused` would end the class's every bar, its days too.
                Err(e @ FmpError::PlanRefused(_)) if route != FULL => {
                    return Err(BrokerageError::Unsupported(e.to_string()));
                }
                Err(e) => return Err(e.into()),
            };
            let params: serde_json::Map<String, Value> = (query.into_iter())
                .map(|(name, value)| (name.to_string(), value.into()))
                .collect();
            raw.request.push(serde_json::json!({
                "method": "GET", "url": format!("{}{route}", self.base), "params": params,
            }));
            raw.pages.push(Bytes::from(body));
            let oldest = rows.iter().filter_map(time).min();
            if intraday {
                let Some(oldest) = oldest.filter(|oldest| *oldest > start) else {
                    break;
                };
                let day = date(oldest, zone)?;
                last = if day < last {
                    day
                } else {
                    last.yesterday().map_err(undated)?
                };
            } else {
                if rows.len() < PAGE {
                    break;
                }
                let oldest =
                    oldest.ok_or_else(|| FmpError::Decode(format!("{route}: no row is dated")))?;
                last = (last.min(date(oldest, zone)?))
                    .yesterday()
                    .map_err(undated)?;
            }
        }
        Ok(raw)
    }
}

type BoxFut<'a, T> = std::pin::Pin<Box<dyn Future<Output = Result<T, BrokerageError>> + Send + 'a>>;

impl HistoricalData for Client {
    fn get_bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
    ) -> BoxFut<'_, Vec<OHLCV>> {
        self.get_bars_adjusted(item, timeframe, start, end, Adjustment::SplitSpinoff)
    }

    fn get_bars_adjusted(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
    ) -> BoxFut<'_, Vec<OHLCV>> {
        let item = item.clone();
        Box::pin(async move {
            let span = (start, end);
            let raw = self.bars_raw(&item, timeframe, span, adjustment).await?;
            parse_bars(raw.format, &raw.pages, &item, timeframe, span)
                .map_err(BrokerageError::Provider)
        })
    }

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
            if session != EquitySession::Regular {
                return Err(unserved_session(session));
            }
            self.bars_raw(&item, timeframe, (start, end), adjustment)
                .await
        }))
    }
}

/// The bars of `pages` of [`BARS_FORMAT`], `item`'s at `timeframe`, inside
/// `[from, to)`, ascending, an intraday one outside its day's regular session
/// dropped: a live read's and a replay's one parse. A body holds its pages
/// back to back, so each entry of `pages` may be several JSON values.
///
/// # Errors
/// A format this does not read, a body that is not bar rows, or a negative
/// volume.
pub fn parse_bars(
    format: &str,
    pages: &[Bytes],
    item: &Subject,
    timeframe: Timeframe,
    (from, to): (i64, i64),
) -> Result<Vec<OHLCV>, String> {
    if format != BARS_FORMAT {
        return Err(format!("fmp reads no {format}"));
    }
    let class = item.class().ok_or_else(|| format!("{item} has no bars"))?;
    let mut bars = Vec::new();
    for body in pages {
        for page in serde_json::Deserializer::from_slice(body).into_iter::<Vec<Value>>() {
            for row in page.map_err(|e| format!("fmp bars: {e}"))? {
                let mut bar =
                    row_bar(&row, class).ok_or_else(|| format!("fmp bar unread: {row}"))?;
                bar.volume = px::count(ID, bar.volume, class == InstrumentClass::Crypto)?;
                bars.push(bar);
            }
        }
    }
    bars.retain(|bar| {
        (from..to).contains(&bar.time) && (!timeframe.is_intraday() || regular(item, bar.time))
    });
    bars.sort_by_key(|bar| bar.time);
    bars.dedup_by_key(|bar| bar.time);
    Ok(bars)
}

/// One row of `class`: `open` on the split and spin-off basis, `adjOpen` on a
/// day of the others, raw included.
fn row_bar(row: &Value, class: InstrumentClass) -> Option<OHLCV> {
    let price =
        |plain, adjusted| px::from_json(&row[plain]).or_else(|| px::from_json(&row[adjusted]));
    Some(OHLCV {
        time: time(row)?,
        open: price("open", "adjOpen")?,
        high: price("high", "adjHigh")?,
        low: price("low", "adjLow")?,
        close: price("close", "adjClose")?,
        volume: if traded(class) {
            px::from_json(&row["volume"])?
        } else {
            0.into()
        },
        // FMP's `vwap` is `(open + high + low + close) / 4`, no traded average.
        vwap: None,
        ..OHLCV::default()
    })
}

/// Whether the volume FMP states of `class` is size traded: an index's and a
/// currency pair's is not.
pub(crate) fn traded(class: InstrumentClass) -> bool {
    !matches!(class, InstrumentClass::Index | InstrumentClass::Forex)
}

/// A row's `date`, in Unix seconds: `YYYY-MM-DD` at its UTC midnight,
/// `YYYY-MM-DD HH:MM:SS` on New York's clock.
fn time(row: &Value) -> Option<i64> {
    let stamp = row["date"].as_str()?;
    match stamp.split_once(' ') {
        Some((day, clock)) => new_york(day.parse().ok()?, clock.parse().ok()?),
        None => {
            let midnight = stamp.parse::<Date>().ok()?.in_tz(UTC).ok()?;
            Some(midnight.timestamp().as_second())
        }
    }
}

/// `item`'s regular session, `[open, close)`, of `at`'s New York day; `None` on
/// a day it does not trade.
fn session(item: &Subject, at: i64) -> Option<(i64, i64)> {
    let at = jiff::Timestamp::from_second(at).ok()?;
    let session = trade_session(&item.key(), item.class()?, at)?;
    Some((session.open, session.close))
}

/// Whether `item`'s bar opening at `time` is its day's regular session's.
fn regular(item: &Subject, time: i64) -> bool {
    session(item, time).is_some_and(|(open, close)| (open..close).contains(&time))
}

/// `item`'s first regular minute at or after `from`, so a span from a midnight
/// or a weekend is reached by its first session's open; `from` itself in a
/// longer closure than a week.
fn first_minute(item: &Subject, from: i64) -> i64 {
    (0..=7)
        .filter_map(|days| session(item, from + days * DAY))
        .find(|(_, close)| from < *close)
        .map_or(from, |(open, _)| open.max(from))
}

/// The date `at` falls on in `zone`.
fn date(at: i64, zone: &str) -> Result<Date, BrokerageError> {
    jiff::Timestamp::from_second(at)
        .and_then(|at| at.in_tz(zone))
        .map(|at| at.date())
        .map_err(undated)
}

fn undated(e: jiff::Error) -> BrokerageError {
    BrokerageError::Unsupported(format!("fmp: {e}"))
}

#[cfg(test)]
mod tests;
