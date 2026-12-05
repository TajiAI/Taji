//! `RhAgenticBars` — the Agentic credential as a history provider.
//!
//! One symbol per ask on [`HistoricalData::get_bars`]; the population plane
//! asks [`HistoricalData::get_bars_many`], which sends the 10 names
//! `get_equity_historicals` takes in ONE call — the cap this file's
//! [`HistoricalData::batch`] states. An OCC contract reads
//! `get_option_historicals` and a `$`-index `get_index_historicals`, one symbol
//! per ask through [`crate::mcp::market`].
//!
//! A pull keeps the tool's frame as it entered Rust ([`BARS_FORMAT`]); every read
//! is [`parse_bars`] of those frames.
//!
//! The basis is SPLIT+SPINOFF and cannot be varied — the wire bakes `"split"`
//! into every call — so the trait's fail-closed `get_bars_adjusted` default is
//! the whole of the adjustment handling here: anything else refuses rather than
//! answering on the wrong basis.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use bytes::Bytes;
use rust_decimal::Decimal;
use serde_json::Value;
use taji_plugin::vendor::brokerage::traits::{ManyRaw, Raw, RawBars};
use taji_plugin::vendor::brokerage::{
    BrokerageError, EquitySession, HistoricalData, Instrument, InstrumentClass, Subject,
};
use taji_plugin::vendor::types::{Adjustment, OHLCV, Timeframe, px};

use crate::mcp::calls::{
    Bounds, HistoricalsRequest, Interval, McpError, RawHistoricals, RawSeries, decode_historicals,
    tool_payload,
};
use crate::mcp::market;
use crate::mcp::session::McpSession;

/// [`Raw::format`] of a bars answer: one tool frame per page, a read's windows
/// latest first and a batch's cut to the one name.
pub const BARS_FORMAT: &str = "robinhood.bars.v1";

/// The vendor's per-symbol bar cap: a window wider than this is chunked, never
/// sent and refused.
const MAX_BARS_PER_SYMBOL: i64 = 5_000;

/// `get_index_historicals`' cap: the tool states at most 1,500 intervals; measured
/// 2026-10-09, 1440 answered, 2016 refused. The chunking stays at the measured 1440.
const MAX_INDEX_BARS: i64 = 1_440;

/// How one window's request is built: [`HistoricalsRequest::new`] at the
/// regular bounds, else a session's own constructor.
type Build =
    fn(&[String], jiff::Timestamp, jiff::Timestamp, Interval) -> Result<HistoricalsRequest, String>;

/// Bars over the process's one Agentic session.
pub struct RhAgenticBars {
    session: Arc<McpSession>,
}

impl RhAgenticBars {
    #[must_use]
    pub fn new(session: Arc<McpSession>) -> Self {
        Self { session }
    }

    /// One window: the frame and the call as a pull logs it.
    async fn window(
        &self,
        symbol: &str,
        interval: Interval,
        from: i64,
        to: i64,
        build: Build,
    ) -> Result<(Value, Value), BrokerageError> {
        let one = [symbol.to_uppercase()];
        self.batch_window(&one, interval, from, to, symbol, build)
            .await
    }

    /// One option window in `bounds`, or an index's by its resolved `index_id`.
    async fn contract_window(
        &self,
        symbol: &str,
        index_id: Option<&str>,
        interval: Interval,
        (from, to): (i64, i64),
        bounds: Option<Bounds>,
    ) -> Result<(Value, Value), BrokerageError> {
        match index_id {
            Some(id) => market::index_frame(&self.session, id, interval, from, to).await,
            None => market::option_frame(&self.session, symbol, interval, from, to, bounds).await,
        }
        .map_err(|e| refusal(e, symbol))
    }

    /// The same window over MANY names: one `get_equity_historicals` call. A
    /// throttle fails the whole batch at once — the caller is what decides what
    /// an unserved batch means.
    async fn batch_window(
        &self,
        symbols: &[String],
        interval: Interval,
        from: i64,
        to: i64,
        // What a refusal NAMES: the one symbol, or the batch's own list.
        symbol: &str,
        build: Build,
    ) -> Result<(Value, Value), BrokerageError> {
        let request = || -> Result<HistoricalsRequest, BrokerageError> {
            build(symbols, stamp(from)?, stamp(to)?, interval).map_err(BrokerageError::Provider)
        };
        self.session
            .historicals_frame(request()?)
            .await
            .map_err(|e| refusal(e, symbol))
    }

    /// `item`'s bars of `session` as the tool sent them, one frame per window.
    async fn bars_raw(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        span: (i64, i64),
        adjustment: Adjustment,
        session: EquitySession,
    ) -> Result<Raw, BrokerageError> {
        if let Some((InstrumentClass::Option, _)) = spell(item) {
            let bounds = option_bounds(session)?;
            return self
                .contract_raw(item, timeframe, span, adjustment, bounds)
                .await;
        }
        let stock = match item {
            Subject::Instrument(Instrument::Equity { symbol }) => Some(symbol.clone()),
            _ => None,
        };
        if hour_tier(timeframe) && stock.is_some() && session == EquitySession::Regular {
            return Err(taji_plugin::vendor::brokerage::unserved_tier(
                timeframe, session,
            ));
        }
        let build: Build = match session {
            EquitySession::Regular => {
                return self
                    .contract_raw(item, timeframe, span, adjustment, None)
                    .await;
            }
            EquitySession::Extended => HistoricalsRequest::extended,
            EquitySession::H24 => HistoricalsRequest::h24,
            EquitySession::Pre | EquitySession::Post => {
                return Err(taji_plugin::vendor::brokerage::unserved_session(session));
            }
        };
        let interval = match timeframe {
            Timeframe::OneMinute => Interval::Minute,
            Timeframe::FiveMinute => Interval::FiveMinute,
            Timeframe::ThirtyMinute => Interval::ThirtyMinute,
            Timeframe::OneHour => Interval::Hour,
            Timeframe::FourHour => Interval::FourHour,
            _ => {
                return Err(taji_plugin::vendor::brokerage::unserved_session(session));
            }
        };
        let Some(symbol) = stock.filter(|_| adjustment == Adjustment::SplitSpinoff) else {
            return Err(taji_plugin::vendor::brokerage::unserved_session(session));
        };
        let window = MAX_BARS_PER_SYMBOL * timeframe.seconds();
        let symbol = &symbol;
        latest_first(
            span,
            window,
            |raw| parse_bars(raw.format, &raw.pages, item, timeframe),
            |from, to| async move { self.window(symbol, interval, from, to, build).await },
        )
        .await
    }

