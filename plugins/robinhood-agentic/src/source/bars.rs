//! The bars client [`Source::history`](taji_plugin::vendor::Source::history) hands the hub: a future's or a pair's
//! bars at each hub interval off the Legend window's chart where it runs, every other ask [`RhAgenticBars`] (MCP
//! `get_*_historicals`).

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use rust_decimal::Decimal;
use taji_plugin::vendor::brokerage::data_request::Interval;
use taji_plugin::vendor::brokerage::traits::{LiveStream, ManyBars, ManyRaw, RawBars};
use taji_plugin::vendor::brokerage::{
    BrokerageError, DataProduct, EquitySession, HistoricalData, InstrumentClass, Subject,
};
use taji_plugin::vendor::types::{Adjustment, OHLCV, Timeframe};

use super::FACTS;
use crate::mcp::history::RhAgenticBars;
use crate::window::Shared;
use crate::window::stream::{HISTORY_WAIT, INTERVAL_WAIT};

type Bars<'a> = Pin<Box<dyn Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + 'a>>;

pub(super) struct WindowBars {
    pub(super) mcp: RhAgenticBars,
    pub(super) window: Option<Arc<Shared>>,
}

impl WindowBars {
    /// The window and the chart's interval, where `item` at `timeframe` is its chart's to answer: a future's or a
    /// pair's at a hub interval.
    fn windowed(&self, item: &Subject, timeframe: Timeframe) -> Option<(&Arc<Shared>, Interval)> {
        let charted = matches!(
            item.class(),
            Some(InstrumentClass::Future | InstrumentClass::Crypto)
        );
        let interval = Interval::ALL
            .into_iter()
            .find(|i| i.timeframe() == timeframe)?;
        Some((self.window.as_ref().filter(|_| charted)?, interval))
    }

    /// [`carried_bars`] where the window answers, else `mcp`.
    fn either<'a>(
        &'a self,
        item: &Subject,
        timeframe: Timeframe,
        (start, end): (i64, i64),
        mcp: impl FnOnce(Subject) -> Bars<'a> + Send + 'a,
    ) -> Bars<'a> {
        let item = item.clone();
        let window = self.windowed(&item, timeframe);
        Box::pin(async move {
            if let Some((window, interval)) = window
                && let Some(bars) =
                    carried_bars(window, &item, (DataProduct::Bars, interval), start, end).await
            {
                return bars;
            }
            mcp(item).await
        })
    }
}

impl HistoricalData for WindowBars {
    fn batch(&self) -> usize {
        self.mcp.batch()
    }

    fn reach_share(&self, item: &Subject) -> usize {
        self.mcp.reach_share(item)
    }

    fn get_bars_many<'a>(
        &'a self,
        items: &'a [Subject],
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
    ) -> ManyBars<'a> {
        self.mcp
            .get_bars_many(items, timeframe, start, end, adjustment)
    }

    fn get_bars_many_raw<'a>(
        &'a self,
        items: &'a [Subject],
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
    ) -> Option<ManyRaw<'a>> {
        self.mcp
            .get_bars_many_raw(items, timeframe, start, end, adjustment)
    }

    fn get_bars(&self, item: &Subject, timeframe: Timeframe, start: i64, end: i64) -> Bars<'_> {
        self.either(item, timeframe, (start, end), move |item| {
            Box::pin(async move { self.mcp.get_bars(&item, timeframe, start, end).await })
        })
    }

    fn get_bars_session(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
        session: EquitySession,
    ) -> Bars<'_> {
        self.either(item, timeframe, (start, end), move |item| {
            Box::pin(async move {
                (self.mcp)
                    .get_bars_session(&item, timeframe, start, end, adjustment, session)
                    .await
            })
        })
    }

    /// None where the window answers: its bars are no tool's frame, so the hub asks [`Self::get_bars_session`].
    fn get_bars_session_raw(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
        session: EquitySession,
    ) -> Option<RawBars<'_>> {
        if self.windowed(item, timeframe).is_some() {
            return None;
        }
        self.mcp
            .get_bars_session_raw(item, timeframe, start, end, adjustment, session)
    }

    fn listed(&self, item: &Subject) -> Pin<Box<dyn Future<Output = Option<bool>> + Send + '_>> {
        self.mcp.listed(item)
    }
}

