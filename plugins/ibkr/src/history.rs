//! Equity and option bars off `reqHistoricalData`: TRADES, split-adjusted
//! (IB's TRADES bars adjust splits and not dividends), in the regular, extended
//! or `24h` session (an option: regular or extended, TRADES alone; a
//! future: raw TRADES on IB's extended hours, Globex being its one session;
//! a crypto pair: raw AGGTRADES on extended hours, IB's dated day uncut; a
//! currency pair: raw MIDPOINT (IB lists no TRADES for forex), volume 0; an
//! index: raw TRADES on regular hours; an option's or future option's daily
//! bar is its RTH hours folded).
//! One request covers the longest duration IB's step-size table allows the bar
//! size, and a span pages backward from its end. Daily `ADJUSTED_LAST`
//! (splits and dividends) and a continuous future are one window ending now:
//! IB takes no end date for either.
//!
//! What a pull keeps ([`BARS_FORMAT`]) is one JSON [`BarPage`] per request, in
//! order: the decoded frames, read back by [`parse_bars`] with no socket.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use ibapi::contracts::Contract;
use ibapi::market_data::TradingHours;
use ibapi::market_data::historical::{
    Bar, BarSize, BarTimestamp, Duration as IbDuration, WhatToShow,
};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::queue::{Basis, LimitKind, Spend};
use taji_plugin::vendor::brokerage::traits::{Raw, RawBars};
use taji_plugin::vendor::brokerage::{
    BrokerageError, EquitySession, HistoricalData, Instrument, InstrumentClass, Subject,
};
use taji_plugin::vendor::types::{Adjustment, OHLCV, Timeframe, enforce_canonical, px};
use time::OffsetDateTime;

use crate::contract::Resolver;
use crate::{IbkrError, Tws};

type Fut<'a, T> = Pin<Box<dyn Future<Output = Result<T, BrokerageError>> + Send + 'a>>;

/// At most this many history requests on one contract in [`BURST`]: IB's
/// limit is fewer than six (`plugins/ibkr/README.md`).
const PER_CONTRACT: usize = 5;
const BURST: Duration = Duration::from_secs(2);
/// At most this many history requests in [`WINDOW`] (IB's small-bar rule,
/// held for every size here).
const PER_WINDOW: usize = 60;
const WINDOW: Duration = Duration::from_secs(600);
/// IB refuses an identical history request inside this span.
const IDENTICAL: Duration = Duration::from_secs(15);

/// A bar size's request and how far back one request reaches, in seconds.
fn step(timeframe: Timeframe) -> Result<(BarSize, IbDuration, i64), BrokerageError> {
    match timeframe {
        // IB's step table: 1 sec bars ask 1,800 S at most.
        Timeframe::OneSecond => Ok((BarSize::Sec, IbDuration::seconds(1_800), 1_800)),
        Timeframe::OneMinute => Ok((BarSize::Min, IbDuration::days(1), 86_400)),
        Timeframe::FiveMinute => Ok((BarSize::Min5, IbDuration::weeks(1), 7 * 86_400)),
        Timeframe::ThirtyMinute => Ok((BarSize::Min30, IbDuration::months(1), 30 * 86_400)),
        Timeframe::OneHour => Ok((BarSize::Hour, IbDuration::months(1), 30 * 86_400)),
        Timeframe::Daily => Ok((BarSize::Day, IbDuration::years(1), 366 * 86_400)),
        other => Err(BrokerageError::Unsupported(format!(
            "ibkr serves 1s, 1m, 5m, 30m, 1h and daily bars, not {other:?}"
        ))),
    }
}

/// IB's hour counts from the session's open and its 4h from no grid of Taji's
/// (`plugins/ibkr/README.md` Tiers): only an extended equity's (04:00) and a
/// future's (Globex 18:00) hour start where Taji's do; any other is refused,
/// for the hub to fold from 30m.
fn on_grid(
    class: InstrumentClass,
    timeframe: Timeframe,
    session: EquitySession,
) -> Result<(), BrokerageError> {
    let served = match timeframe {
        Timeframe::OneHour => match class {
            InstrumentClass::Equity => session == EquitySession::Extended,
            InstrumentClass::Future => true,
            _ => false,
        },
        Timeframe::FourHour => false,
        _ => true,
    };
    if served {
        Ok(())
    } else {
        Err(taji_plugin::vendor::brokerage::unserved_tier(
            timeframe, session,
        ))
    }
}

const DAY: i64 = 86_400;
const YEAR: i64 = 365 * DAY;

/// The parser of a pull's frames, and its version.
pub const BARS_FORMAT: &str = "ibkr.bars.v1";

/// A [`Bar`] as a pull keeps it, its stamp UTC seconds ([`Bar`]'s own serde
/// follows `time`'s feature flags, and a pull is kept forever). A non-finite
/// figure serializes null: a `wap` reads as none, a price refuses the parse.
#[derive(Debug, Serialize, Deserialize)]
struct BarFrame {
    time: i64,
    open: f64,
    high: f64,
    low: f64,
    close: f64,
    volume: f64,
    wap: Option<f64>,
    count: i32,
}

impl From<&Bar> for BarFrame {
    /// A daily bar is its trading date's UTC midnight; an intraday one comes
    /// as epoch seconds, already UTC.
    fn from(bar: &Bar) -> Self {
        let time = match bar.date {
            BarTimestamp::Date(d) => d.midnight().assume_utc().unix_timestamp(),
            BarTimestamp::DateTime(t) => t.unix_timestamp(),
        };
        Self {
            time,
            open: bar.open,
            high: bar.high,
            low: bar.low,
            close: bar.close,
            // IB's -1 where a bar has no trades, as it sent it.
            volume: bar.volume.unwrap_or(-1.0),
            wap: Some(bar.wap.unwrap_or(-1.0)),
            count: bar.count.unwrap_or(-1),
        }
    }
}

/// One request's answer, tagged with the session it was asked in: `24h` stores
/// SMART's extended pages and the `OVERNIGHT` venue's side by side.
#[derive(Debug, Serialize, Deserialize)]
struct BarPage {
    session: String,
    bars: Vec<BarFrame>,
}

/// `frames` of a request on `contract`, as a pull keeps them: its page and its
/// `request` entry, which names no account.
fn kept(
    contract: &Contract,
    session: EquitySession,
    (size, duration, what, hours): (BarSize, IbDuration, WhatToShow, TradingHours),
    end: Option<i64>,
    frames: Vec<BarFrame>,
) -> Result<(Bytes, Value), BrokerageError> {
    let page = BarPage {
        session: session.wire().into(),
        bars: frames,
    };
    let page = serde_json::to_vec(&page)
        .map_err(|e| BrokerageError::Provider(format!("ibkr: a page: {e}")))?;
    let request = json!({
        "method": "reqHistoricalData",
        "url": "tws",
        "params": {
            "conid": contract.contract_id,
            "symbol": contract.symbol.as_str(),
            "local_symbol": contract.local_symbol,
            "security_type": contract
                .security_type
                .as_ref()
                .map(ToString::to_string)
                .unwrap_or_default(),
            "exchange": contract.exchange.as_str(),
            "currency": contract.currency.as_str(),
            "end": end,
            "duration": duration.to_string(),
            "bar_size": size.to_string(),
            "what_to_show": what.to_string(),
            "use_rth": hours == TradingHours::Regular,
        },
    });
    Ok((Bytes::from(page), request))
}

/// IB serves no option daily bars (162 "No data of type EODChart", paper
/// 2026-09-30): an option's day is its RTH hours folded.
fn folds(class: InstrumentClass, timeframe: Timeframe) -> bool {
    timeframe == Timeframe::Daily
        && matches!(
            class,
            InstrumentClass::Option | InstrumentClass::FutureOption
        )
}

/// No equity session applies: Globex, PAXOS's day, an index's own hours.
fn sessionless(class: InstrumentClass) -> bool {
    !matches!(class, InstrumentClass::Equity | InstrumentClass::Option)
}

