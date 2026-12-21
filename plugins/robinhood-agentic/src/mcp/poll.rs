//! `RhPoller` — live equity 1m bars and equity and crypto quotes on a grant
//! that publishes no stream: one task polls `get_equity_historicals` (`minute`,
//! `bounds: extended`, `24_5` overnight, [`live_bounds`]) twice a second for
//! every subscribed symbol and forwards the vendor's own bars.
//!
//! Quotes rotate. Each class, equities and crypto pairs, holds at most
//! [`MAX_QUOTE_HOLDS`] (60) and a tick asks one chunk of
//! [`MAX_SYMBOLS_PER_QUOTE`] (20) of the held symbols no window serves
//! ([`RhPoller::serving`]): `get_equity_quotes` (over the 24/5 day, which the
//! venue quotes overnight) or `get_crypto_quotes` (around the clock), so a full
//! class costs 2 calls a second and each symbol is asked every 1.5 s, and ten
//! symbols cost one call in three ticks (0.67 a second). A subscribe asks the
//! venue nothing; a symbol the venue silently drops from an answer naming
//! others lapses its hold at the poll, the sender dropped.
//!
//! While a depth consumer holds one, `get_equity_price_book` for every held
//! book symbol (at most the tool's 4) the window does not serve
//! ([`RhPoller::serving_books`]) in one call every other tick over the
//! 24/5 day: bars at 2/s, quotes at 2/s a class and the book at 1/s is at most
//! 7 calls/s, equities and crypto both full, with 5 when they are not. The
//! 6/s measured clean and the 8/s that throttled
//! (`plugins/robinhood-agentic/README.md`) set the typical load, not the ceiling;
//! a throttle skips 5 s of ticks.
//!
//! An index's 1m bar is Taji's fold of `get_index_quotes` values
//! ([`index_step`]), asked in the regular session only (an index publishes no
//! value outside it), every tick alone and every other tick beside equity bars;
//! the same rows are an index quote consumer's. Not off `get_index_historicals`:
//! the venue prints a minute only after it ends and revises it for 14 s or more
//! (`plugins/robinhood-agentic/README.md`).
//!
//! An option contract's 1m bar is `get_option_historicals` `minute` for every
//! held contract (at most the tool's [`MAX_IDS_PER_CALL`]) in one call ([`option_step`]), and its
//! quote `get_option_quotes` for every held contract in one, each on the odd
//! ticks in the regular session, so options add at most 2 calls/s to the
//! rest. The contract resolves to its venue id once per subscription. A live
//! chain's contracts ([`RhPoller::subscribe_chain`]) join the held quote
//! contracts in that call, which rotates past 20 ids ([`option_chunk`]): every
//! contract once a pass. A contract the window serves is asked of neither.
//!
//! One task for the process, not one per symbol: the grant's rate ceiling is
//! account-wide (`plugins/robinhood-agentic/README.md`). The whole bar decision is the
//! pure [`poll_step`], [`index_step`] and [`option_step`].

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use rust_decimal::Decimal;
use serde_json::Value;
use taji_plugin::vendor::brokerage::traits::LiveStream;
use taji_plugin::vendor::brokerage::{
    BarEvent, BrokerageError, EquitySession, Instrument, StreamStatus, Subject, calendar,
};
use taji_plugin::vendor::types::{BarSnapshot, OHLCV, Timeframe, px};
use tokio::sync::{broadcast, watch};

use crate::mcp::calls::{Bounds, RawSeries};
use crate::mcp::{
    MAX_IDS_PER_CALL, MAX_QUOTE_HOLDS, MAX_SYMBOLS_PER_BOOK, MAX_SYMBOLS_PER_CALL,
    MAX_SYMBOLS_PER_QUOTE,
};

/// One fetch's answer, boxed so a fake stands in for the session.
pub type Fetched<T> = Pin<Box<dyn Future<Output = Result<T, BrokerageError>> + Send>>;
/// Minute bars for the symbols in `Bounds` over `[start, end)`.
pub type BarsFetch = Arc<
    dyn Fn(Vec<String>, Bounds, jiff::Timestamp, jiff::Timestamp) -> Fetched<Vec<RawSeries>>
        + Send
        + Sync,
>;
/// Quote rows for the symbols. The poller holds two: one that refuses a symbol
/// the venue drops, which a bars subscribe asks once, and one that answers the
/// rows the venue gave, a dropped symbol absent, which the poll asks a chunk a
/// tick, so one dropped symbol costs no other consumer its row. Crypto has the
/// second kind alone. Index and option quotes are asked by the venue's ids.
pub type QuotesFetch = Arc<dyn Fn(Vec<String>) -> Fetched<Vec<Value>> + Send + Sync>;
/// Book objects (`data.books[]`, each `{symbol, updated_at, bids, asks}`) for
/// the symbols, a symbol the venue answers no book for simply absent.
pub type BooksFetch = Arc<dyn Fn(Vec<String>) -> Fetched<Vec<Value>> + Send + Sync>;
/// Minute bar rows (`market::decode_option_historicals`, each carrying its
/// `instrument_id`) for the contract ids over `[start, end)`.
pub type OptionBarsFetch =
    Arc<dyn Fn(Vec<String>, jiff::Timestamp, jiff::Timestamp) -> Fetched<Vec<Value>> + Send + Sync>;
/// An index symbol as held (`$SPX`) or an option contract (OCC) to the venue's
/// id, once per subscribe.
pub type IdResolve = Arc<dyn Fn(String) -> Fetched<String> + Send + Sync>;

const MINUTE: i64 = 60;
/// Milliseconds past its end at which a minute closes.
/// Changes measured up to +4.0 s after the end (2026-10-02,
/// `plugins/robinhood-agentic/README.md`) are dropped.
const CLOSE_AFTER: i64 = 1_000;
const TICK: Duration = Duration::from_millis(500);
/// Ticks skipped after a `RATE_LIMITED`: the measured 5 s recovery.
const THROTTLE_SKIP: u32 = (Duration::from_secs(5).as_millis() / TICK.as_millis()) as u32;
/// Consecutive failed polls that end the stream.
const ERRORS_TO_DISCONNECT: u32 = 30;
/// Ticks in one quote rotation: [`MAX_QUOTE_HOLDS`] in chunks of
/// [`MAX_SYMBOLS_PER_QUOTE`], a chunk a tick, so each symbol is asked every
/// 1.5 s and a class costs at most 2 calls a second.
const ROTATION: u64 = (MAX_QUOTE_HOLDS / MAX_SYMBOLS_PER_QUOTE) as u64;
const _: () = assert!(MAX_QUOTE_HOLDS.is_multiple_of(MAX_SYMBOLS_PER_QUOTE));

/// This tick's chunk of the symbols no window serves: the `tick % ROTATION`th
/// run of [`MAX_SYMBOLS_PER_QUOTE`], empty past the last.
fn rotate(held: &[String], serving: &BTreeSet<String>, tick: u64) -> Vec<String> {
    held.iter()
        .filter(|symbol| !serving.contains(*symbol))
        .skip((tick % ROTATION) as usize * MAX_SYMBOLS_PER_QUOTE)
        .take(MAX_SYMBOLS_PER_QUOTE)
        .cloned()
        .collect()
}

/// This odd tick's option quote ids: the held quote contracts, then the chain contracts none holds, as one rotation
/// of [`MAX_SYMBOLS_PER_QUOTE`] from `at`, which moves past them and back to the start once a pass ends, so a chain
/// shares each call with the held contracts and every contract is asked once a pass, all in every call while they
/// fit one.
fn option_chunk(held: &[String], chain: &[String], at: &mut usize) -> Vec<String> {
    let all: Vec<&String> = (held.iter())
        .chain(chain.iter().filter(|id| !held.contains(id)))
        .collect();
    if *at >= all.len() {
        *at = 0;
    }
    let next: Vec<String> = (all.iter().skip(*at))
        .take(MAX_SYMBOLS_PER_QUOTE)
        .map(|id| (*id).clone())
        .collect();
    *at += next.len();
    next
}

/// What every subscribed symbol has closed and holds open.
#[derive(Debug, Default)]
pub struct PollState {
    series: BTreeMap<String, Series>,
}

#[derive(Debug, Default)]
struct Series {
    closed_through: Option<i64>,
    open: BTreeMap<i64, OHLCV>,
    forming: Option<OHLCV>,
}

impl PollState {
    /// `[start, end)` in seconds for a poll at `now` (milliseconds): from the
    /// oldest minute not yet closed, or the previous minute while `now` is
    /// short of its end plus [`CLOSE_AFTER`], to the end of the current minute.
    /// The vendor's own "now" drops the in-progress minute, so the end is
    /// always sent.
    #[must_use]
    pub fn window(&self, now: i64) -> (i64, i64) {
        let minute_of = |ms: i64| ms.div_euclid(MINUTE * 1000) * MINUTE;
        let current = minute_of(now);
        let closable = minute_of(now - CLOSE_AFTER);
        let needed = |series: &Series| {
            let floor = series
                .closed_through
                .map_or(closable, |closed| closable.max(closed + MINUTE));
            series
                .open
                .keys()
                .next()
                .map_or(floor, |&time| time.min(floor))
        };
        let oldest = self.series.values().map(needed).min().unwrap_or(closable);
        (oldest, current + MINUTE)
    }

    /// Whether any minute still waits to close, which keeps the poll running
    /// past the session's end.
    fn holding(&self) -> bool {
        self.series.values().any(|series| !series.open.is_empty())
    }

    /// Track exactly `symbols`, keeping what each already holds.
    fn track(&mut self, symbols: &[String]) {
        self.series.retain(|symbol, _| symbols.contains(symbol));
        for symbol in symbols {
            self.series.entry(symbol.clone()).or_default();
        }
    }
}

/// The events one poll's answer contributes, per symbol in wire order.
///
/// A minute is `Closed` at the first poll whose `now` (milliseconds) is at
/// least its end plus [`CLOSE_AFTER`], with that poll's read; a change after
/// that is dropped. Polls that fail across the boundary close it at the next
/// one that answers. `Forming` is the oldest open minute whenever its OHLCV
/// changed: a newer minute waits for the older one to close, because the hub's
/// relay reads a later forming window as proof the held one is final, so the
/// next candle's first frame waits at most about [`CLOSE_AFTER`] plus one tick.
/// An `interpolated` row is no trades, so no bar.
#[must_use]
pub fn poll_step(state: &mut PollState, answer: &[RawSeries], now: i64) -> Vec<(String, BarEvent)> {
    let mut out = Vec::new();
    for raw in answer {
        let symbol = raw.symbol.to_uppercase();
        let Some(series) = state.series.get_mut(&symbol) else {
            continue;
        };
        for row in raw.bars.iter().filter(|row| !row.interpolated) {
            let bar = match crate::mcp::history::one(raw, row) {
                Ok(bar) => bar,
                Err(why) => {
                    log::warn!("robinhood-agentic poll: {why}");
                    continue;
                }
            };
            admit(series, bar);
        }
        settle(&symbol, series, now, &mut out);
    }
    out
}

/// Open `bar` unless its minute has closed.
fn admit(series: &mut Series, bar: OHLCV) {
    if series.closed_through.is_none_or(|closed| bar.time > closed) {
        series.open.insert(bar.time, bar);
    }
}

/// Close every minute of `series` due at `now`, then emit the oldest open one
/// if it changed.
fn settle(symbol: &str, series: &mut Series, now: i64, out: &mut Vec<(String, BarEvent)>) {
    while let Some((&time, &bar)) = series.open.first_key_value() {
        if now < (time + MINUTE) * 1000 + CLOSE_AFTER {
            break;
        }
        out.push((symbol.to_string(), live(symbol, bar, true)));
        series.closed_through = Some(time);
        series.open.remove(&time);
        series.forming = None;
    }
    if let Some((_, &bar)) = series.open.first_key_value()
        && series.forming != Some(bar)
    {
        series.forming = Some(bar);
        out.push((symbol.to_string(), live(symbol, bar, false)));
    }
}

/// The events one `get_index_quotes` answer contributes, keyed by the held
/// symbol `ids` names for each row's `instrument_id`. Each `value` folds into
/// the minute its venue stamp falls in (volume 0: an index trades none), which
/// closes and forms by [`poll_step`]'s rule. A minute already due to close is
/// never opened, so a stale stamp makes no bar.
#[must_use]
pub fn index_step(
    state: &mut PollState,
    rows: &[Value],
    ids: &BTreeMap<String, String>,
    now: i64,
) -> Vec<(String, BarEvent)> {
    for row in rows {
        let Some(series) = row["instrument_id"]
            .as_str()
            .and_then(|id| ids.get(id))
            .and_then(|symbol| state.series.get_mut(symbol))
        else {
            continue;
        };
        let (Some(value), Some(ts)) = (px::from_json(&row["value"]), row["ts_utc"].as_i64()) else {
            log::warn!("robinhood-agentic index poll: no value or stamp in {row}");
            continue;
        };
        let minute = ts.div_euclid(MINUTE) * MINUTE;
        if series.closed_through.is_some_and(|closed| minute <= closed)
            || now >= (minute + MINUTE) * 1000 + CLOSE_AFTER
        {
            continue;
        }
        series
            .open
            .entry(minute)
            .and_modify(|bar| {
                bar.high = bar.high.max(value);
                bar.low = bar.low.min(value);
                bar.close = value;
            })
            .or_insert(OHLCV {
                time: minute,
                open: value,
                high: value,
                low: value,
                close: value,
                volume: Decimal::ZERO,
                vwap: None,
                ..OHLCV::default()
            });
    }
    let mut out = Vec::new();
    for (symbol, series) in &mut state.series {
        settle(symbol, series, now, &mut out);
    }
    out
}