    /// [`Self::bars_raw`] on the regular session (a stock, an option contract or
    /// an index), or an option's in `bounds`.
    async fn contract_raw(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        span: (i64, i64),
        adjustment: Adjustment,
        bounds: Option<Bounds>,
    ) -> Result<Raw, BrokerageError> {
        if adjustment != Adjustment::SplitSpinoff {
            return Err(BrokerageError::Provider(format!(
                "provider does not support adjustment basis {adjustment:?}; only SplitSpinoff"
            )));
        }
        let (class, symbol) = spelled(item)?;
        let interval = Interval::of_minutes(timeframe.seconds() / 60).ok_or_else(|| {
            BrokerageError::Unsupported(format!(
                "robinhood-agentic spells no interval for {timeframe:?}"
            ))
        })?;
        let cap = if class == InstrumentClass::Index {
            MAX_INDEX_BARS
        } else {
            MAX_BARS_PER_SYMBOL
        };
        let window = cap * timeframe.seconds();
        let index_id = if class == InstrumentClass::Index {
            Some(
                market::index_id(&self.session, &symbol)
                    .await
                    .map_err(|e| refusal(e, &symbol))?,
            )
        } else {
            None
        };
        let (symbol, index_id) = (&symbol, index_id.as_deref());
        latest_first(
            span,
            window,
            |raw| parse_bars(raw.format, &raw.pages, item, timeframe),
            |from, to| async move {
                if matches!(class, InstrumentClass::Option | InstrumentClass::Index) {
                    self.contract_window(symbol, index_id, interval, (from, to), bounds)
                        .await
                } else {
                    self.window(symbol, interval, from, to, HistoricalsRequest::new)
                        .await
                }
            },
        )
        .await
    }

    /// [`Self::bars_raw`], parsed.
    async fn bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        span: (i64, i64),
        adjustment: Adjustment,
        session: EquitySession,
    ) -> Result<Vec<OHLCV>, BrokerageError> {
        let raw = self
            .bars_raw(item, timeframe, span, adjustment, session)
            .await?;
        parse_bars(raw.format, &raw.pages, item, timeframe)
    }

    /// The stocks of a batch as the tool sent them, each name's frames cut to it
    /// and its `request` the calls of the batch; a name the venue reports
    /// `missing` has no page.
    async fn many_raw(
        &self,
        items: &[Subject],
        timeframe: Timeframe,
        span: (i64, i64),
        adjustment: Adjustment,
    ) -> Result<Vec<(usize, Raw)>, BrokerageError> {
        if adjustment != Adjustment::SplitSpinoff {
            return Err(BrokerageError::Provider(format!(
                "robinhood-agentic serves split+spinoff bars only, not {adjustment:?}"
            )));
        }
        if hour_tier(timeframe) {
            return Err(taji_plugin::vendor::brokerage::unserved_tier(
                timeframe,
                EquitySession::Regular,
            ));
        }
        let interval = Interval::of_minutes(timeframe.seconds() / 60).ok_or_else(|| {
            BrokerageError::Unsupported(format!(
                "robinhood-agentic spells no interval for {timeframe:?}"
            ))
        })?;
        let stocks: Vec<(usize, String)> = items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| match item {
                Subject::Instrument(Instrument::Equity { symbol }) => Some((i, symbol.clone())),
                _ => None,
            })
            .collect();
        if stocks.is_empty() {
            return Ok(Vec::new());
        }
        let asked: Vec<String> = stocks.iter().map(|(_, s)| s.clone()).collect();
        let named = asked.join(",");
        let window = MAX_BARS_PER_SYMBOL * timeframe.seconds();
        let mut series: Vec<(usize, String, Raw)> = stocks
            .into_iter()
            .map(|(i, s)| {
                let raw = Raw {
                    format: BARS_FORMAT,
                    request: Vec::new(),
                    pages: Vec::new(),
                };
                (i, s, raw)
            })
            .collect();
        let (mut from, end) = span;
        while from < end {
            let to = from.saturating_add(window).min(end);
            let (frame, request) = self
                .batch_window(&asked, interval, from, to, &named, HistoricalsRequest::new)
                .await?;
            let answer = decode_historicals(&frame, &asked).map_err(|e| refusal(e, &named))?;
            let payload = tool_payload(&frame);
            let sent = payload["data"]["results"].as_array();
            for (_, symbol, raw) in &mut series {
                raw.request.push(request.clone());
                if answer
                    .missing
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(symbol))
                {
                    continue;
                }
                let cut = sent
                    .into_iter()
                    .flatten()
                    .find(|entry| {
                        entry["symbol"]
                            .as_str()
                            .is_some_and(|name| name.eq_ignore_ascii_case(symbol))
                    })
                    .ok_or_else(|| {
                        BrokerageError::NotFound(format!(
                            "robinhood-agentic answered no series for {symbol}"
                        ))
                    })?;
                let page = serde_json::json!({
                    "result": {"structuredContent": {"data": {"results": [cut]}}}
                });
                raw.pages.push(page_of(&page)?);
            }
            from = to;
        }
        Ok(series.into_iter().map(|(i, _, raw)| (i, raw)).collect())
    }
}