/// `item`'s bars over `[start, end)` in `pages` of [`BARS_FORMAT`], each cut to
/// its session, a minute in two pages the earlier page's: a live read's and a
/// replay's one parse. A body holds its pages back to back.
///
/// # Errors
/// A format this does not read, an item with no class, a body that is not
/// pages, or a figure that is no number.
pub fn parse_bars(
    format: &str,
    pages: &[Bytes],
    item: &Subject,
    timeframe: Timeframe,
    (start, end): (i64, i64),
) -> Result<Vec<OHLCV>, BrokerageError> {
    if format != BARS_FORMAT {
        return Err(BrokerageError::Provider(format!("ibkr reads no {format}")));
    }
    let class = item
        .class()
        .ok_or_else(|| BrokerageError::Unsupported(format!("ibkr serves no bars on {item}")))?;
    let (coin, fold) = (class == InstrumentClass::Crypto, folds(class, timeframe));
    let mut out: Vec<OHLCV> = Vec::new();
    for body in pages {
        for page in serde_json::Deserializer::from_slice(body).into_iter::<BarPage>() {
            let page =
                page.map_err(|e| BrokerageError::Provider(format!("ibkr bars of {item}: {e}")))?;
            let session = EquitySession::of_wire(&page.session).ok_or_else(|| {
                BrokerageError::Provider(format!("ibkr: session {}", page.session))
            })?;
            let cut = session != EquitySession::Regular && !sessionless(class) && !fold;
            for frame in &page.bars {
                let row = ohlcv(frame, coin)?;
                if (start..end).contains(&row.time) && (!cut || in_session(session, row.time)) {
                    out.push(row);
                }
            }
        }
    }
    out.sort_by_key(|b| b.time);
    out.dedup_by_key(|b| b.time);
    if fold {
        out = taji_plugin::vendor::types::aggregate(&out, Timeframe::Daily);
    }
    enforce_canonical(&mut out, timeframe, "ibkr");
    Ok(out)
}

/// Whether `time` (UTC seconds) lies in `session`'s window on the US equities
/// calendar: `24h` is every instant, pre and post the extended session before
/// the open and from the close.
fn in_session(session: EquitySession, time: i64) -> bool {
    use taji_plugin::vendor::brokerage::calendar::{self, SessionCalendar};
    let Ok(at) = jiff::Timestamp::from_second(time) else {
        return false;
    };
    let now = calendar::equity_session(at);
    match session {
        EquitySession::H24 => true,
        EquitySession::Regular | EquitySession::Extended => now != EquitySession::H24,
        EquitySession::Pre | EquitySession::Post => {
            now == EquitySession::Extended
                && calendar::session_at(SessionCalendar::UsEquities, at)
                    .is_some_and(|s| (at < s.open) == (session == EquitySession::Pre))
        }
    }
}

/// One connection's history pacing, which bar requests, tick pages and the
/// other history reads share.
#[derive(Default)]
pub struct Pacer {
    /// When each charge in the last [`WINDOW`] left.
    sent: Mutex<VecDeque<tokio::time::Instant>>,
    /// Each bar request of the last [`IDENTICAL`], by its fields.
    asked: Mutex<VecDeque<(tokio::time::Instant, String)>>,
    /// Each contract's charges in the last [`BURST`].
    by_contract: Mutex<HashMap<String, VecDeque<tokio::time::Instant>>>,
}

impl Pacer {
    /// How many charges the window has left.
    pub(crate) fn room(&self) -> usize {
        let mut sent = lock(&self.sent);
        let now = tokio::time::Instant::now();
        while sent.front().is_some_and(|at| now - *at >= WINDOW) {
            sent.pop_front();
        }
        PER_WINDOW - sent.len()
    }

    /// `cost` charges past the window's room, refused: the wait until
    /// enough of the oldest charges age out.
    pub(crate) fn short(&self, cost: usize) -> Option<IbkrError> {
        let room = self.room();
        if cost <= room {
            return None;
        }
        let sent = lock(&self.sent);
        let frees = sent.get(cost - room - 1).map_or(WINDOW, |at| {
            (*at + WINDOW).saturating_duration_since(tokio::time::Instant::now())
        });
        Some(IbkrError::RateLimited {
            message: format!("{cost} history requests; {room} left of {PER_WINDOW} in 10 minutes"),
            retry_after_ms: u64::try_from(frees.as_millis()).unwrap_or(u64::MAX),
        })
    }

    /// Charges a request on `contract` `cost`, or refuses it at once, naming
    /// the release, when the window or the contract's [`BURST`] lacks the
    /// room: nothing here waits.
    pub(crate) fn pace(&self, contract: &Contract, cost: usize) -> Result<(), IbkrError> {
        if let Some(refused) = self.short(cost) {
            return Err(refused);
        }
        let now = tokio::time::Instant::now();
        let mut by_contract = lock(&self.by_contract);
        by_contract.retain(|_, recent| {
            while recent.front().is_some_and(|at| now - *at >= BURST) {
                recent.pop_front();
            }
            !recent.is_empty()
        });
        let recent = by_contract.entry(format!("{contract:?}")).or_default();
        if recent.len() + cost > PER_CONTRACT {
            let frees = recent
                .get((recent.len() + cost).saturating_sub(PER_CONTRACT + 1))
                .map_or(BURST, |at| (*at + BURST).saturating_duration_since(now));
            return Err(IbkrError::RateLimited {
                message: format!("{PER_CONTRACT} history requests on one contract in 2 s"),
                retry_after_ms: u64::try_from(frees.as_millis()).unwrap_or(u64::MAX),
            });
        }
        recent.extend(std::iter::repeat_n(now, cost));
        lock(&self.sent).extend(std::iter::repeat_n(now, cost));
        Ok(())
    }

    /// [`Self::pace`] for one bar request, refused when `ask` (its contract,
    /// end, duration, bar size and what-to-show) left inside [`IDENTICAL`].
    pub(crate) fn pace_ask(&self, contract: &Contract, ask: String) -> Result<(), IbkrError> {
        {
            let mut asked = lock(&self.asked);
            let now = tokio::time::Instant::now();
            while asked.front().is_some_and(|(at, _)| now - *at >= IDENTICAL) {
                asked.pop_front();
            }
            if let Some((at, _)) = asked.iter().find(|(_, a)| *a == ask) {
                let frees = (*at + IDENTICAL).saturating_duration_since(now);
                return Err(IbkrError::RateLimited {
                    message: "an identical history request inside 15 s".into(),
                    retry_after_ms: u64::try_from(frees.as_millis()).unwrap_or(u64::MAX),
                });
            }
        }
        self.pace(contract, 1)?;
        lock(&self.asked).push_back((tokio::time::Instant::now(), ask));
        Ok(())
    }
}

impl Pacer {
    /// The three pacing windows as scopes: the 10-minute count, the busiest
    /// contract's 2 s burst, and the asks an identical one is refused for
    /// (no count bounds those, so no quota).
    #[must_use]
    pub fn spend(&self) -> Vec<Spend> {
        let now = tokio::time::Instant::now();
        let room = self.room();
        let sent = lock(&self.sent);
        let ten = row(
            "history_10m",
            sent.len(),
            Some(PER_WINDOW),
            WINDOW,
            (room == 0)
                .then(|| sent.front().map(|at| *at + WINDOW))
                .flatten(),
            sent.back().map(|at| *at + WINDOW),
        );
        drop(sent);
        let by_contract = lock(&self.by_contract);
        let live = |recent: &VecDeque<tokio::time::Instant>| {
            recent.iter().filter(|at| now - **at < BURST).count()
        };
        let busiest = by_contract.values().max_by_key(|recent| live(recent));
        let used = busiest.map_or(0, live);
        let burst = row(
            "history_burst",
            used,
            Some(PER_CONTRACT),
            BURST,
            busiest
                .filter(|_| used >= PER_CONTRACT)
                .and_then(|recent| recent.iter().find(|at| now - **at < BURST))
                .map(|at| *at + BURST),
            (by_contract.values().filter_map(|recent| recent.back()))
                .max()
                .map(|at| *at + BURST)
                .filter(|at| *at > now),
        );
        drop(by_contract);
        let asked = lock(&self.asked);
        let held: Vec<_> = asked
            .iter()
            .filter(|(at, _)| now - *at < IDENTICAL)
            .collect();
        let identical = row(
            "history_identical",
            held.len(),
            None,
            IDENTICAL,
            None,
            held.last().map(|(at, _)| *at + IDENTICAL),
        );
        vec![ten, burst, identical]
    }
}

/// One pacing window's state, IB's published rule.
fn row(
    name: &str,
    used: usize,
    quota: Option<usize>,
    window: Duration,
    frees: Option<tokio::time::Instant>,
    clears: Option<tokio::time::Instant>,
) -> Spend {
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    Spend {
        name: name.to_string(),
        kind: LimitKind::Rate,
        used: count(used),
        quota: quota.map(count),
        window,
        debt: 0,
        held_until: None,
        basis: Basis::Published,
        frees,
        clears,
        draws: &["bars"],
        classes: &[],
    }
}

