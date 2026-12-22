//! The window's live bars as a [`LiveStream`], and its quotes and prints: the [`super::run`] task's rows, fanned out
//! to the hub's consumers.
//!
//! Its bars holds are the charts' mains and comparisons, which [`super::charts::Charts`] chooses off
//! [`WindowStream::chart_holds`]; a row goes out only to a held symbol's consumers, as a removed comparison streams on.
//! A row is the whole bar, so each row goes out forming and a minute's last row goes out closed by the next minute's
//! first. Nothing replays across a lapse: a minute missed is another provider's history to fill.
//!
//! Its tick holds ([`WindowStream::hold_ticks`]) are an equity's, an index's or a pair's `Quote`, `Trade` and
//! `TradeETH` rows, which the page receives for the rows Taji's watchlists draw, and a dated future's, which it
//! receives for chart 1's front contract and the rows of Taji's futures list. A print goes out once and in order: one no newer than the last sent, or
//! the same, as a reconnect's snapshot resends, is dropped. A quote carries the newest `Trade` row's day volume. A
//! row's quotes go out only for the symbols the window serves ([`WindowStream::serve`]), which the poll's rotation
//! leaves out; a future's always, as no poll quotes it. A lapse serves none, so every row's quote hold is the poll's
//! again, and ends each trades hold and future quote hold, which have no other upstream here.
//!
//! An option contract is in view while its `Quote` rows keep arriving ([`IN_VIEW`]): its quote holds take the window's
//! rows, the poll's rotation leaves it out, and its rows go to each live chain holding it
//! ([`WindowStream::hold_chain`]). Its prints are its trades holds' at any time.
//!
//! Its statistics holds ([`WindowStream::hold_statistics`]) are an equity's, the chain widget's underlying's
//! `Underlying`, `Series`, `Summary` and `Configuration` (`optstat`) rows, and a future's or an option contract's
//! `Summary` rows, a continuous its front contract's ([`live_statistics`]), each frame's sent as one batch. A new hold is
//! first sent the newest such rows already come, before ready too ([`WindowStream::feed_ticks`],
//! [`WindowStream::keep_stated`]), so a quiet symbol's pane is not empty until its next row. A lapse ends them and
//! forgets those rows; a future's also ends once chart 1's main moves off it
//! ([`WindowStream::lapse_statistics`]).
//!
//! Its depth holds ([`WindowStream::hold_depth`]) are an equity's `NTV`, a future's `GLBX` and a pair's `AGGREGATE`
//! book off the chart's `Order` rows, each folded a frame at a time ([`book::Book`]), before ready too
//! ([`WindowStream::feed_book`]), and sent whole to the holds of its symbol alone; a continuous holds its front
//! contract's book. A lapse ends them, and a future's or pair's also ends once chart 1's main is another's
//! ([`WindowStream::lapse_books`]). An equity's book is served while the page subscribes its `Order` rows
//! ([`WindowStream::serve_books`]), the poll's otherwise; a book it no longer subscribes is forgotten.
//!
//! Its deep store ([`WindowStream::load`], [`WindowStream::extend`]) keeps each series the page carries at a hub
//! interval, held or not: the snapshot a reload sends and the live rows after it, [`DEEP_ROWS`] at most, which
//! [`WindowStream::history`] answers a range of once the snapshot is whole. A history ask the store cannot answer yet
//! is a bars need ([`WindowStream::need`]) a chart carries like a bars hold, a future's or a pair's at 1m kept
//! [`HISTORY_KEPT`] past its answer so the live stream that follows finds it carried, and a read at its interval
//! ([`WindowStream::read`]): a chart has one interval, so a read at another than 1m takes a chart no live hold rides,
//! kept as long for the next such read ([`ChartHolds::kept`]), refused while none is ([`WindowStream::free`]) and
//! while a read at another such interval runs.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use rust_decimal::Decimal;
use serde_json::Value;
use taji_plugin::vendor::brokerage::calendar;
use taji_plugin::vendor::brokerage::data_request::{
    Interval, continuous_rank, future_root, is_dated_future,
};
use taji_plugin::vendor::brokerage::reference::{Stat, depth, statistics};
use taji_plugin::vendor::brokerage::traits::LiveStream;
use taji_plugin::vendor::brokerage::{
    BarEvent, BrokerageError, DataProduct, Instrument, InstrumentClass, OptionRight, StreamStatus,
    Subject,
};
use taji_plugin::vendor::types::{BarSnapshot, OHLCV, Timeframe};
use taji_plugin::vendor::{TickEvent, ticks};
use tokio::sync::{Notify, broadcast, mpsc};
use tokio::time::Instant;

use super::chart::ChartHolds;
use super::dxlink::{self, Book, Kind, OrderRow, Print, book};
use super::refusals::{self, ChainTarget};
use crate::mcp::poll::RhPoller;

/// Events one fan-out buffers per consumer.
const DEPTH: usize = 1024;

/// The rows kept of one carried series: a reload's deep snapshot is about 8,000.
pub(crate) const DEEP_ROWS: usize = 8_000;

/// How long a history ask awaits the store: at 1m the charts' steps ahead of its own, 4 to 5 s each (measured live
/// 2026-12-21); at another interval its write, a reload (about 4 s) and the first row (2.1-5.6 s after it).
pub(crate) const HISTORY_WAIT: Duration = Duration::from_secs(30);

/// How long a 1m history need, and the chart of a read at another interval, stay held after the answer.
pub(crate) const HISTORY_KEPT: Duration = Duration::from_secs(60);

type BoxFut<'a, T> =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<T, BrokerageError>> + Send + 'a>>;

/// A wake to the window task: a new bars symbol is held, so its chart may need steering.
pub(crate) struct Control;

/// One bars symbol's fan-out.
struct Held {
    tx: broadcast::Sender<BarEvent>,
    /// The item's [`Subject::key`], each bar's symbol.
    key: String,
    /// The newest minute sent: an older row revises a minute the hub already closed.
    newest: i64,
    /// The newest minute's last row since the last lapse: a `Candle` row is the whole bar, so this is the close the
    /// next minute's first row sends.
    last: Option<OHLCV>,
}

/// One carried series' bars by start.
#[derive(Default)]
struct Series {
    bars: BTreeMap<i64, OHLCV>,
    /// The bars' implied volatility by start, where the row stated one.
    implied: BTreeMap<i64, Decimal>,
    /// The deep snapshot's last row has come.
    whole: bool,
}

impl Series {
    fn put(&mut self, bar: OHLCV, implied: Option<Decimal>) {
        match implied {
            Some(iv) => self.implied.insert(bar.time, iv),
            None => self.implied.remove(&bar.time),
        };
        self.bars.insert(bar.time, bar);
        while self.bars.len() > DEEP_ROWS {
            if let Some((time, _)) = self.bars.pop_first() {
                self.implied.remove(&time);
            }
        }
    }
}

/// One symbol's quotes and prints.
struct Ticked {
    class: InstrumentClass,
    /// The item's [`Subject::key`], each tick's symbol.
    key: String,
    /// As the page spells it.
    spelled: String,
    quotes: broadcast::Sender<TickEvent>,
    trades: broadcast::Sender<TickEvent>,
    /// The last book sent, re-sent when the day volume moves.
    book: Option<Book>,
    /// The newest print sent.
    printed: Option<Print>,
    /// The newest `Trade` row's day volume sent.
    volume: Option<Decimal>,
}