/// The events one `get_option_historicals` answer contributes, keyed by the
/// held contract `ids` names for each row's `instrument_id`, closing and
/// forming by [`poll_step`]'s rule. An `interpolated` row is no bar; a contract
/// with no row this poll is still settled, so a quiet minute closes on time.
#[must_use]
pub fn option_step(
    state: &mut PollState,
    rows: &[Value],
    ids: &BTreeMap<String, String>,
    now: i64,
) -> Vec<(String, BarEvent)> {
    for row in rows.iter().filter(|row| row["interpolated"] != true) {
        let Some(series) = row["instrument_id"]
            .as_str()
            .and_then(|id| ids.get(id))
            .and_then(|symbol| state.series.get_mut(symbol))
        else {
            continue;
        };
        match crate::mcp::history::row_bar(row, "option") {
            Ok(bar) => admit(series, bar),
            Err(why) => log::warn!("robinhood-agentic option poll: {why}"),
        }
    }
    let mut out = Vec::new();
    for (symbol, series) in &mut state.series {
        settle(symbol, series, now, &mut out);
    }
    out
}

fn live(symbol: &str, bar: OHLCV, is_closed: bool) -> BarEvent {
    BarEvent::Live(BarSnapshot {
        symbol: symbol.to_string(),
        timeframe: Timeframe::OneMinute,
        bar,
        is_closed,
    })
}

/// The vendor times whose move makes a quote row news.
type QuoteTimes = [Value; 3];

/// A quote tool's row decoder, the three fields it is news by, the field that
/// names the row, and that name as held.
struct QuoteShape {
    decode: fn(&Value) -> Result<Value, crate::mcp::McpError>,
    times: [&'static str; 3],
    named_by: &'static str,
    key: fn(&str) -> String,
}

const EQUITY_QUOTE: QuoteShape = QuoteShape {
    decode: taji_robinhood_reads::market::equity_quote_row,
    times: ["last_trade_at_utc", "bid_at_utc", "ask_at_utc"],
    named_by: "symbol",
    key: str::to_uppercase,
};

const CRYPTO_QUOTE: QuoteShape = QuoteShape {
    decode: taji_robinhood_reads::market::crypto_quote_row,
    times: ["bid_at_utc", "ask_at_utc", "ts_utc"],
    named_by: "symbol",
    key: bare,
};

/// Rows already decoded (`market::decode_option_quotes`), named by their venue id.
const OPTION_QUOTE: QuoteShape = QuoteShape {
    decode: decoded,
    times: ["ts_utc", "bid", "ask"],
    named_by: "instrument_id",
    key: str::to_string,
};

/// Rows already decoded (`market::decode_index_quotes`), named by their venue id.
const INDEX_QUOTE: QuoteShape = QuoteShape {
    decode: decoded,
    times: ["ts_utc", "value", "state"],
    named_by: "instrument_id",
    key: str::to_string,
};

fn decoded(row: &Value) -> Result<Value, crate::mcp::McpError> {
    Ok(row.clone())
}

/// A symbol as held and matched: the venue answers `BTCUSD` to `BTC-USD`.
fn bare(symbol: &str) -> String {
    symbol.replace('-', "").to_uppercase()
}

/// The rows of one quotes answer that moved since the last sent, each keyed
/// by the shape's `key`. A symbol with no row is no print.
fn quote_step(
    sent: &mut BTreeMap<String, QuoteTimes>,
    answer: &[Value],
    shape: &QuoteShape,
) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    for raw in answer {
        let row = match (shape.decode)(raw) {
            Ok(row) => row,
            Err(why) => {
                log::warn!("robinhood-agentic quote poll: {why}");
                continue;
            }
        };
        let Some(symbol) = row[shape.named_by].as_str().map(shape.key) else {
            continue;
        };
        let times = shape.times.map(|key| row[key].clone());
        if sent.get(&symbol) != Some(&times) {
            sent.insert(symbol.clone(), times);
            out.push((symbol, row));
        }
    }
    out
}

/// The held symbols of one answer's chunk it has no row for while it names
/// others: the venue dropped them. An answer naming none drops none.
fn absent(asked: &[String], answer: &[Value], shape: &QuoteShape) -> Vec<String> {
    let named: BTreeSet<String> = answer
        .iter()
        .filter_map(|raw| {
            let row = (shape.decode)(raw).ok()?;
            row[shape.named_by].as_str().map(shape.key)
        })
        .collect();
    if named.is_empty() {
        return Vec::new();
    }
    asked
        .iter()
        .filter(|symbol| !named.contains(&(shape.key)(symbol)))
        .cloned()
        .collect()
}

/// The book objects of one answer whose `updated_at` moved since the last
/// sent, keyed by their symbol.
fn book_step(sent: &mut BTreeMap<String, Value>, answer: &[Value]) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    for book in answer {
        let Some(symbol) = book["symbol"].as_str().map(str::to_uppercase) else {
            continue;
        };
        if sent.get(&symbol) != Some(&book["updated_at"]) {
            sent.insert(symbol.clone(), book["updated_at"].clone());
            out.push((symbol, book.clone()));
        }
    }
    out
}

/// The bounds the poll asks an equity's minutes in at `now`: `extended` in
/// the extended session, `24_5` overnight ([`calendar::overnight`]), none
/// else.
#[must_use]
pub fn live_bounds(now: jiff::Timestamp) -> Option<Bounds> {
    if calendar::equity_session(now) != EquitySession::H24 {
        Some(Bounds::Extended)
    } else if calendar::overnight(now) {
        Some(Bounds::Hours24x5)
    } else {
        None
    }
}

/// Which of the venue's quote windows are open: equity quotes and books publish
/// over the 24/5 day, index and option quotes in the regular session.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Windows {
    pub h24: bool,
    pub regular: bool,
}

/// The polled [`LiveStream`].
pub struct RhPoller {
    me: Weak<RhPoller>,
    bars: BarsFetch,
    quotes: QuotesFetch,
    quote_rows: QuotesFetch,
    crypto_rows: QuotesFetch,
    index_rows: QuotesFetch,
    option_bars: OptionBarsFetch,
    option_rows: QuotesFetch,
    books: BooksFetch,
    resolve_index: IdResolve,
    resolve_option: IdResolve,
    /// The bounds an equity's minutes are asked in now ([`live_bounds`]).
    live_bounds: Arc<dyn Fn() -> Option<Bounds> + Send + Sync>,
    /// The equity quotes' and books' session: the venue quotes its 24/5 day.
    in_h24: Arc<dyn Fn() -> bool + Send + Sync>,
    /// The index's and option's session: neither publishes outside 09:30 to 16:15 ET.
    in_regular: Arc<dyn Fn() -> bool + Send + Sync>,
    /// The windows as last judged: by every poll tick, and by [`Self::windows`].
    windows: watch::Sender<Windows>,
    held: Mutex<Held>,
    /// The quote symbols the window serves, which the rotation leaves out.
    serving: Mutex<BTreeSet<String>>,
    /// The book symbols the window serves, which the book call leaves out.
    serving_books: Mutex<BTreeSet<String>>,
    status: broadcast::Sender<StreamStatus>,
}

#[derive(Default)]
struct Held {
    symbols: BTreeMap<String, broadcast::Sender<BarEvent>>,
    quotes: BTreeMap<String, broadcast::Sender<Value>>,
    /// Keyed by the pair as asked; its rows are matched [`bare`].
    crypto: BTreeMap<String, broadcast::Sender<Value>>,
    indexes: IdHeld<BarEvent>,
    index_quotes: IdHeld<Value>,
    option_bars: IdHeld<BarEvent>,
    option_quotes: IdHeld<Value>,
    /// A live chain's contracts, uncapped, rotating with `option_quotes`
    /// ([`option_chunk`]).
    chain_quotes: IdHeld<Value>,
    books: BTreeMap<String, broadcast::Sender<Value>>,
    /// Held keys a listener joined since the last poll: the poll forgets what it sent
    /// for them, so a quiet contract's current row reaches the newcomer.
    replay: BTreeSet<String>,
    polling: bool,
}

/// Keyed by the symbol as held (an index `$SPX`, an option's OCC), with the
/// venue's id.
type IdHeld<T> = BTreeMap<String, (String, broadcast::Sender<T>)>;

/// What [`RhPoller::listened`] answers: who still listens, apart by read.
struct Listened {
    bars: Vec<String>,
    quoted: Vec<String>,
    pairs: Vec<String>,
    /// Every index asked, by id: a bar's or a quote's consumer.
    indexes: BTreeMap<String, String>,
    index_bars: Vec<String>,
    option_bars: BTreeMap<String, String>,
    option_quotes: BTreeMap<String, String>,
    chain_quotes: BTreeMap<String, String>,
    booked: Vec<String>,
}

impl Listened {
    fn is_empty(&self) -> bool {
        self.bars.is_empty()
            && self.quoted.is_empty()
            && self.pairs.is_empty()
            && self.indexes.is_empty()
            && self.option_bars.is_empty()
            && self.option_quotes.is_empty()
            && self.chain_quotes.is_empty()
            && self.booked.is_empty()
    }
}

/// The venue ids to their held symbols.
fn by_id<T>(held: &IdHeld<T>) -> BTreeMap<String, String> {
    held.iter()
        .map(|(symbol, (id, _))| (id.clone(), symbol.clone()))
        .collect()
}