impl HistoricalData for RhAgenticBars {
    /// The vendor's own cap: eleven names in one call is refused loudly.
    fn batch(&self) -> usize {
        crate::mcp::MAX_SYMBOLS_PER_CALL
    }

    /// One second's data calls.
    fn reach_share(&self, _item: &Subject) -> usize {
        crate::mcp::session::DATA_CALLS_PER_SECOND as usize
    }

    /// One call per window for the stocks of the WHOLE batch, one entry per
    /// stock by its index in `items`; any other item is left out, so the caller
    /// reads it alone. A name the venue reports `missing` or `inactive` is an
    /// EMPTY series rather than a failure of the batch.
    fn get_bars_many<'a>(
        &'a self,
        items: &'a [Subject],
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
    ) -> taji_plugin::vendor::brokerage::traits::ManyBars<'a> {
        Box::pin(async move {
            self.many_raw(items, timeframe, (start, end), adjustment)
                .await?
                .into_iter()
                .map(|(i, raw)| {
                    let bars = parse_bars(raw.format, &raw.pages, &items[i], timeframe)?;
                    Ok((i, bars))
                })
                .collect()
        })
    }

    /// [`Self::get_bars_many`] as the tool sent it, each name's frames its own.
    fn get_bars_many_raw<'a>(
        &'a self,
        items: &'a [Subject],
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
    ) -> Option<ManyRaw<'a>> {
        Some(Box::pin(async move {
            self.many_raw(items, timeframe, (start, end), adjustment)
                .await
        }))
    }

    fn get_bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>> {
        let item = item.clone();
        Box::pin(async move {
            self.bars(
                &item,
                timeframe,
                (start, end),
                Adjustment::SplitSpinoff,
                EquitySession::Regular,
            )
            .await
        })
    }

    /// A stock's 1m, 5m or 30m bars at `bounds: extended` or `24_5`, the tool's
    /// wider sessions; the hub cuts each to its session, `24h` keeping all.
    /// Its `hour` and `4hour` count from the bounds' open (04:00 extended,
    /// 20:00 `24_5`), Taji's grid, so those two are served here and only here:
    /// `regular` drops the 09:00 bar that holds 09:30-10:00, so it refuses and
    /// the hub folds from 30m.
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
            self.bars(&item, timeframe, (start, end), adjustment, session)
                .await
        })
    }

    /// [`Self::get_bars_session`] as the tool sent it.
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
            self.bars_raw(&item, timeframe, (start, end), adjustment, session)
                .await
        }))
    }

    /// An equity by `get_equity_tradability`'s `not_found`, an index by
    /// `get_indexes`; any other class, and any refused or failed ask, says
    /// nothing.
    fn listed(&self, item: &Subject) -> Pin<Box<dyn Future<Output = Option<bool>> + Send + '_>> {
        let item = item.clone();
        Box::pin(async move {
            let answer = match &item {
                Subject::Instrument(Instrument::Equity { symbol }) => {
                    market::equity_listed(&self.session, symbol).await
                }
                Subject::Instrument(Instrument::Index { symbol }) => {
                    market::index_listed(&self.session, symbol).await
                }
                _ => return None,
            };
            answer.unwrap_or(None)
        })
    }
}

fn hour_tier(timeframe: Timeframe) -> bool {
    matches!(timeframe, Timeframe::OneHour | Timeframe::FourHour)
}

/// `item`'s class and its symbol as the venue spells it: a stock bare, an
/// index `$SPX`, an option its OCC contract; `None` for any other.
#[must_use]
pub fn spell(item: &Subject) -> Option<(InstrumentClass, String)> {
    match item {
        Subject::Instrument(
            Instrument::Equity { .. } | Instrument::Index { .. } | Instrument::Option { .. },
        ) => Some((item.class()?, item.key())),
        _ => None,
    }
}

/// An option's session as `get_option_historicals` bounds: the regular session
/// sends none (the tool's default), the 24h one `24_5`, which served an SPXW
/// contract's post and overnight bars (2026-11-19); the tool has no
/// extended, pre or post word.
fn option_bounds(session: EquitySession) -> Result<Option<Bounds>, BrokerageError> {
    match session {
        EquitySession::Regular => Ok(None),
        EquitySession::H24 => Ok(Some(Bounds::Hours24x5)),
        EquitySession::Extended | EquitySession::Pre | EquitySession::Post => {
            Err(taji_plugin::vendor::brokerage::unserved_session(session))
        }
    }
}

/// [`spell`], or why the venue names no such symbol.
fn spelled(item: &Subject) -> Result<(InstrumentClass, String), BrokerageError> {
    spell(item).ok_or_else(|| {
        BrokerageError::Unsupported(format!("robinhood-agentic has no bars of {item}"))
    })
}

/// The one symbol's bars, as numbers; a bar the venue synthesized to fill a
/// gap (`interpolated`, a weekend or holiday repeat) is dropped.
///
/// A price the vendor spelled unreadably is a refusal naming the field: a `0.0`
/// here would be a print nobody made, and every consumer downstream would read
/// it as one.
///
/// # Errors
/// [`BrokerageError::NotFound`] for a name the venue does not carry,
/// [`BrokerageError::Provider`] for a bar it spelled unreadably.
pub fn decode(answer: &RawHistoricals, symbol: &str) -> Result<Vec<OHLCV>, BrokerageError> {
    let named = |names: &[String]| names.iter().any(|name| name.eq_ignore_ascii_case(symbol));
    if named(&answer.missing) || named(&answer.inactive) {
        return Err(BrokerageError::NotFound(format!(
            "robinhood-agentic carries no bars for {symbol}"
        )));
    }
    let Some(series) = answer
        .results
        .iter()
        .find(|series| series.symbol.eq_ignore_ascii_case(symbol))
    else {
        return Err(BrokerageError::NotFound(format!(
            "robinhood-agentic answered no series for {symbol}"
        )));
    };
    series
        .bars
        .iter()
        .filter(|bar| !bar.interpolated)
        .map(|bar| one(series, bar))
        .collect()
}