impl Ticked {
    fn of(&self) -> ticks::Of<'_> {
        (&self.key, self.class, crate::provider())
    }

    /// `book` as a quote, the day volume on it. No sizes: the poll states none, and a symbol moves between the two.
    fn quote(&self, book: Book) -> Option<TickEvent> {
        let ns = book.at_ms.map(|ms| ms * 1_000_000);
        let mut quote = ticks::quote_tick(
            self.of(),
            [book.bid, book.ask, None, None],
            (ns, ticks::now_ns()),
            None,
        )?;
        quote.volume = self.volume;
        Some(TickEvent::Quote(quote))
    }

    /// `print` as a trade unless it is no newer than the last sent or the same.
    fn print(&mut self, print: Print) -> Option<TickEvent> {
        if let Some(last) = self.printed
            && (last == print || print.at_ms < last.at_ms)
        {
            return None;
        }
        let ns = print.at_ms.map(|ms| ms * 1_000_000);
        let trade = ticks::trade_tick(self.of(), (print.price, None), (ns, ticks::now_ns()), None)?;
        self.printed = Some(print);
        self.volume = print.day_volume.or(self.volume);
        Some(TickEvent::Trade(trade))
    }

    fn held(&self) -> bool {
        self.quotes.receiver_count() + self.trades.receiver_count() > 0
    }
}

/// One option contract's row the page pushed, as its live chain folds it.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Pushed {
    Quote(Book),
    Print(Print),
    Greeks(dxlink::Greeks),
    Day(dxlink::Day),
}

impl Pushed {
    /// `row`'s option contract, as the page spells it, and what it pushed; `None` for any other row.
    fn of(row: &Value) -> Option<(&str, Self)> {
        let (symbol, pushed) = (dxlink::quote(row).map(|(s, b)| (s, Self::Quote(b))))
            .or_else(|| dxlink::print(row).map(|(s, p)| (s, Self::Print(p))))
            .or_else(|| dxlink::greeks(row).map(|(s, g)| (s, Self::Greeks(g))))
            .or_else(|| dxlink::summary(row).map(|(s, d)| (s, Self::Day(d))))?;
        symbol.starts_with('.').then_some((symbol, pushed))
    }
}

/// One option contract a live chain holds.
struct Chained {
    /// As the poll holds it: its OCC symbol, upper case.
    occ: String,
    tx: broadcast::Sender<Pushed>,
}

/// An option contract is in view while its `Quote` rows arrive at least this often, as a served quote's (the
/// page may keep a contract's subscription after it scrolls out, so its rows, not the subscription, decide).
const IN_VIEW: Duration = Duration::from_secs(30);

/// One symbol's statistics hold.
struct Stated {
    /// The item's [`Subject::key`], each row's symbol.
    key: String,
    /// A continuous, which takes its front contract's rows ([`of_root`]).
    front: bool,
    tx: broadcast::Sender<TickEvent>,
}

/// A row as its statistics, named `key`, first seen at `now` (ns): an underlying's `Underlying` 30-day `iv`,
/// `call_volume` and `put_volume` at its time; its `Series`' `expiry_iv`, its `ts_ref` the expiration's UTC midnight
/// (dxFeed's day id); any symbol's `Summary` day `open`, `high` and `low`, and a future's or an option's
/// `open_interest`, a quantity; an underlying's `Configuration` `optstat` words (a `NaN` or absent figure none; its
/// per-delta volumes no word). Its `dayClosePrice` is no `close` nor `settlement`, as Legend's `Summary` states no final-close flag.
pub(crate) fn live_statistics(row: &Value, key: &str, now: i64) -> Vec<statistics::Row> {
    let ns = |ms: Option<i64>| ms.map_or(now, |ms| ms.saturating_mul(1_000_000));
    let mut figures: Vec<(Stat, Option<Decimal>, i64, Option<i64>)> = Vec::new();
    if let Some((_, u)) = dxlink::underlying(row) {
        let at = ns(u.at_ms);
        figures.extend([
            (Stat::Iv, u.iv, at, None),
            (Stat::CallVolume, u.call_volume, at, None),
            (Stat::PutVolume, u.put_volume, at, None),
        ]);
    } else if let Some((_, o)) = dxlink::optstat(row) {
        figures.extend(
            [
                (Stat::Iv, o.iv),
                (Stat::Hv, o.hv),
                (Stat::IvHigh52w, o.iv_high_52w),
                (Stat::IvLow52w, o.iv_low_52w),
                (Stat::HvHigh52w, o.hv_high_52w),
                (Stat::HvLow52w, o.hv_low_52w),
                (Stat::IvPercentile, o.iv_percentile),
                (Stat::CallVolume, o.call_volume),
                (Stat::PutVolume, o.put_volume),
                (Stat::PutCallVolume, o.put_call_ratio),
                (Stat::Vwap, o.vwap),
                (Stat::CallAtBid, o.call_below_bid),
                (Stat::CallAtMid, o.call_between),
                (Stat::CallAtAsk, o.call_over_ask),
                (Stat::PutAtBid, o.put_below_bid),
                (Stat::PutAtMid, o.put_between),
                (Stat::PutAtAsk, o.put_over_ask),
                (Stat::OptionAtBid, o.total_below_bid),
                (Stat::OptionAtMid, o.total_between),
                (Stat::OptionAtAsk, o.total_over_ask),
            ]
            .map(|(stat, figure)| (stat, figure, now, None)),
        );
    } else if let Some((_, e)) = dxlink::series(row) {
        let midnight = e.expiration.checked_mul(86_400 * 1_000_000_000);
        figures.push((Stat::ExpiryIv, Some(e.iv), now, midnight));
    } else if let Some((symbol, day)) = dxlink::summary(row) {
        figures.extend([
            (Stat::Open, day.open, now, None),
            (Stat::High, day.high, now, None),
            (Stat::Low, day.low, now, None),
        ]);
        // A contract's alone: an equity has no open interest.
        if symbol.starts_with(['.', '/']) {
            figures.push((Stat::OpenInterest, day.open_interest, now, None));
        }
    }
    (figures.into_iter())
        .filter_map(|(stat, figure, ts_event, ts_ref)| {
            let figure = Some(figure?);
            let (price, quantity) = match stat {
                Stat::OpenInterest => (None, figure),
                _ => (figure, None),
            };
            Some(statistics::Row {
                symbol: key.to_string(),
                ts_event,
                ts_init: now,
                ts_ref,
                stat: Some(stat),
                price,
                quantity,
                ..Default::default()
            })
        })
        .collect()
}

/// US equities' trading day at `now_ns`: its New York date, else the last session day before it.
fn trading_day(now_ns: i64) -> Option<jiff::civil::Date> {
    let mut date = (jiff::Timestamp::from_nanosecond(now_ns.into()).ok()?)
        .in_tz("America/New_York")
        .ok()?
        .date();
    while !calendar::is_session_day(date) {
        date = date.yesterday().ok()?;
    }
    Some(date)
}

/// Whether `ms` (UTC) falls on `day`'s New York date or later; any instant while the day is unknown.
fn on_or_after(ms: i64, day: Option<jiff::civil::Date>) -> bool {
    let date = (jiff::Timestamp::from_millisecond(ms).ok())
        .and_then(|ts| ts.in_tz("America/New_York").ok())
        .map(|at| at.date());
    day.is_none_or(|day| date.is_some_and(|date| date >= day))
}