/// One bar request's identity for [`Pacer::pace_ask`]; `end` is `None` for a
/// window ending now.
pub(crate) fn ask_of(
    contract: &Contract,
    end: Option<OffsetDateTime>,
    duration: IbDuration,
    size: BarSize,
    what: WhatToShow,
) -> String {
    format!("{contract:?} {end:?} {duration:?} {size:?} {what:?}")
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub struct IbkrBars {
    tws: Arc<dyn Tws>,
    resolver: Resolver,
    pacer: Arc<Pacer>,
}

impl IbkrBars {
    /// Bars over `tws`, paced by its connection's `pacer`.
    #[must_use]
    pub fn new(tws: Arc<dyn Tws>, pacer: Arc<Pacer>) -> Self {
        Self {
            resolver: Resolver::new(tws.clone()),
            tws,
            pacer,
        }
    }

    /// `24h` on a stock is SMART's extended hours and the `OVERNIGHT` venue's
    /// night as one series, a minute in both SMART's; a page refused in
    /// either refuses the whole read, since neither part covers the span.
    async fn bars(
        &self,
        item: &Subject,
        class: InstrumentClass,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        session: EquitySession,
    ) -> Result<Raw, BrokerageError> {
        if session != EquitySession::H24 || class != InstrumentClass::Equity {
            return self
                .bars_on(item, class, timeframe, start, end, session)
                .await;
        }
        let whole = |read: Result<Raw, BrokerageError>| match read {
            Err(BrokerageError::RateLimitedPart { retry_after_ms, .. }) => {
                Err(BrokerageError::RateLimited { retry_after_ms })
            }
            other => other,
        };
        let mut out = whole(
            self.bars_on(item, class, timeframe, start, end, EquitySession::Extended)
                .await,
        )?;
        let night = whole(
            self.bars_on(item, class, timeframe, start, end, EquitySession::H24)
                .await,
        )?;
        out.request.extend(night.request);
        out.pages.extend(night.pages);
        Ok(out)
    }

    /// The pages of the contract `session` asks
    /// ([`crate::contract::contract_of`]).
    async fn bars_on(
        &self,
        item: &Subject,
        class: InstrumentClass,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        session: EquitySession,
    ) -> Result<Raw, BrokerageError> {
        let fold = folds(class, timeframe);
        let (size, duration, reach) = if fold {
            (BarSize::Hour, IbDuration::days(30), 30 * DAY)
        } else {
            step(timeframe)?
        };
        // The ibapi 5.4.0 doc: "required for crypto: TWS rejects TRADES with error 10299".
        let what = match class {
            InstrumentClass::Crypto => WhatToShow::AggTrades,
            InstrumentClass::Forex => WhatToShow::MidPoint,
            _ => WhatToShow::Trades,
        };
        let hours = match session {
            _ if fold || class == InstrumentClass::Index => TradingHours::Regular,
            _ if sessionless(class) => TradingHours::Extended,
            EquitySession::Regular => TradingHours::Regular,
            EquitySession::Extended
            | EquitySession::H24
            | EquitySession::Pre
            | EquitySession::Post => TradingHours::Extended,
        };
        if matches!(item, Subject::Continuous { .. }) {
            let contract = self.resolver.resolve_in(item, session).await?;
            return self
                .to_now(
                    contract,
                    timeframe,
                    start,
                    WhatToShow::Trades,
                    hours,
                    session,
                )
                .await;
        }
        // One page per reach, plus the one a page ending mid-reach adds.
        let needed =
            usize::try_from(((end - start).max(0) + reach - 1) / reach).unwrap_or(usize::MAX) + 1;
        if let Some(refused) = self.pacer.short(needed) {
            return Err(refused.into());
        }
        let contract = self.resolver.resolve_in(item, session).await?;
        let mut raw = Raw {
            format: BARS_FORMAT,
            request: Vec::new(),
            pages: Vec::new(),
        };
        let mut cursor = end;
        while cursor > start {
            let when = at(cursor)?;
            let page = async {
                self.pacer.pace_ask(
                    &contract,
                    ask_of(&contract, Some(when), duration, size, what),
                )?;
                match self
                    .tws
                    .historical_data(contract.clone(), size, when, duration, what, hours)
                    .await
                {
                    Err(IbkrError::Notice { code: 162, message })
                        if message.contains("returned no data") =>
                    {
                        Ok(Vec::new())
                    }
                    other => other,
                }
            }
            .await;
            let page = match page.map_err(BrokerageError::from) {
                Ok(page) => page,
                // A page refused after an earlier one landed ends the read with
                // the pages so far, covering `[cursor, end)`.
                Err(BrokerageError::RateLimited { retry_after_ms }) if cursor < end => {
                    return Err(BrokerageError::RateLimitedPart {
                        retry_after_ms,
                        bars: parse_bars(raw.format, &raw.pages, item, timeframe, (start, end))?,
                        from: cursor.max(start),
                    });
                }
                Err(e) => return Err(e),
            };
            let frames: Vec<BarFrame> = page.iter().map(BarFrame::from).collect();
            let earliest = frames.iter().map(|f| f.time).min();
            let (page, request) = kept(
                &contract,
                session,
                (size, duration, what, hours),
                Some(cursor),
                frames,
            )?;
            raw.pages.push(page);
            raw.request.push(request);
            // An empty page (a weekend, a holiday) steps back by the reach.
            cursor = match earliest {
                Some(t) if t < cursor => t,
                _ => cursor - reach,
            };
        }
        Ok(raw)
    }

    /// Daily `ADJUSTED_LAST` from `start` to now in one request.
    async fn adjusted(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
    ) -> Result<Raw, BrokerageError> {
        if timeframe != Timeframe::Daily {
            return Err(BrokerageError::Provider(
                "ibkr serves split-dividend-spinoff on daily bars alone".into(),
            ));
        }
        let contract = self.resolver.resolve(item).await?;
        self.to_now(
            contract,
            timeframe,
            start,
            WhatToShow::AdjustedLast,
            TradingHours::Regular,
            EquitySession::Regular,
        )
        .await
    }

    /// One window from `start` to now.
    async fn to_now(
        &self,
        contract: ibapi::contracts::Contract,
        timeframe: Timeframe,
        start: i64,
        what: WhatToShow,
        hours: TradingHours,
        session: EquitySession,
    ) -> Result<Raw, BrokerageError> {
        let (size, _, reach) = step(timeframe)?;
        let span = (taji_plugin::clock::now().as_second() - start).max(1);
        let whole = |unit: i64| i32::try_from((span + unit - 1) / unit).unwrap_or(i32::MAX);
        // IB takes seconds up to 86,400 alone; a coarser intraday step asks
        // days, at most its reach.
        let duration = match timeframe {
            Timeframe::Daily => IbDuration::years(whole(YEAR)),
            Timeframe::OneSecond => IbDuration::seconds(whole(1)),
            Timeframe::OneMinute => IbDuration::days(whole(DAY)),
            _ => IbDuration::days(whole(DAY).min(i32::try_from(reach / DAY).unwrap_or(i32::MAX))),
        };
        self.pacer
            .pace_ask(&contract, ask_of(&contract, None, duration, size, what))?;
        let bars = self
            .tws
            .historical_data_to_now(contract.clone(), size, duration, what, hours)
            .await?;
        let (page, request) = kept(
            &contract,
            session,
            (size, duration, what, hours),
            None,
            bars.iter().map(BarFrame::from).collect(),
        )?;
        Ok(Raw {
            format: BARS_FORMAT,
            request: vec![request],
            pages: vec![page],
        })
    }

    /// The vendor's answer to [`HistoricalData::get_bars_session`], raw.
    async fn answer(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
        session: EquitySession,
    ) -> Result<Raw, BrokerageError> {
        let class = item
            .class()
            .ok_or_else(|| BrokerageError::Unsupported(format!("ibkr serves no bars on {item}")))?;
        on_grid(class, timeframe, session)?;
        if class == InstrumentClass::Option && adjustment != Adjustment::Split {
            return Err(BrokerageError::Unsupported(format!(
                "ibkr serves option bars on TRADES alone, not {adjustment:?}"
            )));
        }
        // A future, a pair and an index have no split: their bars are raw.
        let raw = matches!(
            class,
            InstrumentClass::Future
                | InstrumentClass::FutureOption
                | InstrumentClass::Crypto
                | InstrumentClass::Forex
                | InstrumentClass::Index
        );
        match (adjustment, session) {
            (Adjustment::Split, _) => self.bars(item, class, timeframe, start, end, session).await,
            (Adjustment::Raw, _) if raw => {
                self.bars(item, class, timeframe, start, end, session).await
            }
            (_, _) if raw => Err(BrokerageError::Provider(format!(
                "ibkr serves raw bars on {}",
                class.wire()
            ))),
            (Adjustment::SplitDividendSpinoff, EquitySession::Regular) => {
                self.adjusted(item, timeframe, start).await
            }
            (other, _) => Err(BrokerageError::Provider(format!(
                "ibkr serves split and daily split-dividend-spinoff bars, not {other:?}"
            ))),
        }
    }
}

fn at(unix: i64) -> Result<OffsetDateTime, BrokerageError> {
    OffsetDateTime::from_unix_timestamp(unix)
        .map_err(|e| BrokerageError::Provider(format!("ibkr: {e}")))
}

/// ibapi hands `f64`s: each is its shortest decimal ([`px::from_f64`]).
///
/// # Errors
/// A price that is no number, or a negative volume.
fn ohlcv(bar: &BarFrame, coin: bool) -> Result<OHLCV, BrokerageError> {
    let time = bar.time;
    let price = |v: f64| {
        px::from_f64(v).ok_or_else(|| {
            BrokerageError::Provider(format!("ibkr: bar at {time}: {v} is no price"))
        })
    };
    // IB sends -1 where a bar has no volume: none, read 0.
    let volume = price(if bar.volume < 0.0 { 0.0 } else { bar.volume })?;
    Ok(OHLCV {
        time,
        open: price(bar.open)?,
        high: price(bar.high)?,
        low: price(bar.low)?,
        close: price(bar.close)?,
        volume: px::count("ibkr", volume, coin).map_err(BrokerageError::Provider)?,
        vwap: bar
            .wap
            .and_then(px::from_f64)
            .filter(|wap| *wap > Decimal::ZERO),
        ..OHLCV::default()
    })
}

impl HistoricalData for IbkrBars {
    fn get_bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
    ) -> Fut<'_, Vec<OHLCV>> {
        self.get_bars_adjusted(item, timeframe, start, end, Adjustment::Split)
    }

    fn get_bars_adjusted(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
    ) -> Fut<'_, Vec<OHLCV>> {
        self.get_bars_session(
            item,
            timeframe,
            start,
            end,
            adjustment,
            EquitySession::Regular,
        )
    }

    /// Extended and `24h` are TRADES on IB's extended hours, cut to the
    /// session's ET window; `24h` adds the `OVERNIGHT` venue's night.
    fn get_bars_session(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
        session: EquitySession,
    ) -> Fut<'_, Vec<OHLCV>> {
        let item = item.clone();
        Box::pin(async move {
            let raw = self
                .answer(&item, timeframe, start, end, adjustment, session)
                .await?;
            parse_bars(raw.format, &raw.pages, &item, timeframe, (start, end))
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
            self.answer(&item, timeframe, start, end, adjustment, session)
                .await
        }))
    }

    /// The contract lookup the bars read made, held: IB answers a symbol it does
    /// not list with error 200 (or no USD row). An expired dated contract
    /// answers alike, so a derivative's refusal is no answer.
    fn listed(&self, item: &Subject) -> Pin<Box<dyn Future<Output = Option<bool>> + Send + '_>> {
        let item = item.clone();
        Box::pin(async move {
            let dated = !matches!(
                item,
                Subject::Continuous { .. }
                    | Subject::Instrument(
                        Instrument::Equity { .. }
                            | Instrument::Index { .. }
                            | Instrument::Crypto { .. }
                            | Instrument::Forex { .. }
                    )
            );
            match self.resolver.resolve(&item).await {
                Ok(_) => Some(true),
                Err(IbkrError::NotFound(_) | IbkrError::Notice { code: 200, .. }) if !dated => {
                    Some(false)
                }
                Err(_) => None,
            }
        })
    }

    /// A reach is one contract's: its burst.
    fn reach_share(&self, _item: &Subject) -> usize {
        PER_CONTRACT
    }
}