impl RhPoller {
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        bars: BarsFetch,
        quotes: QuotesFetch,
        quote_rows: QuotesFetch,
        crypto_rows: QuotesFetch,
        index_rows: QuotesFetch,
        option_bars: OptionBarsFetch,
        option_rows: QuotesFetch,
        books: BooksFetch,
        resolve_index: IdResolve,
        resolve_option: IdResolve,
        live_bounds: Arc<dyn Fn() -> Option<Bounds> + Send + Sync>,
        in_h24: Arc<dyn Fn() -> bool + Send + Sync>,
        in_regular: Arc<dyn Fn() -> bool + Send + Sync>,
    ) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            me: me.clone(),
            bars,
            quotes,
            quote_rows,
            crypto_rows,
            index_rows,
            option_bars,
            option_rows,
            books,
            resolve_index,
            resolve_option,
            live_bounds,
            in_h24,
            in_regular,
            windows: watch::channel(Windows::default()).0,
            held: Mutex::default(),
            serving: Mutex::default(),
            serving_books: Mutex::default(),
            status: broadcast::channel(8).0,
        })
    }

    /// Replace the quote symbols (a held equity, a pair or an option contract
    /// as held) the window serves: the rotation asks the venue for none of them.
    pub fn serving(&self, symbols: BTreeSet<String>) {
        *self.serving.lock().unwrap_or_else(|why| why.into_inner()) = symbols;
    }

    /// Replace the equities whose books the window serves: the book call asks
    /// the venue for none of them.
    pub fn serving_books(&self, symbols: BTreeSet<String>) {
        *self
            .serving_books
            .lock()
            .unwrap_or_else(|why| why.into_inner()) = symbols;
    }

    /// Drop each of `gone`'s senders, which ends its receivers: the poll's one
    /// `Lapsed` for a hold the venue dropped.
    fn lapse(&self, gone: &[String], pairs: bool) {
        let mut held = self.held();
        let senders = if pairs {
            &mut held.crypto
        } else {
            &mut held.quotes
        };
        for symbol in gone {
            senders.remove(symbol);
        }
    }

    /// The quote windows, judged now and then by every poll tick: a change
    /// is one edge, never repeated per tick.
    pub fn windows(&self) -> watch::Receiver<Windows> {
        self.judge_windows();
        self.windows.subscribe()
    }

    fn judge_windows(&self) -> Windows {
        let now = Windows {
            h24: (self.in_h24)(),
            regular: (self.in_regular)(),
        };
        self.windows
            .send_if_modified(|was| std::mem::replace(was, now) != now);
        now
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.held
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// What someone still listens to; the poll ends with the last of all.
    fn listened(&self) -> Listened {
        let mut held = self.held();
        held.symbols.retain(|_, tx| tx.receiver_count() > 0);
        held.quotes.retain(|_, tx| tx.receiver_count() > 0);
        held.crypto.retain(|_, tx| tx.receiver_count() > 0);
        held.indexes.retain(|_, (_, tx)| tx.receiver_count() > 0);
        held.index_quotes
            .retain(|_, (_, tx)| tx.receiver_count() > 0);
        held.option_bars
            .retain(|_, (_, tx)| tx.receiver_count() > 0);
        held.option_quotes
            .retain(|_, (_, tx)| tx.receiver_count() > 0);
        held.chain_quotes
            .retain(|_, (_, tx)| tx.receiver_count() > 0);
        held.books.retain(|_, tx| tx.receiver_count() > 0);
        let listened = Listened {
            bars: held.symbols.keys().cloned().collect(),
            quoted: held.quotes.keys().cloned().collect(),
            pairs: held.crypto.keys().cloned().collect(),
            indexes: by_id(&held.indexes)
                .into_iter()
                .chain(by_id(&held.index_quotes))
                .collect(),
            index_bars: held.indexes.keys().cloned().collect(),
            option_bars: by_id(&held.option_bars),
            option_quotes: by_id(&held.option_quotes),
            chain_quotes: by_id(&held.chain_quotes),
            booked: held.books.keys().cloned().collect(),
        };
        if listened.is_empty() {
            held.polling = false;
        }
        listened
    }

    fn send(&self, symbol: &str, event: BarEvent) {
        let held = self.held();
        if let Some(tx) = held
            .symbols
            .get(symbol)
            .or_else(|| held.indexes.get(symbol).map(|(_, tx)| tx))
            .or_else(|| held.option_bars.get(symbol).map(|(_, tx)| tx))
        {
            let _ = tx.send(event);
        }
    }

    fn send_quote(&self, symbol: &str, row: Value) {
        if let Some(tx) = self.held().quotes.get(symbol) {
            let _ = tx.send(row);
        }
    }

    fn send_index_quote(&self, symbol: &str, row: Value) {
        if let Some((_, tx)) = self.held().index_quotes.get(symbol) {
            let _ = tx.send(row);
        }
    }

    /// `row` to the venue id's quote hold and chain hold, each where held.
    fn send_option_quote(&self, id: &str, row: &Value) {
        let held = self.held();
        for map in [&held.option_quotes, &held.chain_quotes] {
            if let Some((_, tx)) = map.values().find(|(held, _)| held == id) {
                let _ = tx.send(row.clone());
            }
        }
    }

    fn send_book(&self, symbol: &str, book: Value) {
        if let Some(tx) = self.held().books.get(symbol) {
            let _ = tx.send(book);
        }
    }

    fn send_crypto(&self, pair: &str, row: Value) {
        let held = self.held();
        if let Some((_, tx)) = held.crypto.iter().find(|(asked, _)| bare(asked) == pair) {
            let _ = tx.send(row);
        }
    }

    /// Start the poll unless it runs.
    fn start(&self, held: &mut Held) {
        if !held.polling {
            held.polling = true;
            tokio::spawn(Self::poll(self.me.clone()));
        }
    }

    /// Announce `Disconnected`, which ends every relay, and forget every symbol.
    fn disconnect(&self) {
        let _ = self.status.send(StreamStatus::Disconnected);
        let mut held = self.held();
        held.symbols.clear();
        held.quotes.clear();
        held.crypto.clear();
        held.indexes.clear();
        held.index_quotes.clear();
        held.option_bars.clear();
        held.option_quotes.clear();
        held.chain_quotes.clear();
        held.books.clear();
        held.polling = false;
    }

    async fn poll(me: Weak<Self>) {
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut state = PollState::default();
        // Apart from `state`, so an index's or a contract's minute never moves
        // the equity window.
        let mut index_state = PollState::default();
        let mut option_state = PollState::default();
        let mut sent = BTreeMap::new();
        let mut sent_crypto = BTreeMap::new();
        let mut sent_index = BTreeMap::new();
        let mut sent_options = BTreeMap::new();
        let mut sent_books = BTreeMap::new();
        let mut chain_at = 0;
        let (mut skip, mut errors) = (0, 0);
        let mut ticks: u64 = 0;
        let mut status = None;
        // A poll answered since the last throttle: one throttle between answers
        // holds the status, so a polled feed's liveness never flaps.
        let mut answered = false;
        loop {
            tick.tick().await;
            let Some(poller) = me.upgrade() else { return };
            let heard = poller.listened();
            if heard.is_empty() {
                return;
            }
            let Listened {
                bars: symbols,
                quoted,
                pairs,
                indexes,
                index_bars,
                option_bars: contracts,
                option_quotes: contract_quotes,
                chain_quotes,
                booked,
            } = heard;
            state.track(&symbols);
            index_state.track(&index_bars);
            option_state.track(&contracts.values().cloned().collect::<Vec<_>>());
            for key in std::mem::take(&mut poller.held().replay) {
                sent.remove(&key);
                sent_crypto.remove(&bare(&key));
                sent_index.remove(&key);
                sent_options.remove(&key);
                sent_books.remove(&key);
            }
            sent.retain(|symbol, _| quoted.contains(symbol));
            sent_crypto.retain(|pair: &String, _| pairs.iter().any(|asked| bare(asked) == *pair));
            sent_index.retain(|id, _| indexes.contains_key(id));
            sent_options
                .retain(|id, _| contract_quotes.contains_key(id) || chain_quotes.contains_key(id));
            sent_books.retain(|symbol, _| booked.contains(symbol));
            let serving = poller
                .serving
                .lock()
                .unwrap_or_else(|why| why.into_inner())
                .clone();
            let quote_chunk = rotate(&quoted, &serving, ticks);
            let unserved_books: Vec<String> = {
                let served = (poller.serving_books.lock()).unwrap_or_else(|why| why.into_inner());
                (booked.iter())
                    .filter(|symbol| !served.contains(*symbol))
                    .cloned()
                    .collect()
            };
            let pair_chunk = rotate(&pairs, &serving, ticks);
            if skip > 0 {
                skip -= 1;
                continue;
            }
            let bounds = (poller.live_bounds)();
            // Neither an index nor an option publishes outside the regular session.
            let Windows {
                h24: quoting,
                regular,
            } = poller.judge_windows();
            let even = ticks.is_multiple_of(2);
            let ask_bars = !symbols.is_empty() && (bounds.is_some() || state.holding());
            let ask_quotes = !quote_chunk.is_empty() && quoting;
            let ask_index = !indexes.is_empty()
                && (regular || index_state.holding())
                && (symbols.is_empty() || even);
            let ask_option_bars =
                !contracts.is_empty() && !even && (regular || option_state.holding());
            // A contract the window pushes (`serving`) is asked of neither.
            let unserved = |held: &BTreeMap<String, String>| -> Vec<String> {
                (held.iter())
                    .filter(|(_, symbol)| !serving.contains(*symbol))
                    .map(|(id, _)| id.clone())
                    .collect()
            };
            let (option_held, option_chain) = (unserved(&contract_quotes), unserved(&chain_quotes));
            let ask_option_quotes =
                !(option_held.is_empty() && option_chain.is_empty()) && !even && regular;
            let ask_books = !unserved_books.is_empty() && quoting && even;
            ticks += 1;
            if !ask_bars
                && !ask_quotes
                && !ask_index
                && !ask_option_bars
                && !ask_option_quotes
                && !ask_books
                && pair_chunk.is_empty()
            {
                continue;
            }
            let now = taji_plugin::clock::now().as_millisecond();
            let (start, end) = state.window(now);
            let bars = match (
                jiff::Timestamp::from_second(start),
                jiff::Timestamp::from_second(end),
            ) {
                (Ok(start), Ok(end)) if ask_bars => Some((poller.bars)(
                    symbols,
                    bounds.unwrap_or(Bounds::Extended),
                    start,
                    end,
                )),
                _ => None,
            };
            let (option_start, option_end) = option_state.window(now);
            let option_bar_rows = match (
                jiff::Timestamp::from_second(option_start),
                jiff::Timestamp::from_second(option_end),
            ) {
                (Ok(start), Ok(end)) if ask_option_bars => Some((poller.option_bars)(
                    contracts.keys().cloned().collect(),
                    start,
                    end,
                )),
                _ => None,
            };
            let asked = (quote_chunk.clone(), pair_chunk.clone());
            let quotes = ask_quotes.then(|| (poller.quote_rows)(quote_chunk));
            let crypto = (!pair_chunk.is_empty()).then(|| (poller.crypto_rows)(pair_chunk));
            let index = ask_index.then(|| (poller.index_rows)(indexes.keys().cloned().collect()));
            let option_quote_rows = ask_option_quotes.then(|| {
                (poller.option_rows)(option_chunk(&option_held, &option_chain, &mut chain_at))
            });
            let books = ask_books.then(|| (poller.books)(unserved_books));
            let (bars, quotes, crypto, index, option_bar_rows, option_quote_rows, books) = tokio::join!(
                async move { Some(bars?.await) },
                async move { Some(quotes?.await) },
                async move { Some(crypto?.await) },
                async move { Some(index?.await) },
                async move { Some(option_bar_rows?.await) },
                async move { Some(option_quote_rows?.await) },
                async move { Some(books?.await) },
            );
            let mut failed = Vec::new();
            match bars {
                Some(Ok(answer)) => {
                    for (symbol, event) in poll_step(&mut state, &answer, now) {
                        poller.send(&symbol, event);
                    }
                }
                Some(Err(why)) => failed.push(why),
                None => {}
            }
            match quotes {
                Some(Ok(answer)) => {
                    for (symbol, row) in quote_step(&mut sent, &answer, &EQUITY_QUOTE) {
                        poller.send_quote(&symbol, row);
                    }
                    poller.lapse(&absent(&asked.0, &answer, &EQUITY_QUOTE), false);
                }
                Some(Err(why)) => failed.push(why),
                None => {}
            }
            match crypto {
                Some(Ok(answer)) => {
                    for (pair, row) in quote_step(&mut sent_crypto, &answer, &CRYPTO_QUOTE) {
                        poller.send_crypto(&pair, row);
                    }
                    poller.lapse(&absent(&asked.1, &answer, &CRYPTO_QUOTE), true);
                }
                Some(Err(why)) => failed.push(why),
                None => {}
            }
            match index {
                Some(Ok(rows)) => {
                    for (symbol, event) in index_step(&mut index_state, &rows, &indexes, now) {
                        poller.send(&symbol, event);
                    }
                    for (id, row) in quote_step(&mut sent_index, &rows, &INDEX_QUOTE) {
                        if let Some(symbol) = indexes.get(&id) {
                            poller.send_index_quote(symbol, row);
                        }
                    }
                }
                Some(Err(why)) => failed.push(why),
                None => {}
            }
            match option_bar_rows {
                Some(Ok(rows)) => {
                    for (symbol, event) in option_step(&mut option_state, &rows, &contracts, now) {
                        poller.send(&symbol, event);
                    }
                }
                Some(Err(why)) => failed.push(why),
                None => {}
            }
            match option_quote_rows {
                Some(Ok(rows)) => {
                    for (id, row) in quote_step(&mut sent_options, &rows, &OPTION_QUOTE) {
                        poller.send_option_quote(&id, &row);
                    }
                }
                Some(Err(why)) => failed.push(why),
                None => {}
            }
            match books {
                Some(Ok(answer)) => {
                    for (symbol, book) in book_step(&mut sent_books, &answer) {
                        poller.send_book(&symbol, book);
                    }
                }
                Some(Err(why)) => failed.push(why),
                None => {}
            }
            if let Some(why) = failed.iter().find_map(|why| match why {
                BrokerageError::Auth(why) => Some(why),
                _ => None,
            }) {
                log::warn!("robinhood-agentic poll: the grant is refused ({why})");
                poller.disconnect();
                return;
            }
            let next = if failed
                .iter()
                .any(|why| matches!(why, BrokerageError::RateLimited { .. }))
            {
                skip = THROTTLE_SKIP;
                if std::mem::take(&mut answered) {
                    continue;
                }
                StreamStatus::Reconnecting
            } else if let Some(why) = failed.first() {
                errors += 1;
                log::warn!("robinhood-agentic poll {errors}: {why}");
                if errors >= ERRORS_TO_DISCONNECT {
                    poller.disconnect();
                    return;
                }
                continue;
            } else {
                errors = 0;
                answered = true;
                StreamStatus::Connected
            };
            if status != Some(next) {
                status = Some(next);
                let _ = poller.status.send(next);
            }
        }
    }
}

impl RhPoller {
    /// Hold `symbol`'s quote rows, asked in the rotation ([`ROTATION`]). It asks
    /// the venue nothing: a symbol the venue drops lapses the hold at the poll.
    ///
    /// # Errors
    /// The 61st symbol.
    pub async fn subscribe_quotes(
        &self,
        symbol: &str,
    ) -> Result<broadcast::Receiver<Value>, BrokerageError> {
        self.hold_quote(symbol.to_uppercase(), "quote symbols", |held| {
            &mut held.quotes
        })
    }

    /// Hold `pair`'s quote rows (`BTC-USD`, the spelling the tool takes), asked
    /// in the rotation at any hour, apart from the equities'.
    ///
    /// # Errors
    /// The 61st pair.
    pub async fn subscribe_crypto_quotes(
        &self,
        pair: &str,
    ) -> Result<broadcast::Receiver<Value>, BrokerageError> {
        self.hold_quote(pair.to_uppercase(), "crypto pairs", |held| &mut held.crypto)
    }

    fn hold_quote(
        &self,
        key: String,
        what: &str,
        of: impl Fn(&mut Held) -> &mut BTreeMap<String, broadcast::Sender<Value>>,
    ) -> Result<broadcast::Receiver<Value>, BrokerageError> {
        let mut held = self.held();
        if let Some(rx) = of(&mut held).get(&key).map(broadcast::Sender::subscribe) {
            held.replay.insert(key);
            return Ok(rx);
        }
        let senders = of(&mut held);
        if senders.len() >= MAX_QUOTE_HOLDS {
            return Err(BrokerageError::Provider(format!(
                "robinhood-agentic streams at most {MAX_QUOTE_HOLDS} {what}"
            )));
        }
        let (tx, rx) = broadcast::channel(64);
        senders.insert(key, tx);
        self.start(&mut held);
        Ok(rx)
    }