/// One symbol's depth.
struct Deep {
    /// The item's [`Subject::key`], each row's symbol.
    key: String,
    /// As the page spells it; a continuous as its root (`/MES`).
    spelled: String,
    /// The book's `source`.
    source: &'static str,
    /// A continuous, which takes its front contract's book: any dated contract of its root the chart shows.
    front: bool,
    tx: broadcast::Sender<TickEvent>,
}

impl Deep {
    /// Whether the book of `symbol`, as the page spells it, from `source` is this hold's.
    fn takes(&self, symbol: &str, source: &str) -> bool {
        self.source == source && of_root(&self.spelled, self.front, symbol)
    }
}

/// Whether `symbol`, as the page spells it, is the hold spelled `spelled`'s: that symbol, or, for a continuous
/// (`front`), any dated contract of its root the page streams.
fn of_root(spelled: &str, front: bool, symbol: &str) -> bool {
    let symbol = symbol.split_once('{').map_or(symbol, |(root, _)| root);
    spelled == symbol
        || front
            && (symbol.strip_prefix('/'))
                .filter(|dated| is_dated_future(dated))
                .and_then(future_root)
                .is_some_and(|root| spelled.strip_prefix('/') == Some(root))
}

/// The Level 2 source the window folds for each class: Nasdaq TotalView, CME Globex, the pairs' aggregate.
const SOURCES: [&str; 3] = ["NTV", "GLBX", "AGGREGATE"];

/// `item` as the page spells its book, the book's source, and whether it is a continuous ([`Deep::front`]).
fn spell_book(item: &Subject) -> Result<(String, &'static str, bool), BrokerageError> {
    match item {
        Subject::Instrument(Instrument::Future { .. }) => {
            Ok((format!("/{}", item.key()), SOURCES[1], false))
        }
        Subject::Continuous { .. } => Ok((spell(item)?, SOURCES[1], true)),
        Subject::Instrument(Instrument::Equity { .. }) => Ok((spell(item)?, SOURCES[0], false)),
        Subject::Instrument(Instrument::Crypto { .. }) => Ok((spell(item)?, SOURCES[2], false)),
        _ => Err(BrokerageError::Unsupported(format!(
            "Robinhood's window streams an equity's, a future's or a pair's depth, not {item}'s"
        ))),
    }
}

/// The window task's end of the stream: where a new symbol wakes it, and why the window is down while it is.
pub(crate) struct WindowEnd {
    pub orders: mpsc::UnboundedSender<Control>,
    pub down: Arc<Mutex<Option<String>>>,
}

struct Inner {
    end: WindowEnd,
    /// Each held bars symbol, as the window's tap spells it.
    subs: Mutex<HashMap<String, Held>>,
    status: broadcast::Sender<StreamStatus>,
    /// Each tick hold, by its item's key.
    ticks: Mutex<HashMap<String, Ticked>>,
    /// The symbols, as the page spells them, whose quotes the window serves.
    serving: Mutex<BTreeSet<String>>,
    /// Each future root (`/MNQ`) in Taji's futures widget -> its dated front contract (`/MNQH27`).
    future_fronts: Mutex<BTreeMap<String, String>>,
    /// Each option contract, as the page spells it, by when its last `Quote` row came: in view within [`IN_VIEW`].
    pushed: Mutex<HashMap<String, Instant>>,
    /// Each contract a live chain holds, as the page spells it.
    chained: Mutex<HashMap<String, Chained>>,
    /// The poll whose rotation leaves out what the window serves.
    poll: Mutex<Weak<RhPoller>>,
    /// Each statistics hold, by its symbol as the page spells it.
    stats: Mutex<HashMap<String, Stated>>,
    /// The newest `Summary`, `Configuration`, `Underlying` and `Series` row of each symbol the page subscribes, by that symbol as the
    /// page spells it, kind and a `Series` row's expiration, with when it came (ns): a new statistics hold's first batch.
    stated: Mutex<HashMap<StatedKey, (Value, i64)>>,
    /// Each depth hold, by its item's key.
    depth: Mutex<HashMap<String, Deep>>,
    /// Each book the page receives, by its symbol as the page spells it and its source.
    books: Mutex<HashMap<(String, String), book::Book>>,
    /// The symbols, as the page spells them, whose `Order` rows the page subscribes.
    ordered: Mutex<BTreeSet<String>>,
    /// Each carried deep series, by its symbol as the window's tap spells it and its interval.
    deep: Mutex<HashMap<(String, Interval), Series>>,
    /// The interval other than 1m the history reads in flight are at, and how many.
    reading: Mutex<Option<(Interval, usize)>>,
    /// A chart no live hold rides, or the read's, as the window task last chose.
    free: Mutex<bool>,
    /// Each history ask's bars need, as the window's tap spells it, at its interval, held until the instant.
    needs: Mutex<HashMap<(String, Interval), Instant>>,
    /// Until when the chart of the last read answered at another interval than 1m is kept from a live hold.
    kept: Mutex<Option<Instant>>,
    /// Told when a deep snapshot ends.
    loaded: Notify,
    /// Lapsed and not up since: held across each delivery and the lapse, so a frame the pump read as ready before a
    /// lapse reaches no hold taken after it.
    lapsed: Mutex<bool>,
}

/// A stated row's symbol as the page spells it, its kind, and a `Series` row's expiration.
type StatedKey = (String, Kind, Option<i64>);

/// The window's live bars.
pub(crate) struct WindowStream(Inner);

pub(crate) fn locked<T>(lock: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    lock.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The tier the window's live hold rides: the page's live `Candle` rows are 1m.
const LIVE: Interval = Interval::OneMinute;

/// `interval`'s `Candle` series key on the page, as written by Legend's `{amount, unit}`: the amount unless
/// 1, then `s`, `m`, `h` or `d`.
pub(crate) fn series_key(interval: Interval) -> &'static str {
    match interval {
        Interval::OneSecond => "=s",
        Interval::OneMinute => "=m",
        Interval::FiveMinute => "=5m",
        Interval::HalfHour => "=30m",
        Interval::Hour => "=h",
        Interval::FourHour => "=4h",
        Interval::Daily => "=d",
    }
}

/// The hub interval of a candle symbol's series key (`/MES:XCME{=h,tho=false}`); `None` for another.
pub(crate) fn interval_of(symbol: &str) -> Option<Interval> {
    let key = super::tap::attributes(symbol).find(|a| a.starts_with('='))?;
    Interval::ALL.into_iter().find(|i| series_key(*i) == key)
}

/// A row's series: its symbol as the window's tap spells it, and its interval.
fn series_of(row: &Value) -> Option<(&str, Interval, Option<OHLCV>)> {
    let (symbol, bar) = dxlink::candle(row)?;
    Some((symbol, interval_of(row["eventSymbol"].as_str()?)?, bar))
}

/// One history read in flight at another interval than 1m, `None` at 1m; it ends when dropped.
pub(crate) struct Reading<'a>(Option<&'a WindowStream>);

impl Drop for Reading<'_> {
    fn drop(&mut self) {
        let Some(stream) = self.0 else {
            return;
        };
        let mut reading = locked(&stream.0.reading);
        if let Some((_, n)) = reading.as_mut() {
            *n -= 1;
            if *n == 0 {
                *reading = None;
            }
        }
    }
}

/// Whether the window's stream, not the poll, serves `item`'s bars.
pub(crate) fn windowed(item: &Subject) -> bool {
    matches!(
        item,
        Subject::Continuous { .. }
            | Subject::Instrument(Instrument::Future { .. } | Instrument::Crypto { .. })
    )
}