/// The bars of a future or a pair, or (`product` statistics) an equity's daily bars, a window's chart carries at
/// `interval` in `[from, to)`, as its deep series holds them: at once where carried, else a need of a chart's under
/// `class_capacity` for `(class, product)` and a read at that interval
/// ([`WindowStream::read`](crate::window::stream::WindowStream::read), which passes it over while no chart can take
/// it), awaited for at most [`HISTORY_WAIT`] at 1m and [`INTERVAL_WAIT`] at another, and refused then with the
/// chart's cause; refused at once with its down sentence while the window is not ready. Each refusal is
/// [`BrokerageError::Unsupported`], the hub's no source (`RobinhoodAgentic::error`). None while the window has no
/// stream or for a symbol it cannot chart.
async fn carried_bars(
    shared: &Shared,
    item: &Subject,
    (product, interval): (DataProduct, Interval),
    from: i64,
    to: i64,
) -> Option<Result<Vec<OHLCV>, BrokerageError>> {
    let window = shared.stream()?;
    let class = item.class()?;
    let symbol = crate::window::stream::spell(item).ok()?;
    let range = (Some(from), Some(to));
    let carried = window.history(item, interval, range.0, range.1).is_some();
    if !carried && !shared.ready() {
        let down = shared.down().map(|down| down.reason);
        return Some(Err(BrokerageError::Unsupported(
            down.unwrap_or_else(|| "Robinhood Legend is off".into()),
        )));
    }
    let _reading = match carried {
        true => None,
        false => match window.read(interval) {
            Ok(reading) => Some(reading),
            Err(why) => return Some(Err(BrokerageError::Unsupported(why))),
        },
    };
    // A carried symbol's own refusal is none, but a capped or hidden window makes no interval reload either.
    let refused = |otherwise: String| {
        BrokerageError::Unsupported(
            (shared.why(product, &symbol))
                .or_else(|| {
                    (interval != Interval::OneMinute)
                        .then(|| shared.blocked())
                        .flatten()
                })
                .unwrap_or(otherwise),
        )
    };
    let shown = symbol.split(':').next().unwrap_or(&symbol);
    let wait = match interval {
        Interval::OneMinute => HISTORY_WAIT,
        _ => INTERVAL_WAIT,
    };
    let by = tokio::time::Instant::now() + wait;
    let capacity = (FACTS.class_capacity.iter())
        .find(|&&(c, p, _)| c == class && p == product)
        .map_or(usize::MAX, |&(_, _, n)| n);
    if !carried && !window.need(&symbol, interval, by, capacity) {
        return Some(Err(refused(format!(
            "Robinhood Legend's charts carry {capacity} {} at most",
            match (class, capacity) {
                (InstrumentClass::Future, 1) => "future",
                (InstrumentClass::Future, _) => "futures",
                (InstrumentClass::Equity, 1) => "equity",
                (InstrumentClass::Equity, _) => "equities",
                (_, 1) => "pair",
                _ => "pairs",
            }
        ))));
    }
    Some(
        window
            .history_by(item, interval, range, by)
            .await
            .ok_or_else(|| {
                refused(window.ended(item).unwrap_or_else(|| {
                    format!(
                        "Robinhood Legend's chart did not load {shown}'s {} history in {} s",
                        interval.wire(),
                        wait.as_secs()
                    )
                }))
            }),
    )
}

/// An equity's implied volatility by day in `[from, to)` UTC seconds, off the window's `{=d}` chart, whose `Candle`
/// rows state it ([`carried_bars`], its need counted under `(Equity, Statistics)`): the day's start and figure, oldest
/// first. Refused as [`BrokerageError::Unsupported`] where the window cannot answer.
pub(super) async fn daily_iv(
    shared: &Shared,
    item: &Subject,
    (from, to): (i64, i64),
) -> Result<Vec<(i64, Decimal)>, BrokerageError> {
    let off = || BrokerageError::Unsupported("Robinhood Legend is off".into());
    let interval = Interval::Daily;
    carried_bars(shared, item, (DataProduct::Statistics, interval), from, to)
        .await
        .ok_or_else(off)??;
    let window = shared.stream().ok_or_else(off)?;
    Ok(window.implied(item, interval, Some(from), Some(to)))
}