    /// Hold `symbol`'s book objects, polled every other tick of the bars'.
    ///
    /// # Errors
    /// A symbol the venue answers no book for, its refusal, or the 5th symbol.
    pub async fn subscribe_depth(
        &self,
        symbol: &str,
    ) -> Result<broadcast::Receiver<Value>, BrokerageError> {
        let symbol = symbol.to_uppercase();
        {
            let mut held = self.held();
            if let Some(tx) = held.books.get(&symbol) {
                let rx = tx.subscribe();
                held.replay.insert(symbol);
                return Ok(rx);
            }
        }
        let full = || {
            BrokerageError::Provider(format!(
                "robinhood-agentic streams at most {MAX_SYMBOLS_PER_BOOK} books"
            ))
        };
        if self.held().books.len() >= MAX_SYMBOLS_PER_BOOK {
            return Err(full());
        }
        let books = (self.books)(vec![symbol.clone()]).await?;
        if !books.iter().any(|book| book["symbol"] == symbol.as_str()) {
            return Err(BrokerageError::NotFound(format!(
                "robinhood-agentic answered no book for {symbol}"
            )));
        }
        let mut held = self.held();
        if let Some(tx) = held.books.get(&symbol) {
            let rx = tx.subscribe();
            held.replay.insert(symbol);
            return Ok(rx);
        }
        if held.books.len() >= MAX_SYMBOLS_PER_BOOK {
            return Err(full());
        }
        let (tx, rx) = broadcast::channel(64);
        held.books.insert(symbol, tx);
        self.start(&mut held);
        Ok(rx)
    }

    /// Hold `symbol` (an index `$SPX`, an option's OCC) in the map `held`
    /// picks, its venue id resolved once here by `resolve`.
    async fn hold_by_id<T: Clone>(
        &self,
        symbol: String,
        resolve: &IdResolve,
        cap: usize,
        what: &str,
        held: fn(&mut Held) -> &mut IdHeld<T>,
    ) -> Result<broadcast::Receiver<T>, BrokerageError> {
        {
            let mut guard = self.held();
            if let Some((id, tx)) = held(&mut guard).get(&symbol) {
                let (id, rx) = (id.clone(), tx.subscribe());
                guard.replay.insert(id);
                return Ok(rx);
            }
        }
        let full =
            || BrokerageError::Provider(format!("robinhood-agentic streams at most {cap} {what}"));
        if held(&mut self.held()).len() >= cap {
            return Err(full());
        }
        let id = resolve(symbol.clone()).await?;
        let mut guard = self.held();
        let map = held(&mut guard);
        if let Some((id, tx)) = map.get(&symbol) {
            let (id, rx) = (id.clone(), tx.subscribe());
            guard.replay.insert(id);
            return Ok(rx);
        }
        if map.len() >= cap {
            return Err(full());
        }
        let (tx, rx) = broadcast::channel(64);
        map.insert(symbol, (id, tx));
        self.start(&mut guard);
        Ok(rx)
    }

    /// Hold an index's 1m bars.
    async fn subscribe_index(
        &self,
        symbol: String,
    ) -> Result<broadcast::Receiver<BarEvent>, BrokerageError> {
        let resolve = self.resolve_index.clone();
        self.hold_by_id(symbol, &resolve, MAX_IDS_PER_CALL, "indexes", |held| {
            &mut held.indexes
        })
        .await
    }

    /// Hold an option contract's 1m bars, polled on the odd ticks.
    async fn subscribe_option(
        &self,
        symbol: String,
    ) -> Result<broadcast::Receiver<BarEvent>, BrokerageError> {
        let resolve = self.resolve_option.clone();
        self.hold_by_id(
            symbol,
            &resolve,
            MAX_IDS_PER_CALL,
            "option contracts",
            |held| &mut held.option_bars,
        )
        .await
    }

    /// Hold an index's quote rows (`$SPX`), the rows its 1m bar folds.
    ///
    /// # Errors
    /// An index the venue restricts or does not list, its refusal, or the 11th
    /// index.
    pub async fn subscribe_index_quotes(
        &self,
        symbol: &str,
    ) -> Result<broadcast::Receiver<Value>, BrokerageError> {
        let resolve = self.resolve_index.clone();
        self.hold_by_id(
            symbol.to_string(),
            &resolve,
            MAX_IDS_PER_CALL,
            "index quotes",
            |held| &mut held.index_quotes,
        )
        .await
    }

    /// Hold an option contract's quote rows (its OCC symbol), polled on the odd
    /// ticks.
    ///
    /// # Errors
    /// A contract the venue does not list, its refusal, or the 21st contract.
    pub async fn subscribe_option_quotes(
        &self,
        symbol: &str,
    ) -> Result<broadcast::Receiver<Value>, BrokerageError> {
        let resolve = self.resolve_option.clone();
        self.hold_by_id(
            symbol.to_uppercase(),
            &resolve,
            MAX_SYMBOLS_PER_QUOTE,
            "option quote contracts",
            |held| &mut held.option_quotes,
        )
        .await
    }

    /// Hold a live chain's contracts, each `(OCC, venue id)` as its listing
    /// names it: one receiver per contract, in order, its quote rows asked in
    /// the rotation it shares with the held quote contracts ([`option_chunk`]).
    /// It asks the venue nothing and holds any number.
    pub fn subscribe_chain(
        &self,
        contracts: &[(String, String)],
    ) -> Vec<broadcast::Receiver<Value>> {
        let mut held = self.held();
        let rxs = contracts
            .iter()
            .map(|(occ, id)| {
                let (_, tx) = (held.chain_quotes)
                    .entry(occ.to_uppercase())
                    .or_insert_with(|| (id.clone(), broadcast::channel(8).0));
                let rx = tx.subscribe();
                held.replay.insert(id.clone());
                rx
            })
            .collect();
        self.start(&mut held);
        rxs
    }
}

impl LiveStream for RhPoller {
    /// `from_time` backfill is ignored: history is the hub's own read.
    fn subscribe_bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        _from_time: Option<i64>,
    ) -> Pin<
        Box<dyn Future<Output = Result<broadcast::Receiver<BarEvent>, BrokerageError>> + Send + '_>,
    > {
        let item = item.clone();
        Box::pin(async move {
            if timeframe != Timeframe::OneMinute {
                return Err(BrokerageError::Unsupported(format!(
                    "robinhood-agentic streams 1m bars alone, not {timeframe}"
                )));
            }
            let symbol = match &item {
                Subject::Instrument(Instrument::Index { symbol }) => {
                    return self.subscribe_index(symbol.clone()).await;
                }
                Subject::Instrument(Instrument::Option { .. }) => {
                    return self.subscribe_option(item.key()).await;
                }
                Subject::Instrument(Instrument::Equity { symbol }) => symbol.clone(),
                _ => {
                    return Err(BrokerageError::Unsupported(format!(
                        "robinhood-agentic streams stocks, indexes and options, not {item}"
                    )));
                }
            };
            if let Some(tx) = self.held().symbols.get(&symbol) {
                return Ok(tx.subscribe());
            }
            let full = || {
                BrokerageError::Provider(format!(
                    "robinhood-agentic streams at most {MAX_SYMBOLS_PER_CALL} symbols"
                ))
            };
            if self.held().symbols.len() >= MAX_SYMBOLS_PER_CALL {
                return Err(full());
            }
            (self.quotes)(vec![symbol.clone()]).await?;
            let mut held = self.held();
            if let Some(tx) = held.symbols.get(&symbol) {
                return Ok(tx.subscribe());
            }
            if held.symbols.len() >= MAX_SYMBOLS_PER_CALL {
                return Err(full());
            }
            let (tx, rx) = broadcast::channel(64);
            held.symbols.insert(symbol, tx);
            self.start(&mut held);
            Ok(rx)
        })
    }

    fn unsubscribe(
        &self,
        item: &Subject,
        _timeframe: Timeframe,
    ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
        let symbol = item.key();
        let mut held = self.held();
        held.symbols.remove(&symbol);
        held.indexes.remove(&symbol);
        held.option_bars.remove(&symbol);
        Box::pin(async { Ok(()) })
    }

    fn stream_status_rx(&self, _item: &Subject) -> Option<broadcast::Receiver<StreamStatus>> {
        Some(self.status.subscribe())
    }
}

#[cfg(test)]
pub(crate) mod tests {

    fn it(text: &str) -> Subject {
        text.parse().expect("an item")
    }
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;
    use crate::mcp::calls::RawBar;

    /// 10:00 ET Tuesday 2026-09-15.
    const T: i64 = 1_789_480_800;

    fn row(time: i64, close: &str, interpolated: bool) -> RawBar {
        RawBar {
            begins_at: jiff::Timestamp::from_second(time)
                .expect("an instant")
                .to_string(),
            open_price: "100".into(),
            high_price: "101".into(),
            low_price: "99".into(),
            close_price: close.into(),
            volume: if interpolated { 0 } else { 10 },
            interpolated,
        }
    }

    fn answer(rows: Vec<RawBar>) -> Vec<RawSeries> {
        vec![RawSeries {
            symbol: "AAPL".into(),
            bars: rows,
        }]
    }

    fn tracking() -> PollState {
        let mut state = PollState::default();
        state.track(&["AAPL".to_string()]);
        state
    }

    /// `(time, close, closed)` per event.
    fn read(events: &[(String, BarEvent)]) -> Vec<(i64, f64, bool)> {
        events
            .iter()
            .map(|(_, event)| match event {
                BarEvent::Live(snap) => (snap.bar.time, px::to_f64(snap.bar.close), snap.is_closed),
                other => panic!("{other:?}"),
            })
            .collect()
    }

    /// `T` plus `offset` milliseconds, a poll's `now`.
    fn at(offset: i64) -> i64 {
        T * 1000 + offset
    }

    #[test]
    fn a_minute_closes_at_the_first_poll_a_second_past_its_end_with_that_polls_read() {
        let mut state = tracking();
        let step = |state: &mut PollState, close, now| {
            read(&poll_step(state, &answer(vec![row(T, close, false)]), now))
        };
        assert_eq!(step(&mut state, "100.5", at(10_000)), [(T, 100.5, false)]);
        assert_eq!(
            step(&mut state, "100.5", at(10_500)),
            [],
            "no change, no frame"
        );
        assert_eq!(step(&mut state, "100.7", at(60_000)), [(T, 100.7, false)]);
        assert_eq!(
            step(&mut state, "100.8", at(60_500)),
            [(T, 100.8, false)],
            "not closed at end + 0.5 s"
        );
        assert_eq!(step(&mut state, "100.9", at(61_000)), [(T, 100.9, true)]);
        assert_eq!(
            step(&mut state, "101.0", at(62_000)),
            [],
            "a change at end + 2 s is dropped"
        );
    }

    #[test]
    fn an_interpolated_row_is_no_bar() {
        let mut state = tracking();
        for offset in [10_000, 70_000, 100_000] {
            assert!(
                poll_step(&mut state, &answer(vec![row(T, "100", true)]), at(offset)).is_empty()
            );
        }
    }

    /// The next minute's first frame waits for the held one's close, which the
    /// relay would otherwise take from the forming frame, and comes in the same
    /// step.
    #[test]
    fn a_newer_minute_forms_in_the_step_that_closes_the_older() {
        let mut state = tracking();
        let both = |close| answer(vec![row(T, "100", false), row(T + 60, close, false)]);
        assert_eq!(
            read(&poll_step(
                &mut state,
                &answer(vec![row(T, "100", false)]),
                at(59_000)
            )),
            [(T, 100.0, false)]
        );
        assert_eq!(read(&poll_step(&mut state, &both("101"), at(60_500))), []);
        assert_eq!(
            read(&poll_step(&mut state, &both("102"), at(61_000))),
            [(T, 100.0, true), (T + 60, 102.0, false)]
        );
        assert_eq!(state.window(at(61_500)), (T + 60, T + 120));
    }

    #[test]
    fn a_gap_of_failed_polls_closes_the_minute_at_the_next_successful_poll() {
        let mut state = tracking();
        assert_eq!(
            read(&poll_step(
                &mut state,
                &answer(vec![row(T, "100", false)]),
                at(59_500)
            )),
            [(T, 100.0, false)]
        );
        assert_eq!(
            state.window(at(75_000)),
            (T, T + 120),
            "the open minute held"
        );
        assert_eq!(
            read(&poll_step(
                &mut state,
                &answer(vec![row(T, "100.3", false), row(T + 60, "101", false)]),
                at(75_000)
            )),
            [(T, 100.3, true), (T + 60, 101.0, false)]
        );
    }

    #[test]
    fn the_window_holds_the_previous_minute_until_a_second_past_its_end() {
        let state = tracking();
        assert_eq!(state.window(at(500)), (T - 60, T + 60));
        assert_eq!(state.window(at(1_000)), (T, T + 60));
    }

    type Answer = Box<dyn FnMut(usize) -> Result<Vec<RawSeries>, BrokerageError> + Send>;
    type QuoteAnswer = Box<dyn FnMut(usize) -> Vec<Value> + Send>;

    /// The fetches, faked: every bars and quotes call's symbols, and what each
    /// answers.
    pub(crate) struct Fake {
        calls: Mutex<Vec<Vec<String>>>,
        answer: Mutex<Answer>,
        quote_calls: Mutex<Vec<Vec<String>>>,
        quote_answer: Mutex<QuoteAnswer>,
        /// When each quotes call was asked, beside `quote_calls`.
        quote_at: Mutex<Vec<tokio::time::Instant>>,
        /// Whether a quotes call with no scripted answer returns a row for each symbol asked.
        echo: AtomicBool,
        /// Symbols the venue has started dropping.
        dropped: Mutex<Vec<String>>,
        crypto_calls: Mutex<Vec<Vec<String>>>,
        index_calls: Mutex<Vec<Vec<String>>>,
        book_calls: Mutex<Vec<Vec<String>>>,
        resolved: Mutex<Vec<String>>,
        option_bar_calls: Mutex<Vec<Vec<String>>>,
        /// What every option bars call answers.
        option_bar_rows: Mutex<Vec<Value>>,
        option_quote_calls: Mutex<Vec<Vec<String>>>,
        /// What every option quotes call answers.
        option_quote_rows: Mutex<Vec<Value>>,
        resolved_options: Mutex<Vec<String>>,
        /// The bounds each bars call asked.
        bounds: Mutex<Vec<Bounds>>,
    }