/// `item` as the page spells its watchlist rows: an equity's or a pair's as its bars ([`spell`]), an index's without
/// its `$` (`SPX`).
///
/// # Errors
/// [`BrokerageError::Unsupported`] for any other item.
pub(crate) fn spell_row(item: &Subject) -> Result<String, BrokerageError> {
    match item {
        Subject::Instrument(Instrument::Index { symbol }) => (symbol.strip_prefix('$'))
            .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_uppercase()))
            .map(str::to_string)
            .ok_or_else(|| {
                BrokerageError::Unsupported(format!("Robinhood's window draws no row for {item}"))
            }),
        Subject::Instrument(
            Instrument::Equity { .. } | Instrument::Crypto { .. } | Instrument::Option { .. },
        ) => spell(item),
        _ => Err(BrokerageError::Unsupported(format!(
            "Robinhood's window draws an equity's, an option's, an index's or a pair's row, not {item}'s"
        ))),
    }
}

/// A served symbol as the poll asks it: a pair dashed (`BTC-USD`), an equity as it is.
fn polled(spelled: &str) -> String {
    spelled
        .split_once(':')
        .map_or_else(|| spelled.to_string(), |(pair, _)| pair.replace('/', "-"))
}

/// `item` as the window's tap keys it: an equity of 1-5 letters A-Z, an option as dxLink spells it
/// (`.SPY261224C500`: the root, `yymmdd`, `C` or `P`, the strike without trailing zeros), a USD pair
/// (`BTC/USD:CXBITS`), or a future's front continuous as its root (`/MNQ`), since Legend charts no dated contract.
///
/// # Errors
/// [`BrokerageError::Unsupported`] for any other item.
pub(crate) fn spell(item: &Subject) -> Result<String, BrokerageError> {
    let none = || {
        BrokerageError::Unsupported(format!(
            "Robinhood's window streams an equity's, a crypto's or a future's bars, not {item}'s"
        ))
    };
    match item {
        Subject::Instrument(Instrument::Equity { symbol })
            if (1..=5).contains(&symbol.len())
                && symbol.bytes().all(|b| b.is_ascii_uppercase()) =>
        {
            Ok(symbol.clone())
        }
        Subject::Instrument(Instrument::Option {
            root,
            expiry,
            strike,
            right,
        }) => Ok(format!(
            ".{root}{:02}{:02}{:02}{}{}",
            expiry.year() % 100,
            expiry.month(),
            expiry.day(),
            match right {
                OptionRight::Call => 'C',
                OptionRight::Put => 'P',
            },
            strike.normalize()
        )),
        Subject::Instrument(Instrument::Crypto { pair }) => match pair.split_once('/') {
            // Every pair Robinhood lists is in USD; `CXBITS` is measured on BTC.
            Some((base, "USD")) => Ok(format!("{base}/USD:CXBITS")),
            _ => Err(none()),
        },
        Subject::Instrument(Instrument::Future { .. }) => Err(BrokerageError::Unsupported(
            "Robinhood's window charts a future's front continuous alone".into(),
        )),
        Subject::Continuous { spelling } => {
            if continuous_rank(spelling) != Some(0) {
                return Err(BrokerageError::Unsupported(format!(
                    "{item}: only the front contract trades; pick a dated contract"
                )));
            }
            Ok(format!("/{}", future_root(spelling).ok_or_else(none)?))
        }
        _ => Err(none()),
    }
}

impl WindowStream {
    /// The stream the window task at `end` carries.
    pub(crate) fn window(end: WindowEnd) -> Self {
        Self(Inner {
            end,
            subs: Mutex::default(),
            status: broadcast::channel(16).0,
            ticks: Mutex::default(),
            serving: Mutex::default(),
            future_fronts: Mutex::default(),
            pushed: Mutex::default(),
            chained: Mutex::default(),
            poll: Mutex::default(),
            stats: Mutex::default(),
            stated: Mutex::default(),
            depth: Mutex::default(),
            books: Mutex::default(),
            ordered: Mutex::default(),
            deep: Mutex::default(),
            reading: Mutex::default(),
            free: Mutex::new(true),
            needs: Mutex::default(),
            kept: Mutex::default(),
            loaded: Notify::new(),
            lapsed: Mutex::default(),
        })
    }

    /// `poll` is the one whose rotation leaves out the symbols the window serves.
    pub(crate) fn rotates(&self, poll: &Arc<RhPoller>) {
        *locked(&self.0.poll) = Arc::downgrade(poll);
    }

    /// The symbols, as the page spells them, whose `Quote` rows the page receives now: their quote holds take the
    /// window's rows and the poll's rotation asks none of them; every other is the poll's again.
    pub(crate) fn serve(&self, spelled: BTreeSet<String>) {
        *locked(&self.0.serving) = spelled;
        self.rotate();
    }

    /// Updates the future root (`/MNQ`) -> dated front contract (`/MNQH27`) map read off Taji's futures widget.
    pub(crate) fn set_future_fronts(&self, fronts: BTreeMap<String, String>) {
        *locked(&self.0.future_fronts) = fronts;
    }

    /// Whether the window serves `item`'s quotes: a symbol [`WindowStream::serve`] names, or an option in view.
    pub(crate) fn serves(&self, item: &Subject) -> bool {
        spell_row(item).is_ok_and(|spelled| {
            locked(&self.0.serving).contains(&spelled) || self.in_view().contains(&spelled)
        })
    }

    /// The option contracts in view, as the page spells them; those out of it forgotten.
    pub(crate) fn in_view(&self) -> BTreeSet<String> {
        let now = Instant::now();
        let mut pushed = locked(&self.0.pushed);
        pushed.retain(|_, at| now < *at + IN_VIEW);
        pushed.keys().cloned().collect()
    }

    /// The poll's rotation leaves out each served symbol and each held contract in view.
    fn rotate(&self) {
        let Some(poll) = locked(&self.0.poll).upgrade() else {
            return;
        };
        let in_view = self.in_view();
        let mut out: BTreeSet<String> = locked(&self.0.serving).iter().map(|s| polled(s)).collect();
        out.extend(
            (locked(&self.0.ticks).values())
                .filter(|t| t.class == InstrumentClass::Option && in_view.contains(&t.spelled))
                .map(|t| t.key.to_uppercase()),
        );
        out.extend(
            (locked(&self.0.chained).iter())
                .filter(|(spelled, _)| in_view.contains(*spelled))
                .map(|(_, c)| c.occ.clone()),
        );
        poll.serving(out);
    }

    /// A receiver per option contract of `contracts`, in order, of the rows the page pushes for it ([`Pushed`]): a
    /// live chain's. A contract the window cannot spell gets a receiver nothing reaches.
    pub(crate) fn hold_chain(&self, contracts: &[Subject]) -> Vec<broadcast::Receiver<Pushed>> {
        let mut chained = locked(&self.0.chained);
        chained.retain(|_, c| c.tx.receiver_count() > 0);
        (contracts.iter())
            .map(|item| match spell(item) {
                Ok(spelled) => (chained.entry(spelled))
                    .or_insert_with(|| Chained {
                        occ: item.key().to_uppercase(),
                        tx: broadcast::channel(DEPTH).0,
                    })
                    .tx
                    .subscribe(),
                Err(_) => broadcast::channel(1).0.subscribe(),
            })
            .collect()
    }