pub(crate) fn one(
    series: &RawSeries,
    bar: &crate::mcp::calls::RawBar,
) -> Result<OHLCV, BrokerageError> {
    let price = |field: &str, text: &str| -> Result<Decimal, BrokerageError> {
        match text.parse::<Decimal>() {
            Ok(value) => Ok(value),
            Err(_) => Err(BrokerageError::Provider(format!(
                "robinhood-agentic {} bar at {}: {field} is {text:?}, not a price",
                series.symbol, bar.begins_at
            ))),
        }
    };
    let time: jiff::Timestamp = bar.begins_at.parse().map_err(|e| {
        BrokerageError::Provider(format!(
            "robinhood-agentic {} bar begins_at {:?}: {e}",
            series.symbol, bar.begins_at
        ))
    })?;
    Ok(OHLCV {
        time: time.as_second(),
        open: price("open", &bar.open_price)?,
        high: price("high", &bar.high_price)?,
        low: price("low", &bar.low_price)?,
        close: price("close", &bar.close_price)?,
        volume: Decimal::from(bar.volume),
        // The vendor publishes none.
        vwap: None,
        ..OHLCV::default()
    })
}

/// `span` in windows of `window` from its start, the latest asked first, so a
/// throttle after some landed answers them as `RateLimitedPart`, covering
/// `[from, end)`, its bars `parse` of the frames that landed. Each frame is a
/// page and its call an entry of `request`, in the order asked.
async fn latest_first<P, F, Fut>(
    span: (i64, i64),
    window: i64,
    parse: P,
    mut ask: F,
) -> Result<Raw, BrokerageError>
where
    P: Fn(&Raw) -> Result<Vec<OHLCV>, BrokerageError>,
    F: FnMut(i64, i64) -> Fut,
    Fut: Future<Output = Result<(Value, Value), BrokerageError>>,
{
    let (start, end) = span;
    let mut raw = Raw {
        format: BARS_FORMAT,
        request: Vec::new(),
        pages: Vec::new(),
    };
    let mut to = end;
    while to > start {
        let from = start + (to - start - 1) / window * window;
        match ask(from, to).await {
            Ok((frame, request)) => {
                raw.pages.push(page_of(&frame)?);
                raw.request.push(request);
            }
            Err(BrokerageError::RateLimited { retry_after_ms }) if to < end => {
                return Err(BrokerageError::RateLimitedPart {
                    retry_after_ms,
                    bars: parse(&raw)?,
                    from: to,
                });
            }
            Err(e) => return Err(e),
        }
        to = from;
    }
    Ok(raw)
}

fn page_of(frame: &Value) -> Result<Bytes, BrokerageError> {
    serde_json::to_vec(frame)
        .map(Bytes::from)
        .map_err(|e| BrokerageError::Provider(format!("robinhood-agentic frame: {e}")))
}

/// `item`'s bars in `pages` of [`BARS_FORMAT`] fetched at `timeframe`, ascending
/// and deduplicated, the later window's bar kept: a live read's and a replay's
/// one parse. A page may hold several frames back to back, as a stored body
/// does. A stock's `hour` and `4hour` count from a session's open, so they
/// are not held to the UTC grid; every other stamp is.
///
/// # Errors
/// A format this does not read, an item or a frame it cannot read, or a bar
/// stamp Taji does not place.
pub fn parse_bars(
    format: &str,
    pages: &[Bytes],
    item: &Subject,
    timeframe: Timeframe,
) -> Result<Vec<OHLCV>, BrokerageError> {
    if format != BARS_FORMAT {
        return Err(BrokerageError::Provider(format!(
            "robinhood-agentic reads no {format}"
        )));
    }
    let (class, symbol) = spelled(item)?;
    let mut bars = Vec::new();
    for page in pages {
        for frame in serde_json::Deserializer::from_slice(page).into_iter::<Value>() {
            let frame = frame.map_err(|e| {
                BrokerageError::Provider(format!("robinhood-agentic bars of {symbol}: {e}"))
            })?;
            let rows = |rows: Result<Vec<Value>, McpError>| -> Result<Vec<OHLCV>, BrokerageError> {
                rows.map_err(|e| refusal(e, &symbol))?
                    .iter()
                    .filter(|row| row["interpolated"] != true)
                    .map(|row| row_bar(row, &symbol))
                    .collect()
            };
            bars.extend(match class {
                InstrumentClass::Equity => {
                    let answer = decode_historicals(&frame, &[symbol.to_uppercase()])
                        .map_err(|e| refusal(e, &symbol))?;
                    decode(&answer, &symbol)?
                }
                InstrumentClass::Option => rows(
                    taji_robinhood_reads::market::decode_option_historicals(&frame),
                )?,
                InstrumentClass::Index => rows(
                    taji_robinhood_reads::market::decode_index_historicals(&frame),
                )?,
                _ => return Err(BrokerageError::Unsupported(format!("no bars of {item}"))),
            });
        }
    }
    bars.sort_by_key(|bar| bar.time);
    bars.dedup_by_key(|bar| bar.time);
    if class == InstrumentClass::Equity && hour_tier(timeframe) {
        return Ok(bars);
    }
    readable(&bars, timeframe)?;
    taji_plugin::vendor::types::enforce_canonical(&mut bars, timeframe, "robinhood-agentic");
    Ok(bars)
}

/// A stamp `enforce_canonical` cannot place (it panics in a debug build) is
/// refused here: only equity daily stamps off this venue are measured.
fn readable(bars: &[OHLCV], timeframe: Timeframe) -> Result<(), BrokerageError> {
    for bar in bars {
        let mut probe = *bar;
        if taji_plugin::vendor::types::normalize_to_utc(&mut probe, timeframe)
            == taji_plugin::vendor::types::TimestampFormat::Unknown
        {
            let stamp = jiff::Timestamp::from_second(bar.time)
                .map_or_else(|_| bar.time.to_string(), |at| at.to_string());
            return Err(BrokerageError::Provider(format!(
                "robinhood-agentic sent a bar stamp Taji does not read: {stamp}"
            )));
        }
    }
    Ok(())
}

