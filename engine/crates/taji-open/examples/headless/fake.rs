//! The source `fake`, seated on no key: one equity, [`SYMBOL`], a 1m bar each
//! minute of each session's regular hours and a daily bar each session day,
//! every price [`price`] of its open, and a quote now at [`QUOTE`], above
//! every bar so a fill says which priced it; [`book`] serves its depth and
//! trades, [`chains`] its option chain, [`filings`] its filings,
//! fundamentals, news, earnings, IPO and economic-calendar rows, [`reference`]
//! its reference and tick rows, [`crate::live`] each live product.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use rust_decimal::Decimal;
use serde_json::Value;
use taji_plugin::Cx;
use taji_plugin::vendor::brokerage::chain::ChainRow;
use taji_plugin::vendor::brokerage::data_request::{CostClass, ProviderCap};
use taji_plugin::vendor::brokerage::reference::FundamentalKind;
use taji_plugin::vendor::brokerage::reference::details::Row as Details;
use taji_plugin::vendor::brokerage::traits::HistoricalData;
use taji_plugin::vendor::brokerage::{
    BrokerageError, DataProduct, InstrumentClass, Interval, ProviderId, Subject, calendar,
};
use taji_plugin::vendor::releases::Role;
use taji_plugin::vendor::types::{Adjustment, OHLCV, Timeframe};
use taji_plugin::vendor::{
    Facts, Pair, Plan, Seated, Source, Span, TickAsk, TickTx, Unit, VendorError, Words, ticks,
};
use taji_plugin::{Build, Manifest};
use tokio::task::AbortHandle;

use crate::{book, chains, filings, reference};

pub const ID: &str = "fake";
pub const SYMBOL: &str = "FAKE";
/// Bid, ask and last, in cents.
pub const QUOTE: [i64; 3] = [10_110, 10_120, 10_115];

#[derive(Default)]
pub struct Fake;

impl taji_plugin::Plugin for Fake {
    fn manifest(&self) -> Manifest {
        Manifest::parse(include_str!("taji-plugin.toml"))
    }

    fn build(&self, b: &mut Build) {
        b.source(|| Market);
    }
}

pub fn provider() -> ProviderId {
    ProviderId::register(ID).expect("a provider id")
}

/// The bar opening at `t`: open 100 plus its minute of the hour in cents, a
/// close a cent up, five cents either way, 1000 shares.
pub fn price(t: i64) -> OHLCV {
    let open = Decimal::new(10_000 + t.div_euclid(60).rem_euclid(60), 2);
    let cents = |c| Decimal::new(c, 2);
    OHLCV {
        time: t,
        open,
        high: open + cents(5),
        low: open - cents(5),
        close: open + cents(1),
        volume: Decimal::from(1000),
        ..OHLCV::default()
    }
}

/// [`SYMBOL`]'s bars at `timeframe` opening in `[start, end)`.
fn bars(
    item: &Subject,
    timeframe: Timeframe,
    start: i64,
    end: i64,
) -> Result<Vec<OHLCV>, BrokerageError> {
    if item.class() != Some(InstrumentClass::Equity) || item.key() != SYMBOL {
        return Err(BrokerageError::NotFound(format!(
            "fake lists {SYMBOL} alone, not {item}"
        )));
    }
    let day = |t: i64| {
        jiff::Timestamp::from_second(t)
            .expect("a second in range")
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .date()
    };
    let (mut date, last) = (day(start), day(end));
    let mut out = Vec::new();
    while date <= last {
        let (open, close) = (
            calendar::session_open_utc(date),
            calendar::session_end_utc(date),
        );
        if let (Some(open), Some(close)) = (open, close) {
            let opens: Vec<i64> = match timeframe {
                Timeframe::OneMinute => (open.as_second()..close.as_second()).step_by(60).collect(),
                Timeframe::Daily => vec![open.as_second().div_euclid(86_400) * 86_400],
                other => {
                    return Err(BrokerageError::Unsupported(format!(
                        "fake serves 1m and D, not {other:?}"
                    )));
                }
            };
            out.extend(
                opens
                    .into_iter()
                    .filter(|t| (start..end).contains(t))
                    .map(price),
            );
        }
        date = date.tomorrow().expect("a date in range");
    }
    Ok(out)
}

static CAP: ProviderCap = ProviderCap {
    classes: &[InstrumentClass::Equity],
    intervals: &[Interval::OneMinute, Interval::Daily],
    first: &[],
    narrowed: &[],
    depth: &[],
    adjustments: &[
        Adjustment::Raw,
        Adjustment::Split,
        Adjustment::SplitSpinoff,
        Adjustment::SplitDividendSpinoff,
    ],
    volumeless: &[],
    cost: CostClass::Free,
    rate_per_min: 60,
    native: &[],
    clip_s: &[],
    basisless: false,
    forms_day: false,
};