    /// The symbols, as the page spells them, whose statistics rows the page subscribes now: the newest rows of every
    /// other are forgotten, so a dropped subscription or a reload's lost one replays nothing.
    pub(crate) fn keep_stated(&self, spelled: &BTreeSet<String>) {
        locked(&self.0.stated).retain(|(symbol, _, _), _| spelled.contains(symbol));
    }

    /// The symbols, as the page spells them, whose `Order` rows the page subscribes now: an equity's book is the
    /// window's while it is among them, which the poll's book call leaves out, the poll's otherwise. Every other's
    /// book is forgotten: a new subscription's snapshot makes it whole again.
    pub(crate) fn serve_books(&self, spelled: BTreeSet<String>) {
        if let Some(poll) = locked(&self.0.poll).upgrade() {
            poll.serving_books(spelled.clone());
        }
        locked(&self.0.books).retain(|(symbol, _), _| spelled.contains(symbol));
        *locked(&self.0.ordered) = spelled;
    }

    /// Whether the window serves `item`'s book: an equity's `NTV` while the page subscribes its `Order` rows.
    pub(crate) fn serves_book(&self, item: &Subject) -> bool {
        matches!(item, Subject::Instrument(Instrument::Equity { .. }))
            && spell(item).is_ok_and(|spelled| locked(&self.0.ordered).contains(&spelled))
    }

    /// Each symbol a consumer holds `product` of, its class and as the page spells it: what Taji's watchlists carry,
    /// so no future.
    pub(crate) fn held(&self, product: DataProduct) -> BTreeSet<(InstrumentClass, String)> {
        (locked(&self.0.ticks).values())
            .filter(|t| t.class != InstrumentClass::Future)
            .filter(|t| match product {
                DataProduct::Quotes => t.quotes.receiver_count() > 0,
                DataProduct::Trades => t.trades.receiver_count() > 0,
                _ => false,
            })
            .map(|t| (t.class, t.spelled.clone()))
            .collect()
    }

    /// A receiver of `item`'s quotes (each a [`TickEvent::Quote`] or a [`TickEvent::Trade`] for its last) or of its
    /// prints ([`TickEvent::Trade`]), its hold new unless held, and the window woken for a new one.
    ///
    /// # Errors
    /// [`BrokerageError::Unsupported`] for an item neither a dated future nor one the page draws a row of, or another
    /// product.
    pub(crate) fn hold_ticks(
        &self,
        item: &Subject,
        product: DataProduct,
    ) -> Result<broadcast::Receiver<TickEvent>, BrokerageError> {
        let spelled = match item {
            Subject::Instrument(Instrument::Future { .. }) => format!("/{}", item.key()),
            _ => spell_row(item)?,
        };
        let class = item.class().ok_or_else(|| {
            BrokerageError::Unsupported(format!("Robinhood's window draws no row for {item}"))
        })?;
        let key = item.key();
        let mut held = locked(&self.0.ticks);
        held.retain(|k, t| *k == key || t.held());
        let new = !held.contains_key(&key);
        let ticked = held.entry(key.clone()).or_insert_with(|| Ticked {
            class,
            key,
            spelled,
            quotes: broadcast::channel(DEPTH).0,
            trades: broadcast::channel(DEPTH).0,
            book: None,
            printed: None,
            volume: None,
        });
        let rx = match product {
            DataProduct::Quotes => ticked.quotes.subscribe(),
            DataProduct::Trades => ticked.trades.subscribe(),
            _ => {
                return Err(BrokerageError::Unsupported(format!(
                    "Robinhood's window streams quotes and trades, not {}",
                    product.wire()
                )));
            }
        };
        drop(held);
        if new {
            let _ = self.0.end.orders.send(Control);
        }
        Ok(rx)
    }

    /// [`Self::feed_ticks`] with the window ready.
    #[cfg(test)]
    pub(crate) fn deliver_ticks(&self, rows: Vec<Value>) {
        self.feed_ticks(rows, true);
    }

    /// The page's `Quote`, `Trade` and `TradeETH` rows to their holds while `emit` (the window ready) and not lapsed:
    /// a print to its trades and quotes consumers once ([`Ticked::print`]), the book re-sent when the print moved the
    /// day volume; a book to its quotes consumers. A row's quotes only while the window serves the symbol or, an
    /// option's, it is in view, which its `Quote` row puts it. An option's `Quote`, `Trade`, `Greeks` and `Summary` rows
    /// also go to its live chains, and statistics rows to their statistics holds. The statistics rows are kept for a
    /// later hold's first batch either way.
    pub(crate) fn feed_ticks(&self, rows: Vec<Value>, emit: bool) {
        let lapsed = locked(&self.0.lapsed);
        if !emit || *lapsed {
            self.keep(&rows, ticks::now_ns());
            return;
        }
        let now = Instant::now();
        let mut pushed = locked(&self.0.pushed);
        for row in &rows {
            if let Some((dxlink::Kind::Quote, symbol)) = dxlink::keyed(row)
                && symbol.starts_with('.')
            {
                pushed.insert(symbol.to_string(), now);
            }
        }
        drop(pushed);
        let chained = locked(&self.0.chained);
        for (symbol, pushed) in rows.iter().filter_map(Pushed::of) {
            if let Some(chained) = chained.get(symbol) {
                let _ = chained.tx.send(pushed);
            }
        }
        drop(chained);
        self.deliver_statistics(&rows);
        let mut serving = locked(&self.0.serving).clone();
        serving.extend(self.in_view());
        let fronts = locked(&self.0.future_fronts).clone();
        let mut held = locked(&self.0.ticks);
        for row in rows {
            let (book, print) = (dxlink::quote(&row), dxlink::print(&row));
            let Some(symbol) = book.map(|(s, _)| s).or(print.map(|(s, _)| s)) else {
                continue;
            };
            let mapped = fronts.get(symbol).map(String::as_str);
            for ticked in held
                .values_mut()
                .filter(|t| t.spelled == symbol || mapped == Some(t.spelled.as_str()))
            {
                let served = ticked.class == InstrumentClass::Future || serving.contains(symbol);
                if let Some((_, book)) = book {
                    ticked.book = Some(book);
                    if served && let Some(quote) = ticked.quote(book) {
                        let _ = ticked.quotes.send(quote);
                    }
                }
                let Some((_, print)) = print else {
                    continue;
                };
                let was = ticked.volume;
                let Some(trade) = ticked.print(print) else {
                    continue;
                };
                let _ = ticked.trades.send(trade.clone());
                if served {
                    let _ = ticked.quotes.send(trade);
                    if ticked.volume != was
                        && let Some(quote) = ticked.book.and_then(|book| ticked.quote(book))
                    {
                        let _ = ticked.quotes.send(quote);
                    }
                }
            }
        }
        drop(held);
        self.rotate();
    }

    /// A frame's statistics rows to each statistics hold, one batch a frame.
    fn deliver_statistics(&self, rows: &[Value]) {
        // Under the holds' lock, so a new hold either replays a row or receives it, never both or neither.
        let held = locked(&self.0.stats);
        let now = ticks::now_ns();
        self.keep(rows, now);
        for (spelled, stated) in held.iter() {
            let stats: Vec<_> = (rows.iter())
                .filter(|row| {
                    dxlink::keyed(row)
                        .is_some_and(|(_, symbol)| of_root(spelled, stated.front, symbol))
                })
                .flat_map(|row| live_statistics(row, &stated.key, now))
                .collect();
            if let Some(event) = ticks::batched(
                "robinhood-agentic window statistics",
                statistics::to_batch(&stats),
            ) {
                let _ = stated.tx.send(event);
            }
        }
    }

