//! `HistoricalData` — REST surface for batch / on-demand market data.
//!
//! Stateless, request-response. Distinct from `LiveStream` (WS lifecycle).
//! Pipeline orchestration depends on `dyn HistoricalData` to fetch nightly
//! Parquet inputs; the chart engine reaches through `MarketData` (the
//! sealed supertrait of `HistoricalData + LiveStream`) when it needs
//! either surface, but narrows to `dyn HistoricalData` at sites that don't
//! need live streaming.

use std::future::Future;
use std::pin::Pin;

use bytes::Bytes;
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use taji_types::{Adjustment, OHLCV, Timeframe};

use crate::Subject;
use crate::capabilities::EquitySession;
use crate::error::BrokerageError;
use crate::trade::Trade;

/// What [`HistoricalData::get_bars_many`] answers: at most one entry per
/// requested item, each by its index in the ask, in the requested order.
pub type ManyBars<'a> =
    Pin<Box<dyn Future<Output = Result<Vec<(usize, Vec<OHLCV>)>, BrokerageError>> + Send + 'a>>;

/// A vendor's answer as it first entered Rust: what a pull stores, parsed by
/// `format` with no client, key or socket.
#[derive(Debug, Clone)]
pub struct Raw {
    /// The parser and its version.
    pub format: &'static str,
    /// One `{method, url, params}` per vendor call, in order; never a key or an
    /// auth header.
    pub request: Vec<serde_json::Value>,
    /// The answers, in order.
    pub pages: Vec<Bytes>,
}

/// What [`HistoricalData::get_bars_session_raw`] answers.
pub type RawBars<'a> = Pin<Box<dyn Future<Output = Result<Raw, BrokerageError>> + Send + 'a>>;

/// What [`HistoricalData::get_bars_many_raw`] answers: at most one entry per
/// requested item, each by its index in the ask.
pub type ManyRaw<'a> =
    Pin<Box<dyn Future<Output = Result<Vec<(usize, Raw)>, BrokerageError>> + Send + 'a>>;

/// [`HistoricalData::reach_share`] where the provider holds no budget to
/// derive one from: a reach's chunks in flight at once.
pub const REACH_SHARE: usize = 9;

/// A reach's share of a per-minute `quota`: a tenth of it.
#[must_use]
pub fn minute_share(quota: u32) -> usize {
    usize::try_from(quota / 10).unwrap_or(usize::MAX).max(1)
}

/// REST historical-fetch + metadata surface.
///
/// All `OHLCV` bars returned by `get_bars` MUST satisfy
/// `b.is_canonical(timeframe)` — bar times are UTC seconds aligned to the
/// canonical period boundary. Implementations normalize at the adapter
/// boundary; see `taji_types::enforce_canonical`.
///
/// Every method takes the typed item; each provider spells it in its own
/// symbology, refusing an item it has no spelling for.
pub trait HistoricalData: Send + Sync {
    /// Fetch historical OHLCV bars for `item` over `[start, end)`.
    /// `start` and `end` are Unix seconds.
    fn get_bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>>;