/// One `mcp::market` bar row, whose decoder already refused a missing price.
/// The vendor states no volume on an index bar, and may omit it on an option's.
pub(crate) fn row_bar(row: &serde_json::Value, symbol: &str) -> Result<OHLCV, BrokerageError> {
    let number = |key: &str| {
        px::from_json(&row[key]).ok_or_else(|| {
            BrokerageError::Provider(format!(
                "robinhood-agentic {symbol} bar: {key} is {}",
                row[key]
            ))
        })
    };
    Ok(OHLCV {
        time: row["ts_utc"].as_i64().ok_or_else(|| {
            BrokerageError::Provider(format!("robinhood-agentic {symbol} bar has no stamp"))
        })?,
        open: number("open")?,
        high: number("high")?,
        low: number("low")?,
        close: number("close")?,
        // An option's or an index's: never a coin.
        volume: px::count(
            "robinhood-agentic",
            px::from_json(&row["volume"]).unwrap_or_default(),
            false,
        )
        .map_err(BrokerageError::Provider)?,
        vwap: None,
        ..OHLCV::default()
    })
}

fn stamp(secs: i64) -> Result<jiff::Timestamp, BrokerageError> {
    jiff::Timestamp::from_second(secs)
        .map_err(|e| BrokerageError::Provider(format!("{secs} is not a timestamp: {e}")))
}

/// The venue's refusal, classified.
fn refusal(e: McpError, symbol: &str) -> BrokerageError {
    if let Some(wait) = e.rate_limited() {
        return wait;
    }
    match e {
        McpError::Auth(d) => BrokerageError::Auth(d),
        McpError::NotFoundAlone { missing, inactive } => BrokerageError::NotFound(format!(
            "robinhood-agentic carries no bars for {symbol}: missing {missing:?}, inactive \
             {inactive:?}"
        )),
        other => BrokerageError::Provider(other.to_string()),
    }
}

#[cfg(test)]
mod tests {

    fn it(text: &str) -> Subject {
        text.parse().expect("an item")
    }

    /// An option's 24h bars ask `24_5`; its regular ones ask no bounds; the
    /// tool has no extended word.
    #[test]
    fn an_options_sessions_are_its_bounds() {
        assert_eq!(option_bounds(EquitySession::Regular).ok(), Some(None));
        assert_eq!(
            option_bounds(EquitySession::H24).ok(),
            Some(Some(Bounds::Hours24x5))
        );
        for session in [
            EquitySession::Extended,
            EquitySession::Pre,
            EquitySession::Post,
        ] {
            assert!(option_bounds(session).is_err(), "{session:?}");
        }
    }
    use std::sync::Arc;

    use taji_plugin::vendor::types::{Adjustment, Timeframe};
    use wiremock::matchers::{body_partial_json, method, path};

    use super::*;
    use crate::mcp::session::tests::{mount_grant, mount_handshake, session_at};

    /// A bar's price reads as the vendor's text, past what an f64 holds; a
    /// contract's fractional volume is refused, naming the vendor and value.
    #[test]
    fn a_bar_reads_exactly_and_a_contract_is_whole() {
        let price = "1234.56789012345678";
        let raw = crate::mcp::calls::RawBar {
            begins_at: "2026-01-02T14:30:00Z".into(),
            open_price: price.into(),
            high_price: price.into(),
            low_price: price.into(),
            close_price: price.into(),
            volume: 7,
            interpolated: false,
        };
        let series = RawSeries {
            symbol: "ZZA".into(),
            bars: vec![raw.clone()],
        };
        let bar = one(&series, &raw).unwrap();
        assert_eq!(bar.close.to_string(), price);
        assert_eq!(bar.volume, Decimal::from(7));
        let row = |volume: f64| {
            serde_json::json!({"ts_utc": 1_767_364_200, "open": 1.3, "high": 1.3,
                               "low": 1.3, "close": 1.3, "volume": volume})
        };
        assert_eq!(
            row_bar(&row(4.0), "ZZA260116C00012500").unwrap().volume,
            Decimal::from(4)
        );
        assert_eq!(
            row_bar(&row(4.5), "ZZA260116C00012500").unwrap().volume,
            Decimal::from(4)
        );
    }

    /// An equity bar the venue synthesized is no bar.
    #[test]
    fn an_interpolated_equity_bar_is_dropped() {
        let bar = |day: &str, interpolated| crate::mcp::calls::RawBar {
            begins_at: format!("{day}T00:00:00Z"),
            open_price: "1".into(),
            high_price: "1".into(),
            low_price: "1".into(),
            close_price: "1".into(),
            volume: 0,
            interpolated,
        };
        let answer = RawHistoricals {
            missing: Vec::new(),
            inactive: Vec::new(),
            results: vec![RawSeries {
                symbol: "ZZA".into(),
                bars: vec![bar("2026-09-11", false), bar("2026-09-12", true)],
            }],
        };
        let bars = decode(&answer, "ZZA").expect("the bars");
        assert_eq!(bars.len(), 1, "{bars:?}");
    }