#[cfg(test)]
mod tests {

    fn it(text: &str) -> taji_plugin::vendor::brokerage::Subject {
        text.parse().expect("an item")
    }
    use ibapi::contracts::{Contract, ContractDetails};

    use super::*;
    use crate::fake::FakeTws;

    /// The half day after Thanksgiving: post from its 13:00 close; the holiday
    /// before it has no extended session, while `24h` keeps every instant.
    #[test]
    fn a_session_window_follows_the_calendar() {
        // 2024-11-29 18:00 UTC is 13:00 ET.
        let close = 1_732_903_200;
        assert!(in_session(EquitySession::Pre, close - 4 * 3600));
        assert!(!in_session(EquitySession::Post, close - 60));
        assert!(in_session(EquitySession::Post, close));
        assert!(in_session(EquitySession::Extended, close + 3 * 3600));
        assert!(in_session(EquitySession::H24, close + 4 * 3600));
        assert!(!in_session(EquitySession::Extended, close - 26 * 3600));
        assert!(in_session(EquitySession::H24, close - 26 * 3600));
    }

    /// IB's step-size table: 5 mins reach 1 W, 30 mins and 1 hour reach 1 M.
    /// IB's hour off Taji's grid and every 4h are refused before any request;
    /// an extended equity's hour and a future's are asked.
    #[tokio::test(start_paused = true)]
    async fn an_hour_off_tajis_grid_and_a_4h_are_refused_unasked() {
        let (fake, bars) = client();
        for (subject, tf, session) in [
            ("equity:AAPL", Timeframe::OneHour, EquitySession::Regular),
            ("equity:AAPL", Timeframe::OneHour, EquitySession::H24),
            ("equity:AAPL", Timeframe::FourHour, EquitySession::Extended),
            ("index:SPX", Timeframe::OneHour, EquitySession::Regular),
            ("future:MNQZ26", Timeframe::FourHour, EquitySession::Regular),
        ] {
            let refused = bars
                .get_bars_session(&it(subject), tf, MON, MON + DAY, Adjustment::Split, session)
                .await
                .unwrap_err();
            assert!(
                refused.to_string().contains("fold from 30m"),
                "{subject} {tf:?}: {refused}"
            );
        }
        assert!(fake.asked.lock().unwrap().is_empty());
        fake.pages.lock().unwrap().push_back(Ok(vec![]));
        bars.get_bars_session(
            &it("equity:AAPL"),
            Timeframe::OneHour,
            MON,
            MON + DAY,
            Adjustment::Split,
            EquitySession::Extended,
        )
        .await
        .unwrap();
        assert_eq!(fake.asked.lock().unwrap().len(), 1);
    }

    #[test]
    fn taji_tiers_map_to_tws_bar_sizes() {
        let day = 86_400;
        for (tf, size, duration, reach) in [
            (Timeframe::OneSecond, "1 secs", "1800 S", 1_800),
            (Timeframe::FiveMinute, "5 mins", "1 W", 7 * day),
            (Timeframe::ThirtyMinute, "30 mins", "1 M", 30 * day),
            (Timeframe::OneHour, "1 hour", "1 M", 30 * day),
        ] {
            let (got, span, secs) = step(tf).unwrap();
            assert_eq!(
                (got.to_string(), span.to_string(), secs),
                (size.into(), duration.into(), reach),
                "{tf:?}"
            );
        }
        assert!(step(Timeframe::FifteenMinute).is_err());
        assert!(step(Timeframe::FourHour).is_err());
    }

    /// 2026-09-21, a Monday, 00:00 UTC.
    const MON: i64 = 1_789_948_800;
    const DAY: i64 = 86_400;

    fn bar(t: i64) -> Bar {
        Bar {
            date: BarTimestamp::DateTime(OffsetDateTime::from_unix_timestamp(t).unwrap()),
            open: 1.0,
            high: 2.0,
            low: 0.5,
            close: 1.5,
            volume: Some(10.0),
            wap: Some(1.2),
            count: Some(3),
        }
    }

    fn client() -> (Arc<FakeTws>, IbkrBars) {
        let fake = Arc::new(FakeTws::default());
        fake.details(vec![ContractDetails {
            contract: Contract::stock("AAPL").build(),
            ..ContractDetails::default()
        }]);
        (fake.clone(), IbkrBars::new(fake, Arc::default()))
    }