    pub(crate) fn poller(
        answer: impl FnMut(usize) -> Result<Vec<RawSeries>, BrokerageError> + Send + 'static,
        open: bool,
    ) -> (Arc<RhPoller>, Arc<Fake>) {
        quoting(answer, |_| Vec::new(), open)
    }

    pub(crate) fn quoting(
        answer: impl FnMut(usize) -> Result<Vec<RawSeries>, BrokerageError> + Send + 'static,
        quote_answer: impl FnMut(usize) -> Vec<Value> + Send + 'static,
        open: bool,
    ) -> (Arc<RhPoller>, Arc<Fake>) {
        sessions(answer, quote_answer, open.then_some(Bounds::Extended), open)
    }

    /// [`hours`] with the 24/5 day open whenever minutes are asked.
    fn sessions(
        answer: impl FnMut(usize) -> Result<Vec<RawSeries>, BrokerageError> + Send + 'static,
        quote_answer: impl FnMut(usize) -> Vec<Value> + Send + 'static,
        bounds: Option<Bounds>,
        regular: bool,
    ) -> (Arc<RhPoller>, Arc<Fake>) {
        let (poller, fake, ..) = hours(answer, quote_answer, bounds, bounds.is_some(), regular);
        (poller, fake)
    }

    /// `$SPX` resolves to `SPX_ID`, every other index is refused; an index
    /// call answers each id at 5000 stamped now. The minutes' bounds, then
    /// each flag its session open: the 24/5 day (quotes, books), the regular;
    /// each is returned to move.
    pub(crate) fn hours(
        answer: impl FnMut(usize) -> Result<Vec<RawSeries>, BrokerageError> + Send + 'static,
        quote_answer: impl FnMut(usize) -> Vec<Value> + Send + 'static,
        bounds: Option<Bounds>,
        h24: bool,
        regular: bool,
    ) -> (Arc<RhPoller>, Arc<Fake>, Arc<AtomicBool>, Arc<AtomicBool>) {
        let fake = Arc::new(Fake {
            calls: Mutex::default(),
            answer: Mutex::new(Box::new(answer)),
            quote_calls: Mutex::default(),
            quote_answer: Mutex::new(Box::new(quote_answer)),
            quote_at: Mutex::default(),
            echo: AtomicBool::new(false),
            dropped: Mutex::default(),
            crypto_calls: Mutex::default(),
            index_calls: Mutex::default(),
            book_calls: Mutex::default(),
            resolved: Mutex::default(),
            option_bar_calls: Mutex::default(),
            option_bar_rows: Mutex::default(),
            option_quote_calls: Mutex::default(),
            option_quote_rows: Mutex::default(),
            resolved_options: Mutex::default(),
            bounds: Mutex::default(),
        });
        let bars_fake = fake.clone();
        let bars: BarsFetch = Arc::new(move |symbols, asked, _, _| {
            bars_fake.bounds.lock().expect("bounds").push(asked);
            let mut calls = bars_fake.calls.lock().expect("calls");
            calls.push(symbols);
            let n = calls.len();
            let answer = (bars_fake.answer.lock().expect("answer"))(n);
            Box::pin(async move { answer })
        });
        let rows_fake = fake.clone();
        let quote_rows: QuotesFetch = Arc::new(move |symbols| {
            let dropped = rows_fake.dropped.lock().expect("dropped").clone();
            let mut calls = rows_fake.quote_calls.lock().expect("calls");
            rows_fake
                .quote_at
                .lock()
                .expect("times")
                .push(tokio::time::Instant::now());
            calls.push(symbols.clone());
            let n = calls.len();
            let mut rows = (rows_fake.quote_answer.lock().expect("answer"))(n);
            if rows.is_empty() && rows_fake.echo.load(Ordering::Relaxed) {
                rows = symbols
                    .iter()
                    .map(|symbol| quote_of(symbol, "2026-09-15T14:00:01Z"))
                    .collect();
            }
            rows.retain(|row| !dropped.iter().any(|s| row["symbol"] == s.as_str()));
            Box::pin(async move { Ok(rows) })
        });
        let quotes_fake = fake.clone();
        let quotes: QuotesFetch = Arc::new(move |symbols| {
            let dropped = quotes_fake.dropped.lock().expect("dropped").clone();
            let answer = if symbols == ["ZZZZ"] || symbols.iter().any(|s| dropped.contains(s)) {
                Err(BrokerageError::NotFound("dropped".into()))
            } else {
                let mut calls = quotes_fake.quote_calls.lock().expect("calls");
                calls.push(symbols);
                let n = calls.len();
                Ok((quotes_fake.quote_answer.lock().expect("answer"))(n))
            };
            Box::pin(async move { answer })
        });
        // Every pair but `ZZZ-USD` answers, unhyphenated, its bid moving every
        // second call.
        let crypto_fake = fake.clone();
        let crypto_rows: QuotesFetch = Arc::new(move |pairs| {
            let mut calls = crypto_fake.crypto_calls.lock().expect("calls");
            calls.push(pairs.clone());
            let bid_at = format!("2026-09-15T14:00:{:02}Z", calls.len() / 2);
            let rows = pairs
                .iter()
                .filter(|pair| *pair != "ZZZ-USD")
                .map(|pair| crypto_quote(&pair.replace('-', ""), &bid_at))
                .collect();
            Box::pin(async move { Ok(rows) })
        });
        let index_fake = fake.clone();
        let index_rows: QuotesFetch = Arc::new(move |ids| {
            let ts = taji_plugin::clock::now().as_second();
            let rows = ids
                .iter()
                .map(|id| serde_json::json!({"instrument_id": id, "value": 5000.0, "ts_utc": ts}))
                .collect();
            index_fake.index_calls.lock().expect("calls").push(ids);
            Box::pin(async move { Ok(rows) })
        });
        // Every symbol but `ZZZZ` answers a book whose `updated_at` moves every
        // second call.
        let books_fake = fake.clone();
        let books: BooksFetch = Arc::new(move |symbols| {
            let mut calls = books_fake.book_calls.lock().expect("calls");
            calls.push(symbols.clone());
            let updated_at = format!("2026-09-15T14:00:{:02}Z", calls.len() / 2);
            let rows = symbols
                .iter()
                .filter(|symbol| *symbol != "ZZZZ")
                .map(|symbol| {
                    serde_json::json!({"symbol": symbol, "updated_at": updated_at,
                        "bids": [{"price": "99.9", "quantity": 300}],
                        "asks": [{"price": "100.1", "quantity": 200}]})
                })
                .collect();
            Box::pin(async move { Ok(rows) })
        });
        let option_bars_fake = fake.clone();
        let option_bars: OptionBarsFetch = Arc::new(move |ids, _, _| {
            option_bars_fake
                .option_bar_calls
                .lock()
                .expect("calls")
                .push(ids);
            let rows = option_bars_fake
                .option_bar_rows
                .lock()
                .expect("rows")
                .clone();
            Box::pin(async move { Ok(rows) })
        });
        let option_rows_fake = fake.clone();
        let option_rows: QuotesFetch = Arc::new(move |ids| {
            option_rows_fake
                .option_quote_calls
                .lock()
                .expect("calls")
                .push(ids);
            let rows = option_rows_fake
                .option_quote_rows
                .lock()
                .expect("rows")
                .clone();
            Box::pin(async move { Ok(rows) })
        });
        let resolve_option_fake = fake.clone();
        let resolve_option: IdResolve = Arc::new(move |symbol| {
            resolve_option_fake
                .resolved_options
                .lock()
                .expect("resolved")
                .push(symbol.clone());
            Box::pin(async move {
                if symbol == OPTION {
                    Ok(OPTION_ID.to_string())
                } else if symbol.starts_with("ZZA") {
                    Ok(format!("id-{symbol}"))
                } else {
                    Err(BrokerageError::NotFound(format!("{symbol} is not listed")))
                }
            })
        });
        let resolve_fake = fake.clone();
        let resolve_index: IdResolve = Arc::new(move |symbol| {
            resolve_fake
                .resolved
                .lock()
                .expect("resolved")
                .push(symbol.clone());
            Box::pin(async move {
                if symbol == "$SPX" {
                    Ok(SPX_ID.to_string())
                } else {
                    Err(BrokerageError::NotFound(format!("{symbol} is restricted")))
                }
            })
        });
        let h24 = Arc::new(AtomicBool::new(h24));
        let h24_flag = h24.clone();
        let regular = Arc::new(AtomicBool::new(regular));
        let regular_flag = regular.clone();
        let poller = RhPoller::new(
            bars,
            quotes,
            quote_rows,
            crypto_rows,
            index_rows,
            option_bars,
            option_rows,
            books,
            resolve_index,
            resolve_option,
            Arc::new(move || bounds),
            Arc::new(move || h24.load(Ordering::Relaxed)),
            Arc::new(move || regular.load(Ordering::Relaxed)),
        );
        (poller, fake, h24_flag, regular_flag)
    }

    const SPX_ID: &str = "00000000-0000-4000-8000-00000000000a";
    pub(crate) const OPTION: &str = "ZZA260116C00012500";
    pub(crate) const OPTION_ID: &str = "00000000-0000-4000-8000-000000000001";

    /// What every option quotes call answers from now.
    pub(crate) fn answer_options(fake: &Fake, rows: Vec<Value>) {
        *fake.option_quote_rows.lock().expect("rows") = rows;
    }

    /// Every option quotes call's ids.
    pub(crate) fn option_quote_calls(fake: &Fake) -> Vec<Vec<String>> {
        fake.option_quote_calls.lock().expect("calls").clone()
    }

    /// Every book call's symbols.
    pub(crate) fn book_calls(fake: &Fake) -> Vec<Vec<String>> {
        fake.book_calls.lock().expect("calls").clone()
    }

    fn index_calls(fake: &Fake) -> Vec<Vec<String>> {
        fake.index_calls.lock().expect("calls").clone()
    }

    pub(crate) fn calls(fake: &Fake) -> Vec<Vec<String>> {
        fake.calls.lock().expect("calls").clone()
    }

    pub(crate) fn quote_calls(fake: &Fake) -> Vec<Vec<String>> {
        fake.quote_calls.lock().expect("calls").clone()
    }

    /// A vendor quote row for AAPL whose bid moved at `bid_at`.
    fn quote(bid_at: &str) -> Value {
        quote_of("AAPL", bid_at)
    }

    pub(crate) fn quote_of(symbol: &str, bid_at: &str) -> Value {
        serde_json::json!({
            "symbol": symbol,
            "last_trade_price": "100",
            "venue_last_trade_time": "2026-09-15T14:00:00Z",
            "bid_price": "99.9",
            "venue_bid_time": bid_at,
            "ask_price": "100.1",
            "venue_ask_time": "2026-09-15T14:00:00Z",
        })
    }

    fn crypto_quote(symbol: &str, bid_at: &str) -> Value {
        serde_json::json!({
            "symbol": symbol,
            "id": "00000000-0000-0000-0000-000000000401",
            "bid_price": "100000",
            "bid_time": bid_at,
            "ask_price": "100100",
            "ask_time": "2026-09-15T14:00:00Z",
            "mark_price": "100050",
            "open_price": "99900",
            "updated_at": bid_at,
        })
    }