    /// A frame's statistics rows, each its symbol's and kind's newest, seen at `now` (ns).
    fn keep(&self, rows: &[Value], now: i64) {
        let mut stated = locked(&self.0.stated);
        for row in rows {
            if let Some((
                kind @ (Kind::Summary | Kind::Configuration | Kind::Underlying | Kind::Series),
                symbol,
            )) = dxlink::keyed(row)
            {
                let expiration = (kind == Kind::Series).then(|| row["expiration"].as_i64());
                stated.insert(
                    (symbol.to_string(), kind, expiration.flatten()),
                    (row.clone(), now),
                );
            }
        }
    }

    /// A receiver of an equity's, a future's or an option contract's live statistics, each frame's a
    /// [`TickEvent::Batch`], its hold new unless held, and the batch of its newest rows already come, which the caller
    /// sends first.
    ///
    /// # Errors
    /// [`BrokerageError::Unsupported`] for any other item: Legend's chain takes equity underlyings alone.
    pub(crate) fn hold_statistics(
        &self,
        item: &Subject,
    ) -> Result<(broadcast::Receiver<TickEvent>, Option<TickEvent>), BrokerageError> {
        let (spelled, front) = match item {
            Subject::Instrument(Instrument::Future { .. }) => (format!("/{}", item.key()), false),
            Subject::Continuous { .. } => (spell(item)?, true),
            Subject::Instrument(Instrument::Equity { .. } | Instrument::Option { .. }) => {
                (spell(item)?, false)
            }
            _ => return Err(BrokerageError::Unsupported(refusals::EQUITY_ONLY.into())),
        };
        let key = item.key();
        let mut held = locked(&self.0.stats);
        held.retain(|k, s| *k == spelled || s.tx.receiver_count() > 0);
        let rx = (held.entry(spelled.clone()))
            .or_insert_with(|| Stated {
                key: key.clone(),
                front,
                tx: broadcast::channel(DEPTH).0,
            })
            .tx
            .subscribe();
        let day = trading_day(ticks::now_ns());
        let stats: Vec<_> = (locked(&self.0.stated).iter())
            .filter(|((symbol, _, _), (row, _))| {
                of_root(&spelled, front, symbol)
                    && dxlink::at_ms(row).is_none_or(|ms| on_or_after(ms, day))
            })
            .flat_map(|(_, (row, seen))| live_statistics(row, &key, *seen))
            .collect();
        let first = ticks::batched(
            "robinhood-agentic window statistics",
            statistics::to_batch(&stats),
        );
        Ok((rx, first))
    }

    /// A receiver of `item`'s book, each frame a [`TickEvent::Batch`] of `depth` rows, its hold new unless held, and
    /// the window woken for a new one.
    ///
    /// # Errors
    /// [`BrokerageError::Unsupported`] for an item not an equity, a pair, a dated future or a front continuous.
    pub(crate) fn hold_depth(
        &self,
        item: &Subject,
    ) -> Result<broadcast::Receiver<TickEvent>, BrokerageError> {
        let (spelled, source, front) = spell_book(item)?;
        let key = item.key();
        let mut held = locked(&self.0.depth);
        held.retain(|k, d| *k == key || d.tx.receiver_count() > 0);
        let new = !held.contains_key(&key);
        let rx = (held.entry(key.clone()))
            .or_insert_with(|| Deep {
                key,
                spelled,
                source,
                front,
                tx: broadcast::channel(DEPTH).0,
            })
            .tx
            .subscribe();
        drop(held);
        if new {
            let _ = self.0.end.orders.send(Control);
        }
        Ok(rx)
    }

    /// [`Self::feed_book`] with the window ready.
    #[cfg(test)]
    pub(crate) fn deliver_book(&self, rows: &[Value]) {
        self.feed_book(rows, true);
    }

    /// One frame's `Order` rows folded into each book of a [`SOURCES`] source, held or not and ready or not, as a quiet
    /// book sends no rows a later hold could wait on; a book the frame changed goes out whole to its holds while `emit`
    /// (the window ready) and not lapsed.
    pub(crate) fn feed_book(&self, rows: &[Value], emit: bool) {
        let lapsed = locked(&self.0.lapsed);
        let emit = emit && !*lapsed;
        let mut frames: Vec<((String, String), Vec<OrderRow>)> = Vec::new();
        for (symbol, order) in rows.iter().filter_map(dxlink::order) {
            if !SOURCES.contains(&order.source.as_str()) {
                continue;
            }
            let at = (symbol.to_string(), order.source.clone());
            match frames.iter_mut().find(|(key, _)| *key == at) {
                Some((_, orders)) => orders.push(order),
                None => frames.push((at, vec![order])),
            }
        }
        let mut books = locked(&self.0.books);
        let held = locked(&self.0.depth);
        for ((symbol, source), orders) in frames {
            let book = (books.entry((symbol.clone(), source.clone())))
                .or_insert_with(|| book::Book::new(&symbol));
            let Some(levels) = book.frame(&orders).filter(|_| emit) else {
                continue;
            };
            for deep in held.values().filter(|d| d.takes(&symbol, &source)) {
                let rows: Vec<depth::Row> = (levels.iter().cloned())
                    .map(|row| depth::Row {
                        symbol: deep.key.clone(),
                        ..row
                    })
                    .collect();
                if let Some(event) =
                    ticks::batched("robinhood-agentic window book", depth::to_batch(&rows))
                {
                    let _ = deep.tx.send(event);
                }
            }
        }
    }

    /// Every symbol, as the page spells it, a consumer holds of what the charts carry.
    pub(crate) fn chart_holds(&self) -> ChartHolds {
        let mut holds = ChartHolds {
            bars: (locked(&self.0.subs).iter())
                .filter(|(_, h)| h.tx.receiver_count() > 0)
                .map(|(symbol, _)| symbol.clone())
                .collect(),
            ..ChartHolds::default()
        };
        let now = Instant::now();
        holds.kept = locked(&self.0.kept).is_some_and(|until| until > now);
        // An equity's need is its implied volatility history alone, a read that steers its chart last.
        for ((symbol, interval), until) in locked(&self.0.needs).iter() {
            if *until > now {
                let into = if !symbol.contains('/') {
                    &mut holds.implied
                } else if *interval == LIVE {
                    &mut holds.bars
                } else {
                    &mut holds.reads
                };
                into.insert(symbol.clone());
            }
        }
        for t in (locked(&self.0.ticks).values()).filter(|t| t.class == InstrumentClass::Future) {
            if t.quotes.receiver_count() > 0 {
                holds.future_quotes.insert(t.spelled.clone());
            }
            if t.trades.receiver_count() > 0 {
                holds.future_trades.insert(t.spelled.clone());
            }
        }
        for d in (locked(&self.0.depth).values()).filter(|d| d.tx.receiver_count() > 0) {
            let into = match d.source {
                "GLBX" => &mut holds.future_depth,
                "AGGREGATE" => &mut holds.crypto_depth,
                _ => &mut holds.equity_depth,
            };
            into.insert(d.spelled.clone());
        }
        holds
    }

    /// The trades holds of `spelled`, as the page spells them, end: each consumer's one `Lapsed`, the others held on.
    pub(crate) fn lapse_trades(&self, spelled: &BTreeSet<String>) {
        for ticked in (locked(&self.0.ticks).values_mut()).filter(|t| spelled.contains(&t.spelled))
        {
            ticked.trades = broadcast::channel(DEPTH).0;
        }
    }