    /// `n` charges on `n` contracts: the window fills without meeting any
    /// contract's 2 s rule.
    fn fill(pacer: &Pacer, n: usize) {
        for i in 0..n {
            pacer
                .pace(&Contract::stock(format!("FILL{i}")).build(), 1)
                .unwrap();
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_three_pacing_windows_answer_as_scopes() {
        let pacer = Pacer::default();
        let aapl = Contract::stock("AAPL").build();
        for i in 0..PER_CONTRACT {
            pacer.pace_ask(&aapl, format!("ask {i}")).unwrap();
        }
        let at = tokio::time::Instant::now();
        let all = pacer.spend();
        let names: Vec<_> = all
            .iter()
            .map(|s| (s.name.as_str(), s.used, s.quota))
            .collect();
        assert_eq!(
            names,
            [
                ("history_10m", 5, Some(60)),
                ("history_burst", 5, Some(5)),
                ("history_identical", 5, None)
            ]
        );
        assert_eq!(all[0].frees, None, "the 10-minute window has room");
        assert_eq!(all[0].clears, Some(at + WINDOW));
        assert_eq!(
            all[1].frees,
            Some(at + BURST),
            "the contract's burst is full"
        );
        assert_eq!(all[2].clears, Some(at + IDENTICAL));
        tokio::time::sleep(BURST).await;
        assert_eq!((pacer.spend()[1].used, pacer.spend()[1].frees), (0, None));
    }

    /// Pages walk back from the end, an empty one steps a day, overlap lands
    /// once, and nothing outside the span is kept; no page waits for the last.
    #[tokio::test(start_paused = true)]
    async fn a_span_pages_backward_without_waiting() {
        let (fake, bars) = client();
        // 14:00 UTC each day.
        let (wed, tue) = (MON + 2 * DAY + 50_400, MON + DAY + 50_400);
        fake.pages.lock().unwrap().extend([
            Ok(vec![bar(wed), bar(wed + 60)]),
            Ok(vec![bar(tue), bar(tue + 60), bar(wed)]),
            Ok(vec![]),
            Ok(vec![bar(MON - 60)]),
        ]);
        let got = bars
            .get_bars(&it("equity:AAPL"), Timeframe::OneMinute, MON, MON + 3 * DAY)
            .await
            .unwrap();
        let times: Vec<i64> = got.iter().map(|b| b.time).collect();
        assert_eq!(times, [tue, tue + 60, wed, wed + 60]);
        let asked = fake.asked.lock().unwrap().clone();
        let ends: Vec<i64> = asked
            .iter()
            .map(|a| a.end.unwrap().unix_timestamp())
            .collect();
        assert_eq!(ends, [MON + 3 * DAY, wed, tue, tue - DAY]);
        assert!(asked.iter().all(|a| a.at == asked[0].at), "{asked:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn the_sixty_first_request_in_ten_minutes_is_refused() {
        let (fake, bars) = client();
        fill(&bars.pacer, PER_WINDOW);
        let refused = bars
            .get_bars(&it("equity:AAPL"), Timeframe::Daily, MON, MON + DAY)
            .await;
        assert!(
            matches!(refused, Err(BrokerageError::RateLimited { .. })),
            "{refused:?}"
        );
        assert!(fake.asked.lock().unwrap().is_empty());
        tokio::time::advance(WINDOW).await;
        assert!(bars.pacer.pace(&Contract::stock("AAPL").build(), 1).is_ok());
    }

    /// A span that needs more requests than the window has left is refused
    /// before the first one leaves.
    #[tokio::test(start_paused = true)]
    async fn a_span_too_long_for_the_window_is_refused_up_front() {
        let (fake, bars) = client();
        let refused = bars
            .get_bars(
                &it("equity:AAPL"),
                Timeframe::OneMinute,
                MON - 70 * DAY,
                MON,
            )
            .await;
        assert!(
            matches!(refused, Err(BrokerageError::RateLimited { .. })),
            "{refused:?}"
        );
        assert!(fake.asked.lock().unwrap().is_empty());
    }

    /// 162 "HMDS query returned no data" is an empty page, not a failure.
    #[tokio::test(start_paused = true)]
    async fn no_data_is_an_empty_page() {
        let (fake, bars) = client();
        let tue = MON + DAY + 50_400;
        fake.pages.lock().unwrap().extend([
            Err(IbkrError::Notice {
                code: 162,
                message: "Historical Market Data Service error message:HMDS query returned no data: AAPL@SMART Trades".into(),
            }),
            Ok(vec![bar(tue)]),
        ]);
        let got = bars
            .get_bars(
                &it("equity:AAPL"),
                Timeframe::OneMinute,
                MON + DAY,
                MON + 3 * DAY,
            )
            .await
            .unwrap();
        assert_eq!(got.iter().map(|b| b.time).collect::<Vec<_>>(), [tue]);
    }

    #[tokio::test]
    async fn listed_is_the_contract_lookups_answer() {
        let (fake, bars) = client();
        assert_eq!(bars.listed(&it("equity:AAPL")).await, Some(true));

        // IB's 200 for a symbol it does not list.
        fake.refuse_unmatched
            .store(true, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(bars.listed(&it("equity:ZZZZ")).await, Some(false));
        assert_eq!(bars.listed(&it("continuous:@ZZ")).await, Some(false));
        // An expired dated contract is refused alike: no answer.
        assert_eq!(bars.listed(&it("future:ESZ20")).await, None);
    }

    #[tokio::test]
    async fn a_lookup_with_no_usd_row_is_unlisted_and_a_failed_or_split_one_is_no_answer() {
        let (fake, bars) = client();
        fake.details(vec![]);
        assert_eq!(bars.listed(&it("equity:NONE")).await, Some(false));
        fake.details(vec![ContractDetails {
            contract: Contract::stock("SAP").in_currency("EUR").build(),
            ..ContractDetails::default()
        }]);
        assert_eq!(bars.listed(&it("equity:SAP")).await, Some(false));

        let two = |conid: i32, exchange: &str| {
            let mut contract = Contract::stock("DUAL").on_exchange(exchange).build();
            contract.contract_id = conid;
            ContractDetails {
                contract,
                ..ContractDetails::default()
            }
        };
        fake.details(vec![two(1, "NYSE"), two(2, "TSE")]);
        assert_eq!(bars.listed(&it("equity:DUAL")).await, None);
        assert_eq!(bars.listed(&it("future_option:ESZ26 C7600")).await, None);
    }

    #[tokio::test]
    async fn only_the_split_basis_is_served() {
        let (_, bars) = client();
        for basis in [Adjustment::Raw, Adjustment::SplitSpinoff] {
            let refused = bars
                .get_bars_adjusted(&it("equity:AAPL"), Timeframe::Daily, MON, MON + DAY, basis)
                .await;
            assert!(
                matches!(refused, Err(BrokerageError::Provider(_))),
                "{basis:?}"
            );
        }
    }

    /// Daily split-dividend is one ADJUSTED_LAST window ending now, whole
    /// years back to the start, cut to the span.
    #[tokio::test(start_paused = true)]
    async fn adjusted_daily_is_one_window_to_now_cut_to_the_span() {
        let (fake, bars) = client();
        let today = taji_plugin::clock::now().as_second().div_euclid(DAY) * DAY;
        let start = today - 400 * DAY;
        let end = start + 10 * DAY;
        fake.pages.lock().unwrap().push_back(Ok(vec![
            bar(start - DAY),
            bar(start + DAY),
            bar(end),
        ]));
        let got = bars
            .get_bars_adjusted(
                &it("equity:AAPL"),
                Timeframe::Daily,
                start,
                end,
                Adjustment::SplitDividendSpinoff,
            )
            .await
            .unwrap();
        assert_eq!(
            got.iter().map(|b| b.time).collect::<Vec<_>>(),
            [start + DAY]
        );
        let asked = fake.asked.lock().unwrap().clone();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].end, None);
        assert_eq!(asked[0].what, WhatToShow::AdjustedLast);
        assert_eq!(asked[0].duration.to_string(), "2 Y");

        let refused = bars
            .get_bars_adjusted(
                &it("equity:AAPL"),
                Timeframe::OneMinute,
                start,
                end,
                Adjustment::SplitDividendSpinoff,
            )
            .await;
        assert!(matches!(refused, Err(BrokerageError::Provider(_))));
    }

    /// Both off-regular sessions ask IB's extended hours: extended on SMART
    /// cut to its ET window, `24h` SMART's and then the `OVERNIGHT` venue's,
    /// merged, a minute in both SMART's.
    #[tokio::test(start_paused = true)]
    async fn extended_keeps_its_window_and_24h_adds_the_overnight_venue() {
        // 03:00, 05:00 and 21:00 ET on Monday (EDT).
        let (three, five, nine_pm) = (MON + 7 * 3600, MON + 9 * 3600, MON + 25 * 3600);
        let night = |t| Bar {
            close: 9.0,
            ..bar(t)
        };
        for (session, exchanges, kept) in [
            (EquitySession::Extended, vec!["SMART"], vec![(five, 1.5)]),
            (
                EquitySession::H24,
                vec!["SMART", "OVERNIGHT"],
                vec![(three, 9.0), (five, 1.5), (nine_pm, 9.0)],
            ),
        ] {
            let (fake, bars) = client();
            fake.pages.lock().unwrap().extend([
                Ok(vec![bar(three), bar(five), bar(nine_pm)]),
                Ok(vec![night(three), night(five), night(nine_pm)]),
            ]);
            let got = bars
                .get_bars_session(
                    &it("equity:AAPL"),
                    Timeframe::OneMinute,
                    three,
                    nine_pm + 3600,
                    Adjustment::Split,
                    session,
                )
                .await
                .unwrap();
            let got: Vec<(i64, f64)> = got
                .iter()
                .map(|b| (b.time, b.close.try_into().unwrap()))
                .collect();
            assert_eq!(got, kept, "{session:?}");
            let asked = fake.asked.lock().unwrap().clone();
            let asked: Vec<(&str, TradingHours)> = asked
                .iter()
                .map(|a| (a.exchange.as_str(), a.hours))
                .collect();
            assert_eq!(
                asked,
                exchanges
                    .into_iter()
                    .map(|e| (e, TradingHours::Extended))
                    .collect::<Vec<_>>(),
                "{session:?}"
            );
        }
    }

    /// An option's bars are TRADES on its OPT contract, extended hours on
    /// IB's extended flag; an adjusted basis and the `24h` session are
    /// refused by name before any request.
    #[tokio::test(start_paused = true)]
    async fn an_option_pages_trades_on_its_contract() {
        let (fake, bars) = client();
        let occ = "AAPL261218C00330000";
        fake.details(vec![ContractDetails {
            contract: crate::contract::contract_of(
                &crate::contract::untyped(occ).unwrap(),
                EquitySession::Regular,
            )
            .unwrap(),
            ..ContractDetails::default()
        }]);
        fake.pages
            .lock()
            .unwrap()
            .push_back(Ok(vec![bar(MON + 50_400)]));
        let got = bars
            .get_bars_session(
                &crate::contract::untyped(occ).unwrap(),
                Timeframe::OneMinute,
                MON,
                MON + DAY,
                Adjustment::Split,
                EquitySession::Extended,
            )
            .await
            .unwrap();
        assert_eq!(got.len(), 1);
        let asked = fake.asked.lock().unwrap().clone();
        assert_eq!(
            (asked[0].what, asked[0].hours),
            (WhatToShow::Trades, TradingHours::Extended)
        );
        assert_eq!(
            fake.details_asked.lock().unwrap()[0].security_type,
            Some(ibapi::contracts::SecurityType::Option)
        );
        for (adjustment, session, words) in [
            (
                Adjustment::SplitDividendSpinoff,
                EquitySession::Regular,
                "TRADES alone",
            ),
            (Adjustment::Split, EquitySession::H24, "option session 24h"),
        ] {
            let refused = bars
                .get_bars_session(
                    &crate::contract::untyped(occ).unwrap(),
                    Timeframe::Daily,
                    MON,
                    MON + DAY,
                    adjustment,
                    session,
                )
                .await
                .unwrap_err();
            assert!(
                matches!(&refused, BrokerageError::Unsupported(why) if why.contains(words)),
                "{refused:?}"
            );
        }
        assert_eq!(fake.asked.lock().unwrap().len(), asked.len());
    }

    /// `symbol`'s one listing on CME.
    fn on_cme(fake: &FakeTws, symbol: &str) {
        let mut contract = crate::contract::contract_of(
            &crate::contract::untyped(symbol).unwrap(),
            EquitySession::Regular,
        )
        .unwrap();
        contract.exchange = "CME".into();
        fake.details(vec![ContractDetails {
            contract,
            ..ContractDetails::default()
        }]);
    }

    /// A dated future asks IB's extended hours on its listing's exchange
    /// whatever the session, keeps Globex's night, and takes raw as split;
    /// an adjusted basis is refused before any request.
    #[tokio::test(start_paused = true)]
    async fn a_future_pages_raw_trades_through_the_night() {
        let (fake, bars) = client();
        on_cme(&fake, "MNQZ26");
        // 03:00 ET and 21:00 ET on Monday.
        let (three, nine_pm) = (MON + 7 * 3600, MON + 25 * 3600);
        fake.pages
            .lock()
            .unwrap()
            .push_back(Ok(vec![bar(three), bar(nine_pm)]));
        let got = bars
            .get_bars_session(
                &it("future:MNQZ26"),
                Timeframe::OneMinute,
                three,
                nine_pm + 60,
                Adjustment::Raw,
                EquitySession::Regular,
            )
            .await
            .unwrap();
        assert_eq!(
            got.iter().map(|b| b.time).collect::<Vec<_>>(),
            [three, nine_pm]
        );
        let asked = fake.asked.lock().unwrap().clone();
        assert_eq!(
            (asked[0].hours, asked[0].exchange.as_str()),
            (TradingHours::Extended, "CME")
        );
        let refused = bars
            .get_bars_adjusted(
                &it("future:MNQZ26"),
                Timeframe::Daily,
                MON,
                MON + DAY,
                Adjustment::SplitDividendSpinoff,
            )
            .await
            .unwrap_err();
        assert!(
            matches!(&refused, BrokerageError::Provider(why) if why == "ibkr serves raw bars on future"),
            "{refused:?}"
        );
        assert_eq!(fake.asked.lock().unwrap().len(), asked.len());
    }

    /// A pair asks AGGTRADES on extended hours and keeps IB's whole dated
    /// day through midnight ET; an index TRADES on regular hours; neither
    /// takes an adjusted basis.
    #[tokio::test(start_paused = true)]
    async fn a_pair_pages_aggtrades_uncut_and_an_index_trades_regular() {
        let (fake, bars) = client();
        let listed = |symbol: &str| {
            let mut contract = crate::contract::contract_of(
                &crate::contract::untyped(symbol).unwrap(),
                EquitySession::Regular,
            )
            .unwrap();
            contract.contract_id = 1;
            fake.details(vec![ContractDetails {
                contract,
                ..ContractDetails::default()
            }]);
        };
        listed("BTC/USD");
        // 23:30 ET Monday and 00:30 ET Tuesday.
        let (late, early) = (MON + 27 * 3600 + 1800, MON + 28 * 3600 + 1800);
        fake.pages
            .lock()
            .unwrap()
            .push_back(Ok(vec![bar(late), bar(early)]));
        let got = bars
            .get_bars_session(
                &it("crypto:BTC/USD"),
                Timeframe::OneMinute,
                late,
                early + 60,
                Adjustment::Split,
                EquitySession::Extended,
            )
            .await
            .unwrap();
        assert_eq!(
            got.iter().map(|b| b.time).collect::<Vec<_>>(),
            [late, early]
        );
        let asked = fake.asked.lock().unwrap().clone();
        assert_eq!(
            (asked[0].what, asked[0].hours, asked[0].exchange.as_str()),
            (WhatToShow::AggTrades, TradingHours::Extended, "PAXOS")
        );

        listed("$SPX.X");
        fake.pages.lock().unwrap().push_back(Ok(vec![bar(MON)]));
        bars.get_bars_session(
            &it("index:$SPX.X"),
            Timeframe::OneMinute,
            MON,
            MON + 60,
            Adjustment::Split,
            EquitySession::Extended,
        )
        .await
        .unwrap();
        let asked = fake.asked.lock().unwrap().last().cloned().unwrap();
        assert_eq!(
            (asked.what, asked.hours, asked.exchange.as_str()),
            (WhatToShow::Trades, TradingHours::Regular, "CBOE")
        );
        let refused = bars
            .get_bars_adjusted(
                &it("index:$SPX.X"),
                Timeframe::Daily,
                MON,
                MON + DAY,
                Adjustment::SplitDividendSpinoff,
            )
            .await
            .unwrap_err();
        assert!(
            matches!(&refused, BrokerageError::Provider(why) if why == "ibkr serves raw bars on index"),
            "{refused:?}"
        );
    }

    /// A currency pair asks MIDPOINT on IDEALPRO's round-the-clock hours,
    /// reads IB's -1 volume as 0, and takes raw as split; an adjusted basis is
    /// refused.
    #[tokio::test(start_paused = true)]
    async fn a_currency_pair_pages_midpoint_with_no_volume() {
        let (fake, bars) = client();
        let mut contract = crate::contract::contract_of(
            &crate::contract::untyped("EUR/USD").unwrap(),
            EquitySession::Regular,
        )
        .unwrap();
        contract.contract_id = 1;
        fake.details(vec![ContractDetails {
            contract,
            ..ContractDetails::default()
        }]);
        let quote = |t| Bar {
            volume: None,
            wap: None,
            count: None,
            ..bar(t)
        };
        for adjustment in [Adjustment::Raw, Adjustment::Split] {
            fake.pages.lock().unwrap().push_back(Ok(vec![quote(MON)]));
            let got = bars
                .get_bars_adjusted(
                    &it("forex:EUR/USD"),
                    Timeframe::OneMinute,
                    MON,
                    MON + 60,
                    adjustment,
                )
                .await
                .unwrap();
            assert_eq!(got.len(), 1, "{adjustment:?}");
            assert_eq!(
                (got[0].volume, got[0].vwap),
                (rust_decimal::Decimal::ZERO, None)
            );
            let asked = fake.asked.lock().unwrap().last().cloned().unwrap();
            assert_eq!(
                (asked.what, asked.hours, asked.exchange.as_str()),
                (WhatToShow::MidPoint, TradingHours::Extended, "IDEALPRO")
            );
            tokio::time::advance(IDENTICAL).await;
        }
        let refused = bars
            .get_bars_adjusted(
                &it("forex:EUR/USD"),
                Timeframe::Daily,
                MON,
                MON + DAY,
                Adjustment::SplitDividendSpinoff,
            )
            .await
            .unwrap_err();
        assert!(
            matches!(&refused, BrokerageError::Provider(why) if why == "ibkr serves raw bars on forex"),
            "{refused:?}"
        );
    }

    /// A future option's bars are its future's: raw TRADES on extended hours
    /// on its listing's exchange.
    #[tokio::test(start_paused = true)]
    async fn a_future_option_pages_raw_trades_through_the_night() {
        let (fake, bars) = client();
        on_cme(&fake, "NQZ26 C30750");
        fake.pages.lock().unwrap().push_back(Ok(vec![bar(MON)]));
        let got = bars
            .get_bars_session(
                &it("future_option:NQZ26 C30750"),
                Timeframe::OneMinute,
                MON,
                MON + 60,
                Adjustment::Raw,
                EquitySession::Regular,
            )
            .await
            .unwrap();
        assert_eq!(got.len(), 1);
        let asked = fake.asked.lock().unwrap().clone();
        assert_eq!(
            (asked[0].hours, asked[0].what, asked[0].exchange.as_str()),
            (TradingHours::Extended, WhatToShow::Trades, "CME")
        );
    }

    /// A continuous future takes no end date (IB 10339): one window to now
    /// covering the start, cut to the span.
    #[tokio::test(start_paused = true)]
    async fn a_continuous_future_is_one_window_to_now() {
        let (fake, bars) = client();
        on_cme(&fake, "@ES");
        let today = taji_plugin::clock::now().as_second().div_euclid(DAY) * DAY;
        let (start, end) = (today - 3 * DAY, today - DAY);
        fake.pages
            .lock()
            .unwrap()
            .push_back(Ok(vec![bar(start - 60), bar(start + 60), bar(end)]));
        let got = bars
            .get_bars_session(
                &it("continuous:ES1!"),
                Timeframe::OneMinute,
                start,
                end,
                Adjustment::Raw,
                EquitySession::Regular,
            )
            .await
            .unwrap();
        assert_eq!(got.iter().map(|b| b.time).collect::<Vec<_>>(), [start + 60]);
        let asked = fake.asked.lock().unwrap().clone();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].end, None, "no end date on a CONTFUT");
        assert_eq!(
            (asked[0].what, asked[0].hours, asked[0].exchange.as_str()),
            (WhatToShow::Trades, TradingHours::Extended, "CME")
        );
        let now = taji_plugin::clock::now().as_second();
        assert_eq!(
            asked[0].duration.to_string(),
            format!("{} D", (now - start + DAY - 1) / DAY),
            "whole days back to the start"
        );
        assert_eq!(
            fake.details_asked.lock().unwrap()[0].security_type,
            Some(ibapi::contracts::SecurityType::ContinuousFuture)
        );
    }