static FACTS: Facts = Facts {
    id: ID,
    seat: taji_plugin::vendor::Seat::Keyless,
    reads: &[
        (InstrumentClass::Equity, DataProduct::Bars, Span::History),
        (InstrumentClass::Equity, DataProduct::Bars, Span::Live),
        (InstrumentClass::Equity, DataProduct::Quotes, Span::Now),
        (InstrumentClass::Equity, DataProduct::Quotes, Span::Live),
        (InstrumentClass::Equity, DataProduct::Trades, Span::Live),
        (InstrumentClass::Equity, DataProduct::Depth, Span::Live),
        (InstrumentClass::Equity, DataProduct::Status, Span::Live),
        (InstrumentClass::Equity, DataProduct::Imbalance, Span::Live),
        (InstrumentClass::Equity, DataProduct::Statistics, Span::Live),
        (InstrumentClass::Equity, DataProduct::Trades, Span::History),
        (InstrumentClass::Equity, DataProduct::Depth, Span::History),
        (
            InstrumentClass::Equity,
            DataProduct::Instrument,
            Span::History,
        ),
        (InstrumentClass::Equity, DataProduct::Search, Span::History),
        (
            InstrumentClass::Equity,
            DataProduct::Screener,
            Span::History,
        ),
        (InstrumentClass::Equity, DataProduct::Status, Span::History),
        (
            InstrumentClass::Equity,
            DataProduct::Statistics,
            Span::History,
        ),
        (
            InstrumentClass::Equity,
            DataProduct::Imbalance,
            Span::History,
        ),
        (InstrumentClass::Option, DataProduct::Chains, Span::History),
        (InstrumentClass::Option, DataProduct::Quotes, Span::Now),
        (InstrumentClass::Equity, DataProduct::Filings, Span::History),
        (
            InstrumentClass::Equity,
            DataProduct::FilingSections,
            Span::History,
        ),
        (
            InstrumentClass::Equity,
            DataProduct::Fundamentals,
            Span::History,
        ),
        (
            InstrumentClass::Equity,
            DataProduct::ExecutiveComp,
            Span::History,
        ),
        (
            InstrumentClass::Equity,
            DataProduct::InsiderTrades,
            Span::History,
        ),
        (
            InstrumentClass::Equity,
            DataProduct::OwnershipStakes,
            Span::History,
        ),
        (
            InstrumentClass::Equity,
            DataProduct::Holdings,
            Span::History,
        ),
        (InstrumentClass::Equity, DataProduct::News, Span::History),
        (
            InstrumentClass::Equity,
            DataProduct::Earnings,
            Span::History,
        ),
        (
            InstrumentClass::Equity,
            DataProduct::CorporateActions,
            Span::History,
        ),
        (InstrumentClass::Equity, DataProduct::Ipos, Span::History),
    ],
    unclassed: &[
        (DataProduct::Ipos, Span::History),
        (DataProduct::Economic, Span::History),
    ],
    words: &[
        (DataProduct::Fundamentals, Span::History, "kind"),
        (DataProduct::Screener, Span::History, "scan"),
    ],
    own_details: true,
    kinds: &[FundamentalKind::Income],
    releases: Some(Role::Calendar(&[])),
    permits: 4,
    bars_cap: Some(&CAP),
    rows: filings::rows,
    ..Facts::NONE
};

struct Bars;

impl HistoricalData for Bars {
    fn get_bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>> {
        let bars = bars(item, timeframe, start, end);
        Box::pin(async move { bars })
    }

    /// The fake has no corporate actions, so every basis is the same bars.
    fn get_bars_adjusted(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        _adjustment: Adjustment,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>> {
        self.get_bars(item, timeframe, start, end)
    }
}

struct Market;

#[taji_plugin::async_trait]
impl Source for Market {
    fn facts(&self) -> &'static Facts {
        &FACTS
    }

    fn seat(&self, _cx: &Cx) -> Option<Seated> {
        Some(Seated {
            history: Some(Arc::new(Bars)),
            live: Some(Arc::new(crate::live::Bars::default())),
            kept: true,
        })
    }

    async fn probe(&self, _cx: &Cx) -> Option<Plan> {
        None
    }

    async fn quote(
        &self,
        _cx: &Cx,
        item: &Subject,
        _words: &Words,
        now: i64,
    ) -> Result<Pair, VendorError> {
        if item.class() != Some(InstrumentClass::Equity) || item.key() != SYMBOL {
            return Err(VendorError::NoSource(format!(
                "fake quotes {SYMBOL} alone, not {item}"
            )));
        }
        let of = (SYMBOL, InstrumentClass::Equity, provider());
        let [bid, ask, last] = QUOTE.map(|c| Decimal::new(c, 2));
        let quote = ticks::quote_tick(
            of,
            [Some(bid), Some(ask), None, None],
            (Some(now), now),
            Some(false),
        );
        let trade = ticks::trade_tick(of, (last, None), (Some(now), now), Some(false));
        Ok((quote, trade))
    }

    async fn details(&self, _cx: &Cx, _item: &Subject, _now: i64) -> Result<Vec<Details>, String> {
        Ok(vec![reference::details()])
    }

    async fn read(&self, _cx: &Cx, ask: &Unit) -> Result<Value, VendorError> {
        match ask.product {
            DataProduct::Chains => chains::read(ask),
            p if reference::SERVES.contains(&p) => reference::read(ask),
            _ => filings::read(ask).unwrap_or_else(|| book::read(ask)),
        }
    }

    async fn quote_legs(
        &self,
        _cx: &Cx,
        rows: &mut [ChainRow],
    ) -> Result<Option<&'static str>, VendorError> {
        chains::quote_legs(rows);
        Ok(None)
    }

    fn open_ticks(&self, cx: &Cx, ask: &TickAsk, tx: TickTx) -> Result<AbortHandle, VendorError> {
        crate::live::open_ticks(cx, ask, tx)
    }
}