    /// Each future's statistics hold `refused` names, as the page spells it, ends: chart 1's main moved off it.
    pub(crate) fn lapse_statistics(&self, refused: impl Fn(&str) -> bool) {
        locked(&self.0.stats).retain(|spelled, _| !(spelled.starts_with('/') && refused(spelled)));
    }

    /// Each future's and pair's book hold but those `shown` names, as the page spells it, ends: chart 1 shows another's.
    /// An equity's is the poll's meanwhile.
    pub(crate) fn lapse_books(&self, shown: impl Fn(&str) -> bool) {
        locked(&self.0.depth).retain(|_, d| d.source == "NTV" || shown(&d.spelled));
    }

    /// Each hold and history need of `symbols`, which no widget can show, ends, the trades of their option contracts
    /// too: a consumer's one `Lapsed`, a read awaiting the store its refusal. An equity's book is the poll's meanwhile.
    pub(crate) fn lapse_unlisted(&self, symbols: &BTreeSet<String>) {
        if symbols.is_empty() {
            return;
        }
        locked(&self.0.subs).retain(|symbol, _| !symbols.contains(symbol));
        locked(&self.0.stats).retain(|symbol, _| !symbols.contains(symbol));
        locked(&self.0.depth).retain(|_, d| d.source == "NTV" || !symbols.contains(&d.spelled));
        locked(&self.0.needs).retain(|(symbol, _), _| !symbols.contains(symbol));
        self.0.loaded.notify_waiters();
        let chains: Vec<ChainTarget> = (symbols.iter())
            .map(|underlying| ChainTarget {
                underlying: underlying.clone(),
                expiry: None,
            })
            .collect();
        for ticked in (locked(&self.0.ticks).values_mut())
            .filter(|t| chains.iter().any(|chain| chain.has(&t.spelled)))
        {
            ticked.trades = broadcast::channel(DEPTH).0;
        }
    }

    /// The quote and trades holds of the futures `spelled` (`/MNQH27`) end, as a future's quote has no poll behind it.
    pub(crate) fn lapse_futures(&self, spelled: &BTreeSet<String>) {
        for ticked in (locked(&self.0.ticks).values_mut())
            .filter(|t| t.class == InstrumentClass::Future && spelled.contains(&t.spelled))
        {
            ticked.quotes = broadcast::channel(DEPTH).0;
            ticked.trades = broadcast::channel(DEPTH).0;
        }
    }

    /// A frame's deep snapshot rows into their series: a row that begins one voids what the series held, the row
    /// that ends it makes the series whole.
    pub(crate) fn load(&self, rows: &[Value]) {
        let mut deep = locked(&self.0.deep);
        let mut ended = false;
        for row in rows {
            let Some((symbol, interval, bar)) = series_of(row) else {
                continue;
            };
            let series = deep.entry((symbol.to_string(), interval)).or_default();
            let flags = dxlink::Flags::of(row);
            if flags.begins() {
                *series = Series::default();
            }
            if let Some(bar) = bar {
                series.put(bar, dxlink::implied(row));
            }
            if flags.ends() {
                series.whole = true;
                ended = true;
            }
        }
        drop(deep);
        if ended {
            self.0.loaded.notify_waiters();
        }
    }

    /// A frame's live rows into the series whose snapshot came: a row revises its bar or opens the next.
    pub(crate) fn extend(&self, rows: &[Value]) {
        let mut deep = locked(&self.0.deep);
        for row in rows {
            if let Some((symbol, interval, Some(bar))) = series_of(row)
                && let Some(series) = deep.get_mut(&(symbol.to_string(), interval))
            {
                series.put(bar, dxlink::implied(row));
            }
        }
    }

    /// The series the page no longer holds, by symbol and interval, forgotten.
    pub(crate) fn forget(&self, series: &[(String, Interval)]) {
        locked(&self.0.deep).retain(|key, _| !series.contains(key));
    }

    /// `item`'s carried bars at `interval` with `from <= time < to` in UTC seconds, oldest first; `None` where the
    /// window carries no whole series of it.
    pub(crate) fn history(
        &self,
        item: &Subject,
        interval: Interval,
        from: Option<i64>,
        to: Option<i64>,
    ) -> Option<Vec<OHLCV>> {
        let symbol = spell(item).ok()?;
        let deep = locked(&self.0.deep);
        let series = deep
            .get(&(symbol, interval))
            .filter(|series| series.whole)?;
        let range = (from.unwrap_or(i64::MIN))..(to.unwrap_or(i64::MAX));
        Some(series.bars.range(range).map(|(_, bar)| *bar).collect())
    }