    /// A continuous future's 5m or 30m to now asks whole days, never past its
    /// step's reach: IB takes seconds up to 86,400 alone.
    #[tokio::test]
    async fn a_continuous_futures_coarser_tier_asks_days_within_its_reach() {
        let today = taji_plugin::clock::now().as_second().div_euclid(DAY) * DAY;
        for (tf, back, days) in [
            (Timeframe::FiveMinute, 3, 4),
            (Timeframe::FiveMinute, 20, 7),
            (Timeframe::ThirtyMinute, 40, 30),
        ] {
            let (fake, bars) = client();
            on_cme(&fake, "@ES");
            fake.pages.lock().unwrap().push_back(Ok(vec![]));
            bars.get_bars_session(
                &it("continuous:ES1!"),
                tf,
                today - back * DAY,
                today,
                Adjustment::Raw,
                EquitySession::Regular,
            )
            .await
            .unwrap();
            let asked = fake.asked.lock().unwrap().clone();
            assert_eq!(asked[0].duration.to_string(), format!("{days} D"), "{tf:?}");
        }
    }

    /// A 1 s ask is IB's `1 secs` bars, 1,800 S a request, the pages walking
    /// back from the end; a continuous future's to-now window counts seconds.
    #[tokio::test(start_paused = true)]
    async fn one_second_bars_are_asked_1_800_s_a_page() {
        let (fake, bars) = client();
        fake.pages.lock().unwrap().extend([
            Ok(vec![bar(MON + 3_500), bar(MON + 3_501)]),
            Ok(vec![bar(MON + 100)]),
            Ok(vec![]),
        ]);
        let got = bars
            .get_bars(&it("equity:AAPL"), Timeframe::OneSecond, MON, MON + 3_600)
            .await
            .unwrap();
        let times: Vec<i64> = got.iter().map(|b| b.time).collect();
        assert_eq!(times, [MON + 100, MON + 3_500, MON + 3_501]);
        let asked = fake.asked.lock().unwrap().clone();
        for page in &asked {
            assert_eq!(
                (page.size.to_string(), page.duration.to_string()),
                ("1 secs".into(), "1800 S".into())
            );
        }
        let ends: Vec<i64> = asked
            .iter()
            .map(|a| a.end.unwrap().unix_timestamp())
            .collect();
        assert_eq!(ends, [MON + 3_600, MON + 3_500, MON + 100]);

        let (fake, bars) = client();
        on_cme(&fake, "@ES");
        fake.pages.lock().unwrap().push_back(Ok(vec![]));
        let now = taji_plugin::clock::now().as_second();
        bars.get_bars_session(
            &it("continuous:ES1!"),
            Timeframe::OneSecond,
            now - 600,
            now,
            Adjustment::Raw,
            EquitySession::Regular,
        )
        .await
        .unwrap();
        let asked = fake.asked.lock().unwrap().clone();
        assert_eq!(asked[0].duration.to_string(), "600 S");
    }