    /// A session ask sends the tool's own bounds at the tier's word (`minute`,
    /// `5minute`, `30minute`), decodes a frame shaped as
    /// `get_equity_historicals`' `outputSchema`, and a daily or 15m one asks
    /// nothing.
    #[tokio::test]
    async fn a_session_is_asked_at_its_bounds() {
        let server = wiremock::MockServer::start().await;
        mount_grant(&server, "refresh-2").await;
        mount_handshake(&server).await;
        let data = serde_json::json!({"data": {"results": [{"symbol": "ZZA", "interval": "minute",
            "bounds": "24_5", "bars": [{"begins_at": "2026-09-25T02:00:00Z", "open_price": "10.00",
            "high_price": "10.50", "low_price": "9.90", "close_price": "10.25", "volume": 300,
            "session": "", "interpolated": false}]}]}});
        let frame = serde_json::json!({"jsonrpc": "2.0", "id": 1, "result": {
            "content": [{"type": "text", "text": data.to_string()}], "structuredContent": data}});
        wiremock::Mock::given(method("POST"))
            .and(path("/mcp/trading"))
            .and(body_partial_json(
                serde_json::json!({"method": "tools/call"}),
            ))
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(frame))
            .mount(&server)
            .await;
        let bars = RhAgenticBars::new(Arc::new(session_at(&server)));
        let (from, to) = (1_790_301_600, 1_790_305_200);
        for session in [EquitySession::Extended, EquitySession::H24] {
            let got = bars
                .get_bars_session(
                    &it("equity:ZZA"),
                    Timeframe::OneMinute,
                    from,
                    to,
                    Adjustment::SplitSpinoff,
                    session,
                )
                .await
                .expect("the bar");
            assert_eq!(got.len(), 1);
            assert_eq!(got[0].time, 1_790_301_600);
            assert_eq!(got[0].close.to_string(), "10.25");
        }
        for timeframe in [Timeframe::FiveMinute, Timeframe::ThirtyMinute] {
            for session in [EquitySession::Extended, EquitySession::H24] {
                let got = bars
                    .get_bars_session(
                        &it("equity:ZZA"),
                        timeframe,
                        from,
                        to,
                        Adjustment::SplitSpinoff,
                        session,
                    )
                    .await
                    .expect("the bar");
                assert_eq!(got.len(), 1, "{timeframe:?} {session:?}");
            }
        }
        // Hours count from the bounds' open: `extended` and `24_5` serve both, and
        // the regular session's refuse unasked.
        for (timeframe, session) in [
            (Timeframe::OneHour, EquitySession::Extended),
            (Timeframe::FourHour, EquitySession::Extended),
            (Timeframe::OneHour, EquitySession::H24),
            (Timeframe::FourHour, EquitySession::H24),
        ] {
            let got = bars
                .get_bars_session(
                    &it("equity:ZZA"),
                    timeframe,
                    from,
                    to,
                    Adjustment::SplitSpinoff,
                    session,
                )
                .await
                .expect("the bar");
            assert_eq!(got.len(), 1, "{timeframe:?} {session:?}");
        }
        for (timeframe, session) in [
            (Timeframe::OneHour, EquitySession::Regular),
            (Timeframe::FourHour, EquitySession::Regular),
        ] {
            assert!(
                bars.get_bars_session(
                    &it("equity:ZZA"),
                    timeframe,
                    from,
                    to,
                    Adjustment::SplitSpinoff,
                    session,
                )
                .await
                .is_err(),
                "{timeframe:?} {session:?}"
            );
        }
        for timeframe in [Timeframe::Daily, Timeframe::FifteenMinute] {
            assert!(
                bars.get_bars_session(
                    &it("equity:ZZA"),
                    timeframe,
                    from,
                    to,
                    Adjustment::SplitSpinoff,
                    EquitySession::Extended,
                )
                .await
                .is_err(),
                "{timeframe:?}"
            );
        }
        let sent: Vec<(String, String)> = server_args(&server, "get_equity_historicals")
            .await
            .iter()
            .map(|args| {
                (
                    args["bounds"].as_str().unwrap_or_default().to_string(),
                    args["interval"].as_str().unwrap_or_default().to_string(),
                )
            })
            .collect();
        assert_eq!(
            sent,
            [
                ("extended".to_string(), "minute".to_string()),
                ("24_5".to_string(), "minute".to_string()),
                ("extended".to_string(), "5minute".to_string()),
                ("24_5".to_string(), "5minute".to_string()),
                ("extended".to_string(), "30minute".to_string()),
                ("24_5".to_string(), "30minute".to_string()),
                ("extended".to_string(), "hour".to_string()),
                ("extended".to_string(), "4hour".to_string()),
                ("24_5".to_string(), "hour".to_string()),
                ("24_5".to_string(), "4hour".to_string()),
            ]
        );
    }

    /// A refused ask is `None`, never a false `not_listed`.
    #[tokio::test]
    async fn a_failed_listed_lookup_says_nothing() {
        let server = wiremock::MockServer::start().await;
        mount_grant(&server, "refresh-2").await;
        mount_handshake(&server).await;
        wiremock::Mock::given(method("POST"))
            .and(path("/mcp/trading"))
            .and(body_partial_json(
                serde_json::json!({"method": "tools/call"}),
            ))
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(
                serde_json::json!({"jsonrpc": "2.0", "id": 2, "result": {"isError": true,
                    "content": [{"type": "text", "text": "RATE_LIMITED: too many requests"}]}}),
            ))
            .mount(&server)
            .await;
        let bars = RhAgenticBars::new(Arc::new(session_at(&server)));
        assert_eq!(bars.listed(&it("equity:ZZE")).await, None);
        assert_eq!(bars.listed(&it("index:$ZZX")).await, None);
    }

    async fn server_args(server: &wiremock::MockServer, tool: &str) -> Vec<serde_json::Value> {
        server
            .received_requests()
            .await
            .expect("the mock records")
            .iter()
            .filter_map(|r| serde_json::from_slice::<serde_json::Value>(&r.body).ok())
            .filter(|b| b["method"] == "tools/call" && b["params"]["name"] == tool)
            .map(|b| b["params"]["arguments"].clone())
            .collect()
    }

    /// A venue answering one bar at `at` to its first ask and `RATE_LIMITED`
    /// to every ask after.
    async fn throttled_after_one(at: i64) -> (wiremock::MockServer, RhAgenticBars) {
        let server = wiremock::MockServer::start().await;
        mount_grant(&server, "refresh-2").await;
        mount_handshake(&server).await;
        let at = jiff::Timestamp::from_second(at).expect("a stamp");
        let data = serde_json::json!({"data": {"results": [{"symbol": "ZZA", "interval": "minute",
            "bounds": "regular", "bars": [{"begins_at": at.to_string(), "open_price": "10.00",
            "high_price": "10.50", "low_price": "9.90", "close_price": "10.25", "volume": 300,
            "session": "", "interpolated": false}]}]}});
        let frame = serde_json::json!({"jsonrpc": "2.0", "id": 1, "result": {
            "content": [{"type": "text", "text": data.to_string()}], "structuredContent": data}});
        let call = || {
            wiremock::Mock::given(method("POST"))
                .and(path("/mcp/trading"))
                .and(body_partial_json(
                    serde_json::json!({"method": "tools/call"}),
                ))
        };
        call()
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(frame))
            .up_to_n_times(1)
            .with_priority(1)
            .mount(&server)
            .await;
        call()
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(
                serde_json::json!({"jsonrpc": "2.0", "id": 2, "result": {"isError": true,
                    "content": [{"type": "text", "text": "RATE_LIMITED: too many requests"}]}}),
            ))
            .mount(&server)
            .await;
        let session = session_at(&server).with_budget(
            taji_plugin::vendor::brokerage::queue::Budget::unlimited("test"),
            taji_plugin::vendor::brokerage::queue::Budget::unlimited("test"),
        );
        let bars = RhAgenticBars::new(Arc::new(session));
        (server, bars)
    }

    /// A throttle after a window landed keeps it: the latest window is asked
    /// first, so its bars come back as `RateLimitedPart` covering `[from, end)`
    /// and the hub stores them, asking again only for the rest.
    #[tokio::test]
    async fn a_throttle_mid_fetch_keeps_the_windows_that_landed() {
        let start = 1_790_208_000;
        let span = MAX_BARS_PER_SYMBOL * 60;
        let end = start + span + 3_600;
        let landed = start + span + 60;
        let kept = |got: Result<Vec<OHLCV>, BrokerageError>| {
            let Err(BrokerageError::RateLimitedPart {
                retry_after_ms,
                bars,
                from,
            }) = got
            else {
                panic!("the landed window is kept: {got:?}");
            };
            assert_eq!(retry_after_ms, 5_000);
            assert_eq!(from, start + span);
            assert_eq!(bars.len(), 1, "{bars:?}");
            assert_eq!(bars[0].time, landed);
        };

        let (_server, bars) = throttled_after_one(landed).await;
        kept(
            bars.get_bars(&it("equity:ZZA"), Timeframe::OneMinute, start, end)
                .await,
        );
        let (_server, bars) = throttled_after_one(landed).await;
        kept(
            bars.get_bars_session(
                &it("equity:ZZA"),
                Timeframe::OneMinute,
                start,
                end,
                Adjustment::SplitSpinoff,
                EquitySession::Extended,
            )
            .await,
        );
    }

    /// A throttle is the caller's at once: no sleep, no second ask, and the
    /// wait it names is the session's hold.
    #[tokio::test]
    async fn a_throttled_bars_read_answers_rate_limited_at_once() {
        let server = wiremock::MockServer::start().await;
        mount_grant(&server, "refresh-2").await;
        mount_handshake(&server).await;
        wiremock::Mock::given(method("POST"))
            .and(path("/mcp/trading"))
            .and(body_partial_json(
                serde_json::json!({"method": "tools/call"}),
            ))
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(
                serde_json::json!({"jsonrpc": "2.0", "id": 2, "result": {"isError": true,
                    "content": [{"type": "text", "text": "RATE_LIMITED: too many requests"}]}}),
            ))
            .mount(&server)
            .await;
        let bars = RhAgenticBars::new(Arc::new(session_at(&server)));
        let began = std::time::Instant::now();
        let refused = bars
            .get_bars(
                &it("equity:AAPL"),
                Timeframe::Daily,
                1_767_225_600,
                1_767_484_800,
            )
            .await
            .expect_err("throttled");
        assert!(
            began.elapsed() < std::time::Duration::from_secs(2),
            "{:?}",
            began.elapsed()
        );
        assert!(
            matches!(refused, BrokerageError::RateLimited { retry_after_ms } if retry_after_ms == 5_000),
            "{refused:?}"
        );
        let asked = server
            .received_requests()
            .await
            .expect("the mock records")
            .iter()
            .filter_map(|r| serde_json::from_slice::<serde_json::Value>(&r.body).ok())
            .filter(|b| b["method"] == "tools/call")
            .count();
        assert_eq!(asked, 1);
    }

    /// A frame of one `ZZA` bar at `at`, closing at `close`.
    fn zza_frame(at: i64, close: &str) -> serde_json::Value {
        let at = jiff::Timestamp::from_second(at).expect("a stamp");
        let data = serde_json::json!({"data": {"results": [{"symbol": "ZZA", "interval": "minute",
            "bounds": "regular", "bars": [{"begins_at": at.to_string(), "open_price": "10.00",
            "high_price": "10.50", "low_price": "9.90", "close_price": close, "volume": 300,
            "session": "", "interpolated": false}]}]}});
        serde_json::json!({"jsonrpc": "2.0", "id": 1, "result": {
            "content": [{"type": "text", "text": data.to_string()}], "structuredContent": data}})
    }

    /// A pull keeps each window's frame as the tool sent it, the latest first,
    /// with one `request` entry apiece and no credential; the read is those
    /// frames parsed.
    #[tokio::test]
    async fn a_raw_pull_keeps_each_windows_frame_and_the_read_is_their_parse() {
        let server = wiremock::MockServer::start().await;
        mount_grant(&server, "refresh-2").await;
        mount_handshake(&server).await;
        let start = 1_790_208_000;
        let window = MAX_BARS_PER_SYMBOL * 60;
        let (early, late) = (
            zza_frame(start + 60, "10.25"),
            zza_frame(start + window + 60, "10.75"),
        );
        for (from, frame) in [(start, &early), (start + window, &late)] {
            let at = jiff::Timestamp::from_second(from).expect("a stamp");
            wiremock::Mock::given(method("POST"))
                .and(path("/mcp/trading"))
                .and(body_partial_json(serde_json::json!({
                    "method": "tools/call",
                    "params": {"arguments": {"start_time": at.to_string()}},
                })))
                .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(frame))
                .mount(&server)
                .await;
        }
        let session = session_at(&server).with_budget(
            taji_plugin::vendor::brokerage::queue::Budget::unlimited("test"),
            taji_plugin::vendor::brokerage::queue::Budget::unlimited("test"),
        );
        let bars = RhAgenticBars::new(Arc::new(session));
        let item = it("equity:ZZA");
        let end = start + window + 3_600;
        let raw = bars
            .get_bars_session_raw(
                &item,
                Timeframe::OneMinute,
                start,
                end,
                Adjustment::SplitSpinoff,
                EquitySession::Regular,
            )
            .expect("offered")
            .await
            .unwrap();
        assert_eq!(raw.format, BARS_FORMAT);
        let kept: Vec<serde_json::Value> = raw
            .pages
            .iter()
            .map(|page| serde_json::from_slice(page).unwrap())
            .collect();
        assert_eq!(kept, [late, early], "the latest window first, each as sent");
        assert_eq!(raw.request.len(), 2);
        for entry in &raw.request {
            assert_eq!(entry["method"], "POST");
            assert!(entry["url"].as_str().unwrap().ends_with("/mcp/trading"));
            assert_eq!(entry["params"]["tool"], "get_equity_historicals");
            assert_eq!(entry["params"]["arguments"]["symbols"][0], "ZZA");
        }
        let request = serde_json::Value::Array(raw.request.clone()).to_string();
        for secret in [
            "access-after",
            "refresh",
            "client-1",
            "Bearer",
            "Authorization",
        ] {
            assert!(!request.contains(secret), "{secret} in {request}");
        }
        let parsed = parse_bars(raw.format, &raw.pages, &item, Timeframe::OneMinute).unwrap();
        assert_eq!(
            parsed.iter().map(|b| b.time).collect::<Vec<_>>(),
            [start + 60, start + window + 60]
        );
        let read = bars
            .get_bars(&item, Timeframe::OneMinute, start, end)
            .await
            .unwrap();
        assert_eq!(read, parsed);
        let joined = Bytes::from([raw.pages[0].as_ref(), raw.pages[1].as_ref()].concat());
        let again = parse_bars(raw.format, &[joined], &item, Timeframe::OneMinute).unwrap();
        assert_eq!(again, parsed, "a stored body is its pages back to back");
    }

    /// A candle states OHLC and a count of shares, contracts or none (an index);
    /// no class's bar states a vwap or a trade count. The option and index
    /// frames are written to the tools' `outputSchema` keys (not captured).
    #[test]
    fn each_classs_bars_fill_what_facts_declares() {
        use crate::source::tests::holds;
        use taji_plugin::vendor::brokerage::DataProduct::Bars;
        let tool = |data: serde_json::Value| {
            Bytes::from(
                serde_json::json!({"result": {"structuredContent": {"data": data}}}).to_string(),
            )
        };
        let bar = |suffix: &str, volume: Option<u64>| {
            let mut bar = serde_json::json!({"begins_at": "2026-09-24T13:30:00Z"});
            for (side, price) in [
                ("open", "1.30"),
                ("high", "1.35"),
                ("low", "1.25"),
                ("close", "1.30"),
            ] {
                bar[format!("{side}_{suffix}")] = price.into();
            }
            bar["volume"] = volume.map_or(serde_json::Value::Null, Into::into);
            bar["interpolated"] = false.into();
            bar
        };
        let frames = [
            (
                "equity:ZZA",
                Bytes::from(zza_frame(1_790_208_060, "10.25").to_string()),
            ),
            (
                "option:ZZA260116C00012500",
                tool(
                    serde_json::json!({"results": [{"symbol": "ZZA260116C00012500",
                    "interval": "minute", "bounds": "regular", "bars": [bar("price", Some(4))]}]}),
                ),
            ),
            (
                "index:$SPX",
                tool(
                    serde_json::json!({"results": [{"symbol": "SPX", "interval": "minute",
                    "bounds": "regular", "bars": [bar("value", None)]}]}),
                ),
            ),
        ];
        for (item, page) in frames {
            let item = it(item);
            let bars = parse_bars(BARS_FORMAT, &[page], &item, Timeframe::OneMinute).unwrap();
            assert_eq!(bars.len(), 1, "{item}");
            holds(item.class().unwrap(), Bars, &bars);
        }
    }

    #[test]
    fn parse_bars_refuses_a_format_it_does_not_read_and_a_frame_it_cannot() {
        let item = it("equity:ZZA");
        let page = [Bytes::from(zza_frame(1_790_208_060, "10.25").to_string())];
        assert!(parse_bars("alpaca.bars.v1", &page, &item, Timeframe::OneMinute).is_err());
        assert_eq!(
            parse_bars(BARS_FORMAT, &page, &item, Timeframe::OneMinute)
                .unwrap()
                .len(),
            1
        );
        // A session's 4h bar opens at 04:00 ET, 09:00Z in winter: off the UTC grid.
        let winter = [Bytes::from(zza_frame(1_767_344_400, "10.25").to_string())];
        assert_eq!(
            parse_bars(BARS_FORMAT, &winter, &item, Timeframe::FourHour)
                .unwrap()
                .len(),
            1
        );
        assert!(
            parse_bars(
                BARS_FORMAT,
                &[Bytes::from_static(b"<html>")],
                &item,
                Timeframe::OneMinute
            )
            .is_err()
        );
        assert!(
            parse_bars(
                BARS_FORMAT,
                &page,
                &it("crypto:BTC/USD"),
                Timeframe::OneMinute
            )
            .is_err()
        );
    }
}