    fn names(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("S{i}")).collect()
    }

    #[tokio::test(start_paused = true)]
    async fn the_capped_symbols_cost_one_call_a_tick_and_one_more_is_refused() {
        let (poller, fake) = poller(|_| Ok(Vec::new()), true);
        let mut held = Vec::new();
        for symbol in names(MAX_SYMBOLS_PER_CALL) {
            held.push(
                poller
                    .subscribe_bars(&it(&format!("equity:{symbol}")), Timeframe::OneMinute, None)
                    .await
                    .expect("held"),
            );
        }
        let over = poller
            .subscribe_bars(
                &it(&format!("equity:S{MAX_SYMBOLS_PER_CALL}")),
                Timeframe::OneMinute,
                None,
            )
            .await;
        assert!(
            matches!(&over, Err(BrokerageError::Provider(why)) if *why == format!("robinhood-agentic streams at most {MAX_SYMBOLS_PER_CALL} symbols")),
            "{over:?}"
        );
        tokio::time::sleep(Duration::from_millis(1_750)).await;
        let calls = calls(&fake);
        assert_eq!(calls.len(), 4, "one call per tick at 0, 0.5, 1 and 1.5 s");
        let mut all = names(MAX_SYMBOLS_PER_CALL);
        all.sort();
        assert!(calls.iter().all(|call| *call == all), "{calls:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_symbol_the_venue_drops_is_refused_at_subscribe() {
        let (poller, fake) = poller(|_| Ok(Vec::new()), true);
        assert!(matches!(
            poller
                .subscribe_bars(&it("equity:ZZZZ"), Timeframe::OneMinute, None)
                .await,
            Err(BrokerageError::NotFound(_))
        ));
        assert!(matches!(
            poller
                .subscribe_bars(&it("equity:AAPL"), Timeframe::FiveMinute, None)
                .await,
            Err(BrokerageError::Unsupported(_))
        ));
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert!(calls(&fake).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn a_throttle_skips_five_seconds_of_ticks_and_never_bursts() {
        let (poller, fake) = poller(
            |n| {
                if n == 1 {
                    Err(BrokerageError::RateLimited {
                        retry_after_ms: 5_000,
                    })
                } else {
                    Ok(Vec::new())
                }
            },
            true,
        );
        let mut status = poller.stream_status_rx(&it("equity:AAPL")).expect("a rail");
        let _bars = poller
            .subscribe_bars(&it("equity:AAPL"), Timeframe::OneMinute, None)
            .await
            .expect("held");
        tokio::time::sleep(Duration::from_millis(6_250)).await;
        assert_eq!(
            calls(&fake).len(),
            3,
            "0 s throttled, 0.5–5 s skipped, then 5.5 and 6 s"
        );
        assert_eq!(status.try_recv().ok(), Some(StreamStatus::Reconnecting));
        assert_eq!(status.try_recv().ok(), Some(StreamStatus::Connected));
    }

    /// One throttle between answering polls is no reconnect: the feed's
    /// liveness holds while its polls answer.
    #[tokio::test(start_paused = true)]
    async fn a_throttle_between_answers_holds_the_status() {
        let (poller, _fake) = poller(
            |n| {
                if n == 2 {
                    Err(BrokerageError::RateLimited {
                        retry_after_ms: 5_000,
                    })
                } else {
                    Ok(Vec::new())
                }
            },
            true,
        );
        let mut status = poller.stream_status_rx(&it("equity:AAPL")).expect("a rail");
        let _bars = poller
            .subscribe_bars(&it("equity:AAPL"), Timeframe::OneMinute, None)
            .await
            .expect("held");
        tokio::time::sleep(Duration::from_millis(7_000)).await;
        assert_eq!(status.try_recv().ok(), Some(StreamStatus::Connected));
        assert!(status.try_recv().is_err(), "no reconnect");
    }

    #[tokio::test(start_paused = true)]
    async fn thirty_failed_polls_disconnect_and_end_every_relay() {
        let (poller, fake) = poller(|_| Err(BrokerageError::Provider("down".into())), true);
        let mut status = poller.stream_status_rx(&it("equity:AAPL")).expect("a rail");
        let mut bars = poller
            .subscribe_bars(&it("equity:AAPL"), Timeframe::OneMinute, None)
            .await
            .expect("held");
        tokio::time::sleep(Duration::from_secs(40)).await;
        assert_eq!(calls(&fake).len(), 30);
        assert_eq!(status.try_recv().ok(), Some(StreamStatus::Disconnected));
        assert!(matches!(
            bars.try_recv(),
            Err(broadcast::error::TryRecvError::Closed)
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn a_refused_grant_disconnects_at_once() {
        let (poller, fake) = poller(|_| Err(BrokerageError::Auth("401".into())), true);
        let mut status = poller.stream_status_rx(&it("equity:AAPL")).expect("a rail");
        let _bars = poller
            .subscribe_bars(&it("equity:AAPL"), Timeframe::OneMinute, None)
            .await
            .expect("held");
        tokio::time::sleep(Duration::from_secs(5)).await;
        assert_eq!(calls(&fake).len(), 1);
        assert_eq!(status.try_recv().ok(), Some(StreamStatus::Disconnected));
    }

    /// The live minutes' bounds: `extended` through 19:59 and from 04:00 ET,
    /// `24_5` the night between two session days, none on a weekend or a
    /// holiday's eve.
    #[test]
    fn the_live_minutes_are_extended_by_day_and_24_5_overnight() {
        let at = |utc: &str| utc.parse::<jiff::Timestamp>().expect(utc);
        for (utc, et, bounds) in [
            ("2026-11-04T00:59:00Z", "Tue 19:59", Some(Bounds::Extended)),
            ("2026-11-04T03:00:00Z", "Tue 22:00", Some(Bounds::Hours24x5)),
            ("2026-11-04T09:00:00Z", "Wed 04:00", Some(Bounds::Extended)),
            ("2026-11-07T02:00:00Z", "Fri 21:00", None),
            ("2026-11-07T17:00:00Z", "Sat 12:00", None),
            ("2026-11-26T03:00:00Z", "Wed 2026-11-25 22:00", None),
        ] {
            assert_eq!(live_bounds(at(utc)), bounds, "{et} ET");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn nothing_is_asked_outside_the_extended_session() {
        let (poller, fake) = poller(|_| Ok(Vec::new()), false);
        let _bars = poller
            .subscribe_bars(&it("equity:AAPL"), Timeframe::OneMinute, None)
            .await
            .expect("held");
        tokio::time::sleep(Duration::from_secs(5)).await;
        assert!(calls(&fake).is_empty());
    }

    /// The 24/5 window reads shut at a subscribe while shut, opens with the
    /// day, when rows resume, and shuts once at its edge however many ticks
    /// pass after it.
    #[tokio::test(start_paused = true)]
    async fn the_quote_window_changes_once_per_edge_and_rows_resume_when_it_opens() {
        let (poller, _fake, h24, _) = hours(
            |_| Ok(Vec::new()),
            |n| vec![quote(&format!("2026-09-15T14:00:{:02}Z", n % 60))],
            None,
            false,
            false,
        );
        let mut quotes = poller.subscribe_quotes("AAPL").await.expect("held");
        let mut windows = poller.windows();
        assert!(!windows.borrow_and_update().h24, "shut at the subscribe");
        tokio::time::sleep(Duration::from_millis(1_750)).await;
        assert!(quotes.try_recv().is_err(), "nothing while shut");
        assert!(!windows.has_changed().expect("held"), "no edge while shut");

        h24.store(true, Ordering::Relaxed);
        tokio::time::sleep(Duration::from_millis(1_750)).await;
        assert!(windows.has_changed().expect("held") && windows.borrow_and_update().h24);
        assert!(quotes.try_recv().is_ok(), "rows resume with the window");

        h24.store(false, Ordering::Relaxed);
        tokio::time::sleep(Duration::from_millis(5_000)).await;
        assert!(windows.has_changed().expect("held") && !windows.borrow_and_update().h24);
        assert!(
            !windows.has_changed().expect("held"),
            "one edge, not one per tick"
        );
    }

    /// Overnight on a weekday (the 24/5 day open, the extended session shut)
    /// a held equity's minutes are asked in `24_5`, one call a tick, beside its
    /// quotes and book; on a weekend, with both shut, nothing is.
    #[tokio::test(start_paused = true)]
    async fn overnight_on_a_weekday_minutes_ask_24_5_beside_quotes_and_nothing_on_a_weekend() {
        for (bounds, h24) in [(Some(Bounds::Hours24x5), true), (None, false)] {
            let (poller, fake, ..) = hours(|_| Ok(Vec::new()), |_| Vec::new(), bounds, h24, false);
            let _bars = poller
                .subscribe_bars(&it("equity:AAPL"), Timeframe::OneMinute, None)
                .await
                .expect("held");
            let _quotes = poller.subscribe_quotes("AAPL").await.expect("held");
            let _book = poller.subscribe_depth("AAPL").await.expect("held");
            let (checks, book_checks) = (
                quote_calls(&fake).len(),
                fake.book_calls.lock().expect("calls").len(),
            );
            tokio::time::sleep(Duration::from_millis(1_750)).await;
            let polled = quote_calls(&fake).len() - checks;
            let books = fake.book_calls.lock().expect("calls").len() - book_checks;
            let asked = fake.bounds.lock().expect("bounds").clone();
            assert_eq!(
                asked,
                bounds.map_or(Vec::new(), |b| vec![b; 4]),
                "{bounds:?}"
            );
            assert_eq!((polled > 0, books > 0), (h24, h24), "h24 {h24}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_bars_consumer_costs_a_call_a_tick_and_a_quotes_consumer_one_in_three() {
        let (poller, fake) = echoing();
        let _bars = poller
            .subscribe_bars(&it("equity:AAPL"), Timeframe::OneMinute, None)
            .await
            .expect("held");
        let _quotes = poller.subscribe_quotes("AAPL").await.expect("held");
        tokio::time::sleep(Duration::from_millis(1_750)).await;
        assert_eq!(calls(&fake).len(), 4, "one historicals call per tick");
        assert_eq!(
            quote_calls(&fake),
            vec![vec!["AAPL".to_string()]; 3],
            "the bars subscribe's check, then a quotes call at 0 and 1.5 s"
        );
    }

    /// The bars and quotes calls of one tick run side by side: each taking
    /// 300 ms, both answer 300 ms in, not 600.
    #[tokio::test(start_paused = true)]
    async fn one_ticks_fetches_run_in_parallel() {
        let began = tokio::time::Instant::now();
        let answered = Arc::new(Mutex::new(Vec::new()));
        let slow = |what: &'static str| {
            let answered = answered.clone();
            move || {
                let answered = answered.clone();
                async move {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    answered
                        .lock()
                        .expect("answered")
                        .push((what, began.elapsed()));
                }
            }
        };
        let bars_done = slow("bars");
        let bars: BarsFetch = Arc::new(move |_, _, _, _| {
            let done = bars_done();
            Box::pin(async move {
                done.await;
                Ok(Vec::new())
            })
        });
        let rows_done = slow("quotes");
        let quote_rows: QuotesFetch = Arc::new(move |_| {
            let done = rows_done();
            Box::pin(async move {
                done.await;
                Ok(Vec::new())
            })
        });
        let instant: QuotesFetch = Arc::new(|_| Box::pin(async { Ok(Vec::new()) }));
        let poller = RhPoller::new(
            bars,
            instant.clone(),
            quote_rows,
            instant.clone(),
            instant.clone(),
            Arc::new(|_, _, _| Box::pin(async { Ok(Vec::new()) })),
            instant.clone(),
            instant,
            Arc::new(|_| Box::pin(async { Ok(String::new()) })),
            Arc::new(|_| Box::pin(async { Ok(String::new()) })),
            Arc::new(|| Some(Bounds::Extended)),
            Arc::new(|| true),
            Arc::new(|| true),
        );
        let _bars = poller
            .subscribe_bars(&it("equity:AAPL"), Timeframe::OneMinute, None)
            .await
            .expect("held");
        let _quotes = poller.subscribe_quotes("AAPL").await.expect("held");
        tokio::time::sleep(Duration::from_millis(450)).await;
        let mut answered = answered.lock().expect("answered").clone();
        answered.sort();
        assert_eq!(
            answered,
            [
                ("bars", Duration::from_millis(300)),
                ("quotes", Duration::from_millis(300))
            ]
        );
    }

    fn echoing() -> (Arc<RhPoller>, Arc<Fake>) {
        let (poller, fake) = poller(|_| Ok(Vec::new()), true);
        fake.echo.store(true, Ordering::Relaxed);
        (poller, fake)
    }

    /// Each quotes call's symbols with when it was asked, in seconds.
    fn timed(fake: &Fake) -> Vec<(f64, Vec<String>)> {
        let first = fake.quote_at.lock().expect("times")[0];
        let at = fake.quote_at.lock().expect("times").clone();
        at.iter()
            .zip(quote_calls(fake))
            .map(|(at, symbols)| ((*at - first).as_secs_f64(), symbols))
            .collect()
    }

    /// The longest wait between two calls that name `symbol`, over `span` seconds.
    fn longest_gap(calls: &[(f64, Vec<String>)], symbol: &str, span: f64) -> f64 {
        let mut seen: Vec<f64> = calls
            .iter()
            .filter(|(_, symbols)| symbols.iter().any(|s| s == symbol))
            .map(|(at, _)| *at)
            .collect();
        seen.push(span);
        seen.windows(2)
            .map(|pair| pair[1] - pair[0])
            .fold(0.0, f64::max)
    }

    #[tokio::test(start_paused = true)]
    async fn the_sixty_first_quote_symbol_is_refused() {
        let (poller, fake) = poller(|_| Ok(Vec::new()), true);
        let mut held = Vec::new();
        for symbol in names(MAX_QUOTE_HOLDS) {
            held.push(poller.subscribe_quotes(&symbol).await.expect("held"));
        }
        let refused = poller.subscribe_quotes("S60").await;
        assert!(
            matches!(&refused, Err(BrokerageError::Provider(why)) if why == "robinhood-agentic streams at most 60 quote symbols"),
            "{refused:?}"
        );
        assert!(quote_calls(&fake).is_empty(), "a subscribe asks nothing");
    }

    /// 40 subscribes at once, equities and pairs, ask the venue nothing.
    #[tokio::test(start_paused = true)]
    async fn a_subscribe_makes_no_call() {
        let (poller, fake) = poller(|_| Ok(Vec::new()), true);
        let mut held = Vec::new();
        for symbol in names(40) {
            held.push(poller.subscribe_quotes(&symbol).await.expect("held"));
        }
        held.push(
            poller
                .subscribe_crypto_quotes("ZZZ-USD")
                .await
                .expect("held, whatever the venue answers"),
        );
        assert!(quote_calls(&fake).is_empty());
        assert!(fake.crypto_calls.lock().expect("calls").is_empty());
    }

    /// 60 held equities, none served: three chunks of 20, one chunk a tick, so
    /// 2 calls a second and every symbol asked each 1.5 s.
    #[tokio::test(start_paused = true)]
    async fn sixty_held_equities_cost_two_calls_a_second_and_each_is_asked_within_1_5_s() {
        let (poller, fake) = echoing();
        let mut held = Vec::new();
        for symbol in names(MAX_QUOTE_HOLDS) {
            held.push(poller.subscribe_quotes(&symbol).await.expect("held"));
        }
        tokio::time::sleep(Duration::from_millis(29_750)).await;
        let calls = timed(&fake);
        assert!(calls.len() <= 60, "{} calls in 30 s", calls.len());
        assert!(calls.iter().all(|(_, symbols)| symbols.len() <= 20));
        for symbol in names(MAX_QUOTE_HOLDS) {
            let gap = longest_gap(&calls, &symbol, 29.5);
            assert!(gap <= 1.5 + 1e-9, "{symbol} waited {gap} s");
        }
        assert_eq!(held.len(), MAX_QUOTE_HOLDS, "none lapsed");
    }

    /// 10 unserved symbols beside 50 the window serves: one call per 1.5 s,
    /// naming the 10 alone.
    #[tokio::test(start_paused = true)]
    async fn ten_unserved_equities_cost_two_thirds_of_a_call_a_second_and_the_served_none() {
        let (poller, fake) = echoing();
        let mut held = Vec::new();
        for symbol in names(MAX_QUOTE_HOLDS) {
            held.push(poller.subscribe_quotes(&symbol).await.expect("held"));
        }
        let unserved: Vec<String> = names(MAX_QUOTE_HOLDS)[50..].to_vec();
        poller.serving(names(50).into_iter().collect());
        tokio::time::sleep(Duration::from_millis(29_750)).await;
        let calls = timed(&fake);
        assert!(calls.len() <= 20, "{} calls in 30 s", calls.len());
        let mut asked: Vec<String> = calls.iter().flat_map(|(_, s)| s.clone()).collect();
        asked.sort();
        asked.dedup();
        let mut want = unserved.clone();
        want.sort();
        assert_eq!(asked, want);
        for symbol in &unserved {
            let gap = longest_gap(&calls, symbol, 29.5);
            assert!(gap <= 1.5 + 1e-9, "{symbol} waited {gap} s");
        }
    }

    /// Crypto rotates apart from equities: its own 2 a second.
    #[tokio::test(start_paused = true)]
    async fn sixty_held_pairs_cost_two_calls_a_second_apart_from_the_equities() {
        let (poller, fake) = echoing();
        let pairs: Vec<String> = (0..MAX_QUOTE_HOLDS).map(|i| format!("C{i}-USD")).collect();
        let mut held = Vec::new();
        for pair in &pairs {
            held.push(poller.subscribe_crypto_quotes(pair).await.expect("held"));
        }
        let _equity = poller.subscribe_quotes("AAPL").await.expect("held");
        tokio::time::sleep(Duration::from_millis(29_750)).await;
        let crypto = fake.crypto_calls.lock().expect("calls").clone();
        assert!(crypto.len() <= 60, "{} crypto calls in 30 s", crypto.len());
        assert!(crypto.iter().all(|call| call.len() <= 20));
        for pair in &pairs {
            assert!(crypto.iter().any(|call| call.contains(pair)), "{pair}");
        }
        assert!(
            quote_calls(&fake).len() <= 20,
            "one symbol: one call per 1.5 s"
        );
    }

    /// A symbol the window serves leaves the rotation, and returns when it stops.
    #[tokio::test(start_paused = true)]
    async fn a_served_symbol_leaves_the_rotation_and_returns() {
        let (poller, fake) = echoing();
        let _a = poller.subscribe_quotes("AAA").await.expect("held");
        let _b = poller.subscribe_quotes("BBB").await.expect("held");
        poller.serving(["AAA".to_string()].into());
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert!(quote_calls(&fake).iter().all(|call| *call == ["BBB"]));
        let asked = quote_calls(&fake).len();
        poller.serving(Default::default());
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert!(
            quote_calls(&fake)[asked..]
                .iter()
                .all(|call| *call == ["AAA", "BBB"])
        );
    }

    /// The venue's silent drop is the poll's end of that hold alone.
    #[tokio::test(start_paused = true)]
    async fn a_symbol_the_venue_drops_lapses_its_hold_and_no_other() {
        let (poller, fake) = echoing();
        let mut status = poller.stream_status_rx(&it("equity:AAPL")).expect("a rail");
        let mut aapl = poller.subscribe_quotes("AAPL").await.expect("held");
        let mut zzzz = poller.subscribe_quotes("ZZZZ").await.expect("held");
        let mut zzz = poller
            .subscribe_crypto_quotes("ZZZ-USD")
            .await
            .expect("held");
        let mut btc = poller
            .subscribe_crypto_quotes("BTC-USD")
            .await
            .expect("held");
        fake.dropped.lock().expect("dropped").push("ZZZZ".into());
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert!(matches!(
            zzzz.try_recv(),
            Err(broadcast::error::TryRecvError::Closed)
        ));
        assert!(matches!(
            zzz.try_recv(),
            Err(broadcast::error::TryRecvError::Closed)
        ));
        assert_eq!(aapl.try_recv().expect("AAPL's row")["symbol"], "AAPL");
        assert_eq!(btc.try_recv().expect("BTC's row")["symbol"], "BTCUSD");
        assert!(poller.held().quotes.contains_key("AAPL"));
        assert_eq!(status.try_recv().ok(), Some(StreamStatus::Connected));
        assert!(status.try_recv().is_err(), "no disconnect");
    }

    /// An answer naming no symbol is no drop: only one naming others drops the rest.
    #[test]
    fn an_empty_quote_answer_lapses_no_symbol_of_its_chunk() {
        let asked = ["AAPL".to_string(), "ZZZZ".to_string()];
        assert!(absent(&asked, &[], &EQUITY_QUOTE).is_empty());
        assert!(absent(&asked[..1], &[], &CRYPTO_QUOTE).is_empty());
        let named = [quote_of("AAPL", "2026-09-15T14:00:00Z")];
        assert_eq!(absent(&asked, &named, &EQUITY_QUOTE), ["ZZZZ"]);
    }

    #[tokio::test(start_paused = true)]
    async fn the_quotes_call_stops_with_its_last_receiver() {
        let (poller, fake) = poller(|_| Ok(Vec::new()), true);
        let _bars = poller
            .subscribe_bars(&it("equity:AAPL"), Timeframe::OneMinute, None)
            .await
            .expect("held");
        let quotes = poller.subscribe_quotes("AAPL").await.expect("held");
        tokio::time::sleep(Duration::from_millis(1_500)).await;
        drop(quotes);
        tokio::time::sleep(Duration::from_secs(1)).await;
        let (asked, bars) = (quote_calls(&fake).len(), calls(&fake).len());
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert_eq!(quote_calls(&fake).len(), asked, "no quotes call");
        assert_eq!(calls(&fake).len(), bars + 6, "the bars poll goes on");
    }

    #[tokio::test(start_paused = true)]
    async fn an_unchanged_quote_row_is_not_resent() {
        let rows = [
            vec![quote("2026-09-15T14:00:01Z")],
            vec![quote("2026-09-15T14:00:01Z")],
            vec![quote("2026-09-15T14:00:02Z")],
        ];
        let (poller, _fake) = quoting(
            |_| Ok(Vec::new()),
            move |n| rows.get(n.wrapping_sub(1)).cloned().unwrap_or_default(),
            true,
        );
        let mut quotes = poller.subscribe_quotes("AAPL").await.expect("held");
        tokio::time::sleep(Duration::from_millis(3_500)).await;
        let mut bids = Vec::new();
        while let Ok(row) = quotes.try_recv() {
            bids.push(row["bid_at_utc"].as_i64().expect("a bid time"));
        }
        assert_eq!(bids, [1_789_480_801, 1_789_480_802]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_second_listener_on_a_quiet_quote_gets_its_current_row() {
        let (poller, _fake) = quoting(
            |_| Ok(Vec::new()),
            |_| vec![quote("2026-09-15T14:00:01Z")],
            true,
        );
        let mut first = poller.subscribe_quotes("AAPL").await.expect("held");
        tokio::time::sleep(Duration::from_millis(3_500)).await;
        assert!(first.try_recv().is_ok(), "the first listener's row");
        assert!(first.try_recv().is_err(), "a quiet quote is not resent");
        let mut second = poller.subscribe_quotes("AAPL").await.expect("held");
        tokio::time::sleep(Duration::from_millis(1_600)).await;
        assert_eq!(
            second.try_recv().expect("the joiner's row")["bid_at_utc"],
            1_789_480_801
        );
    }

    /// Crypto trades around the clock: its quotes are polled with the equity
    /// session shut, the venue's `BTCUSD` answering `BTC-USD`, and a row only
    /// when a vendor time moved.
    #[tokio::test(start_paused = true)]
    async fn crypto_quotes_are_polled_at_any_hour_and_sent_on_change() {
        let (poller, fake) = poller(|_| Ok(Vec::new()), false);
        let mut btc = poller
            .subscribe_crypto_quotes("btc-usd")
            .await
            .expect("held");
        tokio::time::sleep(Duration::from_millis(1_750)).await;
        let crypto_calls = fake.crypto_calls.lock().expect("calls").clone();
        assert_eq!(
            crypto_calls,
            vec![vec!["BTC-USD".to_string()]; 2],
            "one call at 0 and 1.5 s"
        );
        assert!(calls(&fake).is_empty() && quote_calls(&fake).is_empty());
        let mut bids = Vec::new();
        while let Ok(row) = btc.try_recv() {
            assert_eq!(row["symbol"], "BTCUSD", "{row}");
            bids.push(row["bid_at_utc"].as_i64().expect("a bid time"));
        }
        assert_eq!(bids, [1_789_480_800, 1_789_480_801], "2 polls, 2 moves");
    }

    /// A held book is asked every other tick, all held symbols in one call,
    /// and sent only when its `updated_at` moved.
    #[tokio::test(start_paused = true)]
    async fn a_depth_subscription_yields_its_books_every_other_tick() {
        let (poller, fake) = poller(|_| Ok(Vec::new()), true);
        assert!(matches!(
            poller.subscribe_depth("ZZZZ").await,
            Err(BrokerageError::NotFound(_))
        ));
        let mut spy = poller.subscribe_depth("spy").await.expect("held");
        let _aapl = poller.subscribe_depth("AAPL").await.expect("held");
        tokio::time::sleep(Duration::from_millis(3_750)).await;
        let book_calls = fake.book_calls.lock().expect("calls").clone();
        assert_eq!(
            book_calls[3..],
            vec![vec!["AAPL".to_string(), "SPY".to_string()]; 4],
            "the three checks, then one call at 0, 1, 2 and 3 s"
        );
        let mut stamps = Vec::new();
        while let Ok(book) = spy.try_recv() {
            assert_eq!(book["symbol"], "SPY", "{book}");
            assert_eq!(book["bids"][0]["quantity"], 300, "{book}");
            stamps.push(book["updated_at"].as_str().expect("a stamp").to_string());
        }
        assert_eq!(
            stamps,
            ["2026-09-15T14:00:02Z", "2026-09-15T14:00:03Z"],
            "4 polls, 2 moves"
        );
        assert_eq!(poller.listened().booked, ["AAPL", "SPY"]);
        let _s1 = poller.subscribe_depth("S1").await.expect("held");
        let _s2 = poller.subscribe_depth("S2").await.expect("held");
        assert!(matches!(
            poller.subscribe_depth("S3").await,
            Err(BrokerageError::Provider(_))
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn the_poll_ends_with_its_last_listener() {
        let (poller, fake) = poller(|_| Ok(Vec::new()), true);
        let bars = poller
            .subscribe_bars(&it("equity:AAPL"), Timeframe::OneMinute, None)
            .await
            .expect("held");
        tokio::time::sleep(Duration::from_millis(1_500)).await;
        drop(bars);
        tokio::time::sleep(Duration::from_secs(3)).await;
        let asked = calls(&fake).len();
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert_eq!(calls(&fake).len(), asked);
        assert!(!poller.held().polling);
    }

    /// `(symbol, [o, h, l, c], volume, closed)` per event.
    fn ohlc(events: &[(String, BarEvent)]) -> Vec<(String, i64, [f64; 4], f64, bool)> {
        events
            .iter()
            .map(|(symbol, event)| match event {
                BarEvent::Live(snap) => {
                    let bar = snap.bar;
                    assert_eq!(&snap.symbol, symbol);
                    (
                        symbol.clone(),
                        bar.time,
                        [bar.open, bar.high, bar.low, bar.close].map(px::to_f64),
                        px::to_f64(bar.volume),
                        snap.is_closed,
                    )
                }
                other => panic!("{other:?}"),
            })
            .collect()
    }

    #[test]
    fn an_index_minute_folds_its_quote_values_and_closes_a_second_past_its_end() {
        let mut state = PollState::default();
        state.track(&["$SPX".to_string()]);
        let ids = BTreeMap::from([(SPX_ID.to_string(), "$SPX".to_string())]);
        let mut step = |rows: &[(i64, f64)], now| {
            let rows: Vec<Value> = rows
                .iter()
                .map(|(ts, value)| {
                    serde_json::json!({"instrument_id": SPX_ID, "value": value, "ts_utc": ts})
                })
                .collect();
            ohlc(&index_step(&mut state, &rows, &ids, now))
        };
        let spx = "$SPX".to_string();
        assert_eq!(
            step(&[(T + 5, 100.0)], at(5_500)),
            [(spx.clone(), T, [100.0; 4], 0.0, false)]
        );
        assert_eq!(
            step(&[(T + 10, 101.0)], at(10_500)),
            [(spx.clone(), T, [100.0, 101.0, 100.0, 101.0], 0.0, false)]
        );
        assert_eq!(step(&[(T + 10, 101.0)], at(11_000)), [], "the same row");
        assert_eq!(
            step(&[(T + 20, 99.5)], at(20_500)),
            [(spx.clone(), T, [100.0, 101.0, 99.5, 99.5], 0.0, false)]
        );
        assert_eq!(
            step(&[(T + 60, 99.7)], at(61_000)),
            [
                (spx.clone(), T, [100.0, 101.0, 99.5, 99.5], 0.0, true),
                (spx.clone(), T + 60, [99.7; 4], 0.0, false)
            ]
        );
        assert_eq!(
            step(&[(T + 30, 98.0)], at(61_500)),
            [],
            "a closed minute is never reopened"
        );
        assert_eq!(
            step(&[(T - 600, 98.0)], at(62_000)),
            [],
            "a stale stamp opens no minute"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn an_index_alone_resolves_once_and_costs_one_index_call_a_tick() {
        let (poller, fake) = poller(|_| Ok(Vec::new()), true);
        assert!(matches!(
            poller
                .subscribe_bars(&it("index:$ZZR"), Timeframe::OneMinute, None)
                .await,
            Err(BrokerageError::NotFound(_))
        ));
        let mut spx = poller
            .subscribe_bars(&it("index:$SPX"), Timeframe::OneMinute, None)
            .await
            .expect("held");
        let _again = poller
            .subscribe_bars(&it("index:$SPX"), Timeframe::OneMinute, None)
            .await
            .expect("held");
        tokio::time::sleep(Duration::from_millis(1_750)).await;
        assert_eq!(*fake.resolved.lock().expect("resolved"), ["$ZZR", "$SPX"]);
        assert_eq!(index_calls(&fake), vec![vec![SPX_ID.to_string()]; 4]);
        assert!(calls(&fake).is_empty() && quote_calls(&fake).is_empty());
        let BarEvent::Live(snap) = spx.try_recv().expect("a forming bar") else {
            panic!("a live bar");
        };
        assert_eq!(snap.symbol, "$SPX");
        assert_eq!(snap.bar.close, rust_decimal::Decimal::from(5000));
    }

    #[tokio::test(start_paused = true)]
    async fn an_index_beside_equities_is_asked_every_other_tick() {
        let (poller, fake) = poller(|_| Ok(Vec::new()), true);
        let _aapl = poller
            .subscribe_bars(&it("equity:AAPL"), Timeframe::OneMinute, None)
            .await
            .expect("held");
        let _spx = poller
            .subscribe_bars(&it("index:$SPX"), Timeframe::OneMinute, None)
            .await
            .expect("held");
        tokio::time::sleep(Duration::from_millis(1_750)).await;
        assert_eq!(calls(&fake), vec![vec!["AAPL".to_string()]; 4]);
        assert_eq!(index_calls(&fake).len(), 2, "at 0 and 1 s");
    }

    #[tokio::test(start_paused = true)]
    async fn an_index_is_not_asked_outside_the_regular_session() {
        let (poller, fake) = sessions(
            |_| Ok(Vec::new()),
            |_| Vec::new(),
            Some(Bounds::Extended),
            false,
        );
        let _aapl = poller
            .subscribe_bars(&it("equity:AAPL"), Timeframe::OneMinute, None)
            .await
            .expect("held");
        let _spx = poller
            .subscribe_bars(&it("index:$SPX"), Timeframe::OneMinute, None)
            .await
            .expect("held");
        tokio::time::sleep(Duration::from_millis(1_750)).await;
        assert_eq!(calls(&fake).len(), 4);
        assert!(index_calls(&fake).is_empty());
    }

    /// A decoded `get_option_historicals` row of `OPTION_ID` (`mcp::market`):
    /// no volume, as the venue states none.
    fn option_row(time: i64, close: f64, interpolated: bool) -> Value {
        serde_json::json!({
            "instrument_id": OPTION_ID, "ts_utc": time, "open": 1.2, "high": 1.4,
            "low": 1.1, "close": close, "volume": null, "interpolated": interpolated,
        })
    }

    #[test]
    fn an_option_minute_updates_in_place_then_closes_a_second_past_its_end() {
        let mut state = PollState::default();
        state.track(&[OPTION.to_string()]);
        let ids = BTreeMap::from([(OPTION_ID.to_string(), OPTION.to_string())]);
        let mut step = |rows: &[Value], now| ohlc(&option_step(&mut state, rows, &ids, now));
        let held = OPTION.to_string();
        assert_eq!(
            step(&[option_row(T, 1.3, false)], at(10_000)),
            [(held.clone(), T, [1.2, 1.4, 1.1, 1.3], 0.0, false)]
        );
        assert_eq!(
            step(&[option_row(T, 1.3, false)], at(10_500)),
            [],
            "the same row, no frame"
        );
        assert_eq!(
            step(&[option_row(T, 1.35, false)], at(30_000)),
            [(held.clone(), T, [1.2, 1.4, 1.1, 1.35], 0.0, false)],
            "the forming minute updated in place"
        );
        assert_eq!(
            step(&[option_row(T + 60, 1.2, true)], at(60_500)),
            [],
            "an interpolated row opens no minute"
        );
        assert_eq!(
            step(&[], at(61_000)),
            [(held.clone(), T, [1.2, 1.4, 1.1, 1.35], 0.0, true)],
            "closed at end + 1 s though the poll answered no row"
        );
        assert_eq!(
            step(&[option_row(T, 9.0, false)], at(62_000)),
            [],
            "a closed minute is never reopened"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn an_option_resolves_once_and_costs_one_bars_call_every_other_tick() {
        let (poller, fake) = poller(|_| Ok(Vec::new()), true);
        *fake.option_bar_rows.lock().expect("rows") = vec![option_row(
            taji_plugin::clock::now().as_second() / 60 * 60,
            1.3,
            false,
        )];
        assert!(matches!(
            poller
                .subscribe_bars(&it("option:ZZB260116C00012500"), Timeframe::OneMinute, None)
                .await,
            Err(BrokerageError::NotFound(_))
        ));
        let mut bars = poller
            .subscribe_bars(&it(&format!("option:{OPTION}")), Timeframe::OneMinute, None)
            .await
            .expect("held");
        let _again = poller
            .subscribe_bars(&it(&format!("option:{OPTION}")), Timeframe::OneMinute, None)
            .await
            .expect("held");
        tokio::time::sleep(Duration::from_millis(1_750)).await;
        assert_eq!(
            *fake.resolved_options.lock().expect("resolved"),
            ["ZZB260116C00012500", OPTION]
        );
        assert_eq!(
            *fake.option_bar_calls.lock().expect("calls"),
            vec![vec![OPTION_ID.to_string()]; 2],
            "the odd ticks, at 0.5 and 1.5 s"
        );
        assert!(calls(&fake).is_empty() && quote_calls(&fake).is_empty());
        let BarEvent::Live(snap) = bars.try_recv().expect("a forming bar") else {
            panic!("a live bar");
        };
        assert_eq!((snap.symbol.as_str(), snap.is_closed), (OPTION, false));
        assert_eq!(snap.bar.volume, rust_decimal::Decimal::ZERO);
    }

    /// Outside the regular session the poll asks no contract, and that ends no
    /// stream.
    #[tokio::test(start_paused = true)]
    async fn an_option_is_not_asked_outside_the_regular_session() {
        let (poller, fake) = sessions(
            |_| Ok(Vec::new()),
            |_| Vec::new(),
            Some(Bounds::Extended),
            false,
        );
        let mut bars = poller
            .subscribe_bars(&it(&format!("option:{OPTION}")), Timeframe::OneMinute, None)
            .await
            .expect("held");
        let _quotes = poller.subscribe_option_quotes(OPTION).await.expect("held");
        tokio::time::sleep(Duration::from_secs(5)).await;
        assert!(fake.option_bar_calls.lock().expect("calls").is_empty());
        assert!(fake.option_quote_calls.lock().expect("calls").is_empty());
        assert!(matches!(
            bars.try_recv(),
            Err(broadcast::error::TryRecvError::Empty)
        ));
    }

    fn option_quote_row(updated_at: i64, bid: f64) -> Value {
        serde_json::json!({
            "instrument_id": OPTION_ID, "symbol": "ZZA", "bid": bid, "bid_size": 12,
            "ask": 1.3, "ask_size": 10, "ts_utc": updated_at,
        })
    }

    /// One batched call on an odd tick for every contract; a row is sent when
    /// its stamp or a side moved.
    #[tokio::test(start_paused = true)]
    async fn an_option_quote_pair_is_sent_when_its_stamp_moves() {
        let (poller, fake) = poller(|_| Ok(Vec::new()), true);
        assert!(matches!(
            poller.subscribe_option_quotes("ZZB260116C00012500").await,
            Err(BrokerageError::NotFound(_))
        ));
        let mut quotes = poller
            .subscribe_option_quotes("zza260116c00012500")
            .await
            .expect("held");
        *fake.option_quote_rows.lock().expect("rows") = vec![option_quote_row(T, 1.2)];
        tokio::time::sleep(Duration::from_millis(1_250)).await;
        *fake.option_quote_rows.lock().expect("rows") = vec![option_quote_row(T + 1, 1.25)];
        tokio::time::sleep(Duration::from_millis(1_000)).await;
        assert_eq!(
            *fake.option_quote_calls.lock().expect("calls"),
            vec![vec![OPTION_ID.to_string()]; 2],
            "the odd ticks, at 0.5 and 1.5 s"
        );
        let mut seen = Vec::new();
        while let Ok(row) = quotes.try_recv() {
            seen.push((
                row["ts_utc"].as_i64().expect("a stamp"),
                row["bid"].as_f64(),
            ));
        }
        assert_eq!(seen, [(T, Some(1.2)), (T + 1, Some(1.25))]);
    }

    /// Twenty held quote contracts and a live chain's 30 share each option call's 20 ids: every contract, held or
    /// chain, asked once within a pass of 3 calls, then the pass starts over; a row reaches its contract's receiver
    /// alone.
    #[tokio::test(start_paused = true)]
    async fn a_live_chain_shares_the_option_calls_with_the_held_quotes() {
        let (poller, fake) = poller(|_| Ok(Vec::new()), true);
        let mut held = Vec::new();
        for i in 0..MAX_SYMBOLS_PER_QUOTE {
            let occ = format!("ZZA260116P{:05}000", 100 + i);
            held.push(poller.subscribe_option_quotes(&occ).await.expect("held"));
        }
        let chain: Vec<(String, String)> = (0..30)
            .map(|i| {
                (
                    format!("ZZA260116C{:05}000", 100 + i),
                    format!("chain-{i:02}"),
                )
            })
            .collect();
        let mut rows = poller.subscribe_chain(&chain);
        let mut row = option_quote_row(T, 1.2);
        row["instrument_id"] = "chain-03".into();
        answer_options(&fake, vec![row]);
        tokio::time::sleep(Duration::from_millis(3_750)).await;
        let calls = option_quote_calls(&fake);
        assert_eq!(calls.len(), 4, "the odd ticks, 0.5 to 3.5 s");
        assert!(calls.iter().all(|call| call.len() <= MAX_SYMBOLS_PER_QUOTE));
        let pass: Vec<&String> = calls[..3].iter().flatten().collect();
        let every: BTreeSet<String> = (0..MAX_SYMBOLS_PER_QUOTE)
            .map(|i| format!("id-ZZA260116P{:05}000", 100 + i))
            .chain(chain.iter().map(|(_, id)| id.clone()))
            .collect();
        assert_eq!(pass.len(), every.len(), "each once a pass");
        assert_eq!(
            pass.into_iter().cloned().collect::<BTreeSet<_>>(),
            every,
            "every contract within a pass"
        );
        assert_eq!(calls[3], calls[0], "the next pass starts over");
        assert!(rows[3].try_recv().is_ok());
        assert!(rows[4].try_recv().is_err());
    }

    /// The index's rows are its quote consumer's with no bar consumer held,
    /// and a bar consumer beside it folds the same rows.
    #[tokio::test(start_paused = true)]
    async fn an_index_quote_pair_is_sent_off_the_rows_its_bar_folds() {
        let (poller, fake) = poller(|_| Ok(Vec::new()), true);
        assert!(matches!(
            poller.subscribe_index_quotes("$ZZR").await,
            Err(BrokerageError::NotFound(_))
        ));
        let mut quotes = poller.subscribe_index_quotes("$SPX").await.expect("held");
        tokio::time::sleep(Duration::from_millis(250)).await;
        let row = quotes.try_recv().expect("a quote row");
        assert_eq!(
            (row["instrument_id"].as_str(), row["value"].as_f64()),
            (Some(SPX_ID), Some(5000.0))
        );
        assert_eq!(index_calls(&fake), vec![vec![SPX_ID.to_string()]]);
        let mut bars = poller
            .subscribe_bars(&it("index:$SPX"), Timeframe::OneMinute, None)
            .await
            .expect("held");
        tokio::time::sleep(Duration::from_millis(1_250)).await;
        assert!(bars.try_recv().is_ok(), "the bar folds the same rows");
        assert_eq!(
            *fake.resolved.lock().expect("resolved"),
            ["$ZZR", "$SPX", "$SPX"]
        );
    }
}