    #[test]
    fn a_daily_bar_is_its_dates_utc_midnight() {
        let mut daily = bar(0);
        daily.date = BarTimestamp::Date(
            time::Date::from_calendar_date(2026, time::Month::September, 21).unwrap(),
        );
        assert_eq!(ohlcv(&(&daily).into(), false).unwrap().time, MON);
    }

    /// ibapi's `f64`s read as their shortest decimals, `1234.5678901` exactly;
    /// a fractional share is refused naming the vendor, a coin's kept.
    #[test]
    fn a_bar_reads_exactly_and_a_share_is_whole() {
        let mut b = bar(0);
        b.close = 1_234.567_890_1;
        b.volume = Some(100.0);
        assert_eq!(
            ohlcv(&(&b).into(), false).unwrap().close.to_string(),
            "1234.5678901"
        );
        b.volume = Some(10.5);
        assert_eq!(
            ohlcv(&(&b).into(), false).unwrap().volume,
            Decimal::from(10)
        );
        assert_eq!(
            ohlcv(&(&b).into(), true).unwrap().volume,
            Decimal::new(105, 1)
        );
    }

    /// IB's -1 volume (a bar with no volume) reads as none, 0.
    #[test]
    fn a_negative_volume_reads_0() {
        let mut b = bar(0);
        b.volume = Some(-1.0);
        assert_eq!(ohlcv(&(&b).into(), false).unwrap().volume, Decimal::ZERO);
    }

    /// IB serves no option daily bars (162 "No data of type EODChart … 'Option'",
    /// paper 2026-09-30): an option's day is its RTH `1 hour` TRADES bars
    /// folded, stamped at the date's UTC midnight.
    #[tokio::test(start_paused = true)]
    async fn an_options_day_folds_its_hours() {
        let (fake, bars) = client();
        let occ = "AAPL261218C00330000";
        fake.details(vec![ContractDetails {
            contract: crate::contract::contract_of(
                &crate::contract::untyped(occ).unwrap(),
                EquitySession::Regular,
            )
            .unwrap(),
            ..ContractDetails::default()
        }]);
        let hour = |t: i64, o: f64, h: f64, l: f64, c: f64, v: f64| Bar {
            open: o,
            high: h,
            low: l,
            close: c,
            volume: Some(v),
            wap: Some(0.0),
            ..bar(t)
        };
        // Monday and Tuesday, 13:30 and 14:30 UTC.
        let (mon, tue) = (MON + 48_600, MON + DAY + 48_600);
        fake.pages.lock().unwrap().extend([
            Ok(vec![
                hour(mon, 10.0, 12.0, 9.0, 11.0, 5.0),
                hour(mon + 3600, 11.0, 13.0, 10.5, 12.5, 7.0),
                hour(tue, 12.0, 12.5, 8.0, 9.0, 2.0),
            ]),
            Ok(vec![]),
        ]);
        let got = bars
            .get_bars(
                &crate::contract::untyped(occ).unwrap(),
                Timeframe::Daily,
                MON,
                MON + 2 * DAY,
            )
            .await
            .unwrap();
        let days: Vec<_> = got
            .iter()
            .map(|b| {
                let f = px::to_f64;
                (
                    b.time,
                    f(b.open),
                    f(b.high),
                    f(b.low),
                    f(b.close),
                    f(b.volume),
                )
            })
            .collect();
        assert_eq!(
            days,
            [
                (MON, 10.0, 13.0, 9.0, 12.5, 12.0),
                (MON + DAY, 12.0, 12.5, 8.0, 9.0, 2.0)
            ]
        );
        let asked = fake.asked.lock().unwrap().clone();
        assert_eq!(
            (asked[0].size, asked[0].what, asked[0].hours),
            (BarSize::Hour, WhatToShow::Trades, TradingHours::Regular)
        );
    }