    /// Fetch historical bars at an explicit price-adjustment basis.
    ///
    /// The default delegates to [`get_bars`](Self::get_bars) ONLY for the
    /// pipeline's canonical `SplitSpinoff` basis; a provider that cannot
    /// honor a `Raw`/`Split` request loud-fails (`Provider` error) rather
    /// than silently returning the wrong adjustment. A silent wrong basis
    /// would corrupt the cross-vintage `F_auth = split/raw` factor used by
    /// the pre-2016 boundary re-adjustment, so the contract is fail-closed.
    fn get_bars_adjusted(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>> {
        match adjustment {
            Adjustment::SplitSpinoff => self.get_bars(item, timeframe, start, end),
            other => Box::pin(async move {
                Err(BrokerageError::Provider(format!(
                    "provider does not support adjustment basis {other:?}; only SplitSpinoff"
                )))
            }),
        }
    }

    /// Intraday bars of one equity `session` alone. Regular is
    /// [`get_bars_adjusted`](Self::get_bars_adjusted); a provider with a tape or
    /// template for another session overrides, and every other refuses.
    fn get_bars_session(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
        session: EquitySession,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>> {
        match session {
            EquitySession::Regular => {
                self.get_bars_adjusted(item, timeframe, start, end, adjustment)
            }
            other => Box::pin(async move { Err(unserved_session(other)) }),
        }
    }

    /// [`get_bars_session`](Self::get_bars_session)'s answer raw, `None` where the
    /// provider does not offer it.
    fn get_bars_session_raw(
        &self,
        _item: &Subject,
        _timeframe: Timeframe,
        _start: i64,
        _end: i64,
        _adjustment: Adjustment,
        _session: EquitySession,
    ) -> Option<RawBars<'_>> {
        None
    }

    /// How many symbols this provider takes in ONE bars call. 1 is one call
    /// per name, which is what every REST endpoint here did before the
    /// population plane; a provider whose wire takes a list says so, and the
    /// caller batches against it.
    fn batch(&self) -> usize {
        1
    }

    /// Bars for MANY items, at most one entry per requested item, by its index
    /// in `items`, in the requested order. `items.len()` is at or under
    /// [`batch`](Self::batch). A provider may omit an item its batch wire does
    /// not take; the caller reads an omitted one alone.
    ///
    /// The default is one [`get_bars_adjusted`](Self::get_bars_adjusted) per
    /// name, so a provider with no batch wire is correct without overriding
    /// anything. A name the vendor does not carry is that name's own
    /// `BrokerageError`, which the caller decides what to do with — the whole
    /// batch is never failed for one symbol by an override that can tell them
    /// apart.
    fn get_bars_many<'a>(
        &'a self,
        items: &'a [Subject],
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
    ) -> ManyBars<'a> {
        Box::pin(async move {
            let mut out = Vec::with_capacity(items.len());
            for (i, item) in items.iter().enumerate() {
                let bars = self
                    .get_bars_adjusted(item, timeframe, start, end, adjustment)
                    .await?;
                out.push((i, bars));
            }
            Ok(out)
        })
    }

    /// [`get_bars_many`](Self::get_bars_many)'s answer raw, `None` where the
    /// provider does not offer it. An entry's pages hold that item alone, so one
    /// batch never stores a page once per name.
    fn get_bars_many_raw<'a>(
        &'a self,
        _items: &'a [Subject],
        _timeframe: Timeframe,
        _start: i64,
        _end: i64,
        _adjustment: Adjustment,
    ) -> Option<ManyRaw<'a>> {
        None
    }

    /// The most bar requests one scroll-back reach of `item` sends this
    /// provider at once, off the budget it holds.
    fn reach_share(&self, _item: &Subject) -> usize {
        REACH_SHARE
    }

    /// The price of `get_bars(item, timeframe, start, end)` in USD before it is made. Free providers
    /// keep the default. A metered one asks its vendor; the budget gate reads this, never the bill.
    fn fetch_cost(
        &self,
        _item: &Subject,
        _timeframe: Timeframe,
        _start: i64,
        _end: i64,
    ) -> Pin<Box<dyn Future<Output = Result<Decimal, BrokerageError>> + Send + '_>> {
        Box::pin(async { Ok(Decimal::ZERO) })
    }

    /// Whether the vendor lists `item`, asked where its bars came back
    /// empty: a vendor that answers an unknown symbol as an empty span
    /// says here which it was. `None` where it cannot say.
    fn listed(&self, _item: &Subject) -> Pin<Box<dyn Future<Output = Option<bool>> + Send + '_>> {
        Box::pin(async { None })
    }

    /// Fetch raw trade prints over `[start, end)`. Used by the dark-pool
    /// VWAP pipeline (filter by exchange code 'D' for FINRA ADF prints).
    ///
    /// Default impl returns `Provider("not supported")` for providers that
    /// don't surface tick data.
    fn fetch_trades(
        &self,
        _item: &Subject,
        _start: DateTime<Utc>,
        _end: DateTime<Utc>,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<Trade>, BrokerageError>> + Send + '_>> {
        Box::pin(async {
            Err(BrokerageError::Provider(
                "provider does not surface tick-level trade data".into(),
            ))
        })
    }
}

/// The refusal for a 1h or 4h read on a `session` whose bars this provider
/// counts on another grid than Taji's: the hub folds the tier from 30m.
#[must_use]
pub fn unserved_tier(timeframe: Timeframe, session: EquitySession) -> BrokerageError {
    BrokerageError::Unsupported(format!(
        "provider's {timeframe:?} bars on the {} session start off Taji's grid; fold from 30m",
        session.wire()
    ))
}

/// The refusal a provider without `session`'s bars answers.
#[must_use]
pub fn unserved_session(session: EquitySession) -> BrokerageError {
    BrokerageError::Unsupported(format!(
        "provider does not serve {} session bars",
        session.wire()
    ))
}
