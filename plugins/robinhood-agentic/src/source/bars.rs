//! The bars client [`Source::history`](taji_plugin::vendor::Source::history) hands the hub: a future's or a pair's
//! 1m bars off the Legend window's chart where it runs, every other ask [`RhAgenticBars`] (MCP `get_*_historicals`).

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use taji_plugin::vendor::brokerage::traits::{LiveStream, ManyBars, ManyRaw, RawBars};
use taji_plugin::vendor::brokerage::{
    BrokerageError, DataProduct, EquitySession, HistoricalData, InstrumentClass, Subject,
};
use taji_plugin::vendor::types::{Adjustment, OHLCV, Timeframe};

use super::FACTS;
use crate::mcp::history::RhAgenticBars;
use crate::window::Shared;
use crate::window::stream::HISTORY_WAIT;

type Bars<'a> = Pin<Box<dyn Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + 'a>>;

pub(super) struct WindowBars {
    pub(super) mcp: RhAgenticBars,
    pub(super) window: Option<Arc<Shared>>,
}

impl WindowBars {
    /// The window, where `item` at `timeframe` is its chart's to answer.
    fn windowed(&self, item: &Subject, timeframe: Timeframe) -> Option<&Arc<Shared>> {
        let charted = matches!(
            item.class(),
            Some(InstrumentClass::Future | InstrumentClass::Crypto)
        );
        self.window
            .as_ref()
            .filter(|_| charted && timeframe == Timeframe::OneMinute)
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
            if let Some(window) = window
                && let Some(bars) = carried_bars(window, &item, start, end).await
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

/// The 1m bars of a future or a pair the window's chart carries in `[from, to)`, as its deep series holds them: at
/// once where carried, else a bars need of the chart's under `class_capacity`, awaited for at most [`HISTORY_WAIT`]
/// and refused then with the chart's cause; refused at once with its down sentence while the window is not ready.
/// Each refusal is [`BrokerageError::Unsupported`], the hub's no source (`RobinhoodAgentic::error`). None while the
/// window has no stream or for a symbol it cannot chart.
async fn carried_bars(
    shared: &Shared,
    item: &Subject,
    from: i64,
    to: i64,
) -> Option<Result<Vec<OHLCV>, BrokerageError>> {
    let window = shared.stream()?;
    let class = item.class()?;
    let symbol = crate::window::stream::spell(item).ok()?;
    let (from, to) = (Some(from), Some(to));
    let carried = window.history(item, from, to).is_some();
    if !carried && !shared.ready() {
        let down = shared.down().map(|down| down.reason);
        return Some(Err(BrokerageError::Unsupported(
            down.unwrap_or_else(|| "Robinhood Legend is off".into()),
        )));
    }
    let refused = |otherwise: String| {
        BrokerageError::Unsupported(shared.why(DataProduct::Bars, &symbol).unwrap_or(otherwise))
    };
    let shown = symbol.split(':').next().unwrap_or(&symbol);
    let by = tokio::time::Instant::now() + HISTORY_WAIT;
    let capacity = (FACTS.class_capacity.iter())
        .find(|&&(c, product, _)| c == class && product == DataProduct::Bars)
        .map_or(usize::MAX, |&(_, _, n)| n);
    if !carried && !window.need(&symbol, by, capacity) {
        return Some(Err(refused(format!(
            "Robinhood Legend's chart carries {capacity} {} at most",
            if class == InstrumentClass::Future {
                "futures"
            } else {
                "pairs"
            }
        ))));
    }
    Some(window.history_by(item, from, to, by).await.ok_or_else(|| {
        refused(window.ended(item).unwrap_or_else(|| {
            format!("Robinhood Legend's chart did not load {shown}'s history in 15 s")
        }))
    }))
}