    /// A span past 30 days pages the hours back 30 days at a time, and a day
    /// split across two pages folds whole.
    #[tokio::test(start_paused = true)]
    async fn an_options_days_page_back_and_fold_whole() {
        let (fake, bars) = client();
        let occ = "AAPL261218C00330000";
        fake.details(vec![ContractDetails {
            contract: crate::contract::contract_of(
                &crate::contract::untyped(occ).unwrap(),
                EquitySession::Regular,
            )
            .unwrap(),
            ..ContractDetails::default()
        }]);
        let hour = |t: i64, c: f64| Bar {
            open: c,
            high: c,
            low: c,
            close: c,
            volume: Some(1.0),
            wap: Some(0.0),
            ..bar(t)
        };
        let at = |day: i64, h: i64| MON + day * DAY + 48_600 + h * 3600;
        fake.pages.lock().unwrap().extend([
            Ok(vec![hour(at(30, 1), 3.0), hour(at(40, 0), 4.0)]),
            Ok(vec![hour(at(5, 0), 1.0), hour(at(30, 0), 2.0)]),
            Ok(vec![]),
        ]);
        let got = bars
            .get_bars(
                &crate::contract::untyped(occ).unwrap(),
                Timeframe::Daily,
                MON,
                MON + 45 * DAY,
            )
            .await
            .unwrap();
        let days: Vec<_> = got
            .iter()
            .map(|b| {
                (
                    b.time,
                    px::to_f64(b.open),
                    px::to_f64(b.close),
                    px::to_f64(b.volume),
                )
            })
            .collect();
        assert_eq!(
            days,
            [
                (MON + 5 * DAY, 1.0, 1.0, 1.0),
                (MON + 30 * DAY, 2.0, 3.0, 2.0),
                (MON + 40 * DAY, 4.0, 4.0, 1.0)
            ]
        );
        let ends: Vec<i64> = fake
            .asked
            .lock()
            .unwrap()
            .iter()
            .map(|a| a.end.unwrap().unix_timestamp())
            .collect();
        assert_eq!(ends, [MON + 45 * DAY, at(30, 1), at(5, 0)]);
    }

    /// IB refuses an identical request inside 15 s: the second is
    /// refused unsent, naming the release.
    #[tokio::test(start_paused = true)]
    async fn an_identical_history_request_inside_fifteen_seconds_is_refused() {
        let (fake, bars) = client();
        bars.get_bars(&it("equity:AAPL"), Timeframe::Daily, MON, MON + DAY)
            .await
            .unwrap();
        let sent = fake.asked.lock().unwrap().len();
        let refused = bars
            .get_bars(&it("equity:AAPL"), Timeframe::Daily, MON, MON + DAY)
            .await;
        assert!(
            matches!(
                refused,
                Err(BrokerageError::RateLimited {
                    retry_after_ms: 15_000
                })
            ),
            "{refused:?}"
        );
        assert_eq!(fake.asked.lock().unwrap().len(), sent);
        tokio::time::advance(Duration::from_secs(15)).await;
        assert!(
            bars.get_bars(&it("equity:AAPL"), Timeframe::Daily, MON, MON + DAY)
                .await
                .is_ok()
        );
    }

    /// A full window names when its oldest charge ages out, not ten minutes.
    #[tokio::test(start_paused = true)]
    async fn a_full_history_window_names_its_real_release() {
        let (_, bars) = client();
        fill(&bars.pacer, 1);
        tokio::time::advance(Duration::from_secs(30)).await;
        fill(&bars.pacer, PER_WINDOW - 1);
        let refused = bars.pacer.pace(&Contract::stock("AAPL").build(), 1);
        let release = u64::try_from((WINDOW - Duration::from_secs(30)).as_millis()).unwrap();
        assert!(
            matches!(refused, Err(IbkrError::RateLimited { retry_after_ms, .. }) if retry_after_ms == release),
            "{refused:?}"
        );
    }

    /// Fewer than six history requests on one contract in 2 s; the
    /// sixth is refused unsent, naming the release.
    #[tokio::test(start_paused = true)]
    async fn a_sixth_history_ask_on_one_contract_inside_two_seconds_is_refused() {
        let (fake, bars) = client();
        for i in 1..=5 {
            bars.get_bars(&it("equity:AAPL"), Timeframe::Daily, MON, MON + i * DAY)
                .await
                .unwrap();
        }
        let refused = bars
            .get_bars(&it("equity:AAPL"), Timeframe::Daily, MON, MON + 6 * DAY)
            .await;
        assert!(
            matches!(
                refused,
                Err(BrokerageError::RateLimited {
                    retry_after_ms: 2000
                })
            ),
            "{refused:?}"
        );
        assert_eq!(fake.asked.lock().unwrap().len(), 5);
    }

    /// Asks on two contracts leave at once: nothing spaces them.
    #[tokio::test(start_paused = true)]
    async fn history_asks_are_not_spaced() {
        let (fake, bars) = client();
        let start = tokio::time::Instant::now();
        for symbol in ["AAPL", "MSFT"] {
            fake.details(vec![ContractDetails {
                contract: Contract::stock(symbol).build(),
                ..ContractDetails::default()
            }]);
            bars.get_bars(
                &crate::contract::untyped(symbol).unwrap(),
                Timeframe::Daily,
                MON,
                MON + DAY,
            )
            .await
            .unwrap();
        }
        assert_eq!(fake.asked.lock().unwrap().len(), 2);
        assert_eq!(tokio::time::Instant::now(), start);
    }

    /// A page refused after one landed ends the read with that page's bars,
    /// covering from where the pager stopped to the end.
    #[tokio::test(start_paused = true)]
    async fn a_refused_page_keeps_the_pages_before_it() {
        let (fake, bars) = client();
        let wed = MON + 2 * DAY + 50_400;
        fake.pages.lock().unwrap().extend([
            Ok(vec![bar(wed), bar(wed + 60)]),
            Err(IbkrError::RateLimited {
                message: "pacing".into(),
                retry_after_ms: 5000,
            }),
        ]);
        let got = bars
            .get_bars(&it("equity:AAPL"), Timeframe::OneMinute, MON, MON + 3 * DAY)
            .await;
        match got {
            Err(BrokerageError::RateLimitedPart {
                retry_after_ms,
                bars,
                from,
            }) => {
                assert_eq!(retry_after_ms, 5000);
                assert_eq!(
                    bars.iter().map(|b| b.time).collect::<Vec<_>>(),
                    [wed, wed + 60]
                );
                assert_eq!(from, wed);
            }
            other => panic!("{other:?}"),
        }
    }

    /// A `24h` answer keeps both venues' pages in order, tagged, and parses
    /// alone to what the read answers, each figure exact.
    #[tokio::test(start_paused = true)]
    async fn a_raw_answer_parses_to_the_read_with_no_client() {
        let (three, five) = (MON + 7 * 3600, MON + 9 * 3600);
        let span = (three, five + 60);
        let exact = |t| Bar {
            close: 1_234.567_890_1,
            wap: Some(f64::NAN),
            ..bar(t)
        };
        let script = |fake: &FakeTws| {
            fake.pages.lock().unwrap().extend([
                Ok(vec![bar(three), bar(five)]),
                Ok(vec![exact(three), exact(five)]),
            ]);
        };
        let (fake, bars) = client();
        script(&fake);
        let raw = bars
            .get_bars_session_raw(
                &it("equity:AAPL"),
                Timeframe::OneMinute,
                span.0,
                span.1,
                Adjustment::Split,
                EquitySession::H24,
            )
            .expect("offered")
            .await
            .unwrap();
        assert_eq!(raw.format, BARS_FORMAT);
        assert_eq!(raw.pages.len(), 2);
        let venues: Vec<&str> = raw
            .request
            .iter()
            .map(|r| r["params"]["exchange"].as_str().unwrap())
            .collect();
        assert_eq!(venues, ["SMART", "OVERNIGHT"]);
        let body = Bytes::from(raw.pages.concat());
        let parsed = parse_bars(
            BARS_FORMAT,
            &[body],
            &it("equity:AAPL"),
            Timeframe::OneMinute,
            span,
        )
        .unwrap();
        let got: Vec<(i64, String, Option<String>)> = parsed
            .iter()
            .map(|b| {
                (
                    b.time,
                    b.close.to_string(),
                    b.vwap.map(|wap| wap.to_string()),
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                (three, "1234.5678901".into(), None),
                (five, "1.5".into(), Some("1.2".into())),
            ]
        );
        let (fake, bars) = client();
        script(&fake);
        let read = bars
            .get_bars_session(
                &it("equity:AAPL"),
                Timeframe::OneMinute,
                span.0,
                span.1,
                Adjustment::Split,
                EquitySession::H24,
            )
            .await
            .unwrap();
        assert_eq!(format!("{read:?}"), format!("{parsed:?}"));
    }

    #[test]
    fn another_format_is_refused() {
        let refused = parse_bars(
            "ibkr.bars.v0",
            &[],
            &it("equity:AAPL"),
            Timeframe::Daily,
            (0, 1),
        );
        assert!(matches!(refused, Err(BrokerageError::Provider(_))));
    }
}