    /// `item`'s carried implied volatility at `interval` with `from <= time < to` in UTC seconds, by bar start, oldest
    /// first; empty where the window carries no whole series of it.
    pub(crate) fn implied(
        &self,
        item: &Subject,
        interval: Interval,
        from: Option<i64>,
        to: Option<i64>,
    ) -> Vec<(i64, Decimal)> {
        let Ok(symbol) = spell(item) else {
            return Vec::new();
        };
        let deep = locked(&self.0.deep);
        let range = (from.unwrap_or(i64::MIN))..(to.unwrap_or(i64::MAX));
        (deep.get(&(symbol, interval)).filter(|series| series.whole))
            .map(|series| {
                (series.implied.range(range))
                    .map(|(time, iv)| (*time, *iv))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// `symbol`, as the window's tap spells it, a bars need at `interval` until `until` (or later, if already), the
    /// window woken for a new one; `false`, and no need, where `capacity` symbols of its class are already held or
    /// needed.
    pub(crate) fn need(
        &self,
        symbol: &str,
        interval: Interval,
        until: Instant,
        capacity: usize,
    ) -> bool {
        let now = Instant::now();
        let mut needs = locked(&self.0.needs);
        needs.retain(|_, held| *held > now);
        let key = (symbol.to_string(), interval);
        if !needs.contains_key(&key) {
            let class = (symbol.starts_with('/'), symbol.contains('/'));
            let subs = locked(&self.0.subs);
            let carried: BTreeSet<&str> = (subs.iter())
                .filter(|(_, h)| h.tx.receiver_count() > 0)
                .map(|(s, _)| s.as_str())
                .chain(needs.keys().map(|(s, _)| s.as_str()))
                .filter(|s| (s.starts_with('/'), s.contains('/')) == class)
                .collect();
            if !carried.contains(symbol) && carried.len() >= capacity {
                return false;
            }
            drop(subs);
            let _ = self.0.end.orders.send(Control);
        }
        let held = needs.entry(key).or_insert(until);
        *held = (*held).max(until);
        true
    }

    /// `item`'s carried bars at `interval` as [`WindowStream::history`] answers them, awaited until `by`, its need
    /// then ended; where a live 1m hold may follow, a future's or a pair's (an equity's is its implied volatility read
    /// alone), a 1m need is kept [`HISTORY_KEPT`], and another's chart is ([`ChartHolds::kept`]); `None` once `by`
    /// passes first, its need is taken ([`WindowStream::lapse_unlisted`]) or the window goes down.
    pub(crate) async fn history_by(
        &self,
        item: &Subject,
        interval: Interval,
        (from, to): (Option<i64>, Option<i64>),
        by: Instant,
    ) -> Option<Vec<OHLCV>> {
        let needed = || {
            (spell(item).ok())
                .is_some_and(|symbol| locked(&self.0.needs).contains_key(&(symbol, interval)))
        };
        let needs = needed();
        loop {
            let loaded = self.0.loaded.notified();
            tokio::pin!(loaded);
            // Enabled before the read, so a snapshot ending between the two still wakes it.
            loaded.as_mut().enable();
            if let Some(bars) = self.history(item, interval, from, to) {
                if let Ok(symbol) = spell(item) {
                    let kept = Instant::now() + HISTORY_KEPT;
                    if windowed(item) && interval == LIVE {
                        self.need(&symbol, interval, kept, usize::MAX);
                    } else {
                        locked(&self.0.needs).remove(&(symbol, interval));
                    }
                    if windowed(item) && interval != LIVE {
                        *locked(&self.0.kept) = Some(kept);
                    }
                }
                return Some(bars);
            }
            if (needs && !needed()) || self.ended(item).is_some() {
                return None;
            }
            tokio::time::timeout_at(by, loaded).await.ok()?;
        }
    }

    /// A history read at `interval` begun, the window woken; at another than 1m refused with its sentence while no
    /// chart is free for it ([`WindowStream::free`]) and while a read at another such interval runs.
    pub(crate) fn read(&self, interval: Interval) -> Result<Reading<'_>, String> {
        if interval == LIVE {
            let _ = self.0.end.orders.send(Control);
            return Ok(Reading(None));
        }
        if !*locked(&self.0.free) {
            return Err(refusals::LIVE_HELD.into());
        }
        let mut reading = locked(&self.0.reading);
        match reading.as_mut() {
            Some((at, n)) if *at == interval => *n += 1,
            Some((at, _)) => return Err(refusals::reading(*at)),
            None => *reading = Some((interval, 1)),
        }
        drop(reading);
        let _ = self.0.end.orders.send(Control);
        Ok(Reading(Some(self)))
    }

    /// Whether a chart no live hold rides, or the read's, is there for a read at another interval than 1m, as the
    /// window task's chooser last said ([`super::charts::Charts::free`]).
    pub(crate) fn free(&self, free: bool) {
        *locked(&self.0.free) = free;
    }

    /// The interval other than 1m the reads in flight are at.
    pub(crate) fn reading(&self) -> Option<Interval> {
        locked(&self.0.reading).map(|(interval, _)| interval)
    }

    /// The window's live 1m `Candle` rows to their bars consumers: a row as its forming bar unless older than the
    /// newest sent, a newer minute's first after the last row held closed. Another interval's rows are history's.
    pub(crate) fn deliver(&self, rows: Vec<Value>) {
        let lapsed = locked(&self.0.lapsed);
        if *lapsed {
            return;
        }
        let mut subs = locked(&self.0.subs);
        for row in rows {
            let Some((symbol, LIVE, Some(bar))) = series_of(&row) else {
                continue;
            };
            let Some(held) = subs.get_mut(symbol) else {
                continue;
            };
            if bar.time < held.newest {
                continue;
            }
            held.newest = bar.time;
            let send = |bar, is_closed| {
                let _ = held.tx.send(BarEvent::Live(BarSnapshot {
                    symbol: held.key.clone(),
                    timeframe: Timeframe::OneMinute,
                    bar,
                    is_closed,
                }));
            };
            if let Some(last) = held.last.filter(|last| last.time < bar.time) {
                send(last, true);
            }
            send(bar, false);
            held.last = Some(bar);
        }
    }

    /// The window is up.
    pub(crate) fn up(&self) {
        *locked(&self.0.lapsed) = false;
        let _ = self.0.status.send(StreamStatus::Connected);
    }

    /// The symbols no consumer holds let go: a consumer leaves by dropping its receiver, which tells the stream
    /// nothing. A contract out of view goes back to the poll's rotation.
    pub(crate) fn sweep(&self) {
        let mut subs = locked(&self.0.subs);
        subs.retain(|_, held| held.tx.receiver_count() > 0);
        drop(subs);
        locked(&self.0.ticks).retain(|_, t| t.held());
        locked(&self.0.depth).retain(|_, d| d.tx.receiver_count() > 0);
        locked(&self.0.stats).retain(|_, s| s.tx.receiver_count() > 0);
        locked(&self.0.chained).retain(|_, c| c.tx.receiver_count() > 0);
        self.rotate();
    }

    /// Every bars subscription, trades hold, future quote hold, statistics hold and depth hold drops and no row's
    /// quote or book is served, nor any frame until [`Self::up`], but the stream is not ended: a closed window comes
    /// back, and a later subscription opens.
    pub(crate) fn lapse(&self) {
        let mut lapsed = locked(&self.0.lapsed);
        *lapsed = true;
        locked(&self.0.subs).clear();
        locked(&self.0.pushed).clear();
        locked(&self.0.future_fronts).clear();
        self.serve(BTreeSet::new());
        self.serve_books(BTreeSet::new());
        for ticked in locked(&self.0.ticks).values_mut() {
            ticked.trades = broadcast::channel(DEPTH).0;
            if ticked.class == InstrumentClass::Future {
                ticked.quotes = broadcast::channel(DEPTH).0;
            }
        }
        locked(&self.0.depth).clear();
        locked(&self.0.stats).clear();
        locked(&self.0.stated).clear();
        locked(&self.0.books).clear();
        locked(&self.0.deep).clear();
        // A read awaiting the store ends now, naming why.
        self.0.loaded.notify_waiters();
        let _ = self.0.status.send(StreamStatus::Disconnected);
    }

    /// `symbol`'s receiver, its fan-out new unless held, and the window woken for a new one. Under the lock, so a
    /// sweep never takes a fan-out before its consumer holds it.
    fn attach(
        &self,
        symbol: String,
        item: &Subject,
    ) -> Result<broadcast::Receiver<BarEvent>, BrokerageError> {
        let mut subs = locked(&self.0.subs);
        if let Some(held) = subs.get(&symbol) {
            return Ok(held.tx.subscribe());
        }
        let tx = broadcast::channel(DEPTH).0;
        let rx = tx.subscribe();
        let held = Held {
            tx,
            key: item.key(),
            newest: i64::MIN,
            last: None,
        };
        subs.insert(symbol, held);
        let _ = self.0.end.orders.send(Control);
        Ok(rx)
    }
}

impl LiveStream for WindowStream {
    fn subscribe_bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        _from_time: Option<i64>,
    ) -> BoxFut<'_, broadcast::Receiver<BarEvent>> {
        let attached = if matches!(item, Subject::Instrument(Instrument::Option { .. })) {
            Err(BrokerageError::Unsupported(format!(
                "Robinhood's window streams no bars of {item}"
            )))
        } else if timeframe == LIVE.timeframe() {
            spell(item).and_then(|symbol| self.attach(symbol, item))
        } else {
            Err(BrokerageError::Provider(format!(
                "Robinhood's window streams its {} series alone, not {timeframe}",
                series_key(LIVE)
            )))
        };
        Box::pin(async move { attached })
    }

    fn unsubscribe(&self, item: &Subject, _timeframe: Timeframe) -> BoxFut<'_, ()> {
        if let Ok(symbol) = spell(item) {
            locked(&self.0.subs).remove(&symbol);
        }
        Box::pin(async { Ok(()) })
    }

    fn stream_status_rx(&self, _item: &Subject) -> Option<broadcast::Receiver<StreamStatus>> {
        Some(self.0.status.subscribe())
    }

    /// Why the window is down.
    fn ended(&self, _item: &Subject) -> Option<String> {
        locked(&self.0.end.down).clone()
    }
}

#[cfg(test)]
pub(crate) mod tests;
