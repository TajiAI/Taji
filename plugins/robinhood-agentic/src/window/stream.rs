//! The window's live bars as a [`LiveStream`], and its quotes and prints: the [`super::run`] task's rows, fanned out
//! to the hub's consumers.
//!
//! The stream holds one bars symbol at a time, the one the window's chart is steered to ([`WindowStream::wanted_bars`]).
//! A row is the whole bar, so each row goes out forming and a minute's last row goes out closed by the next minute's
//! first. Nothing replays across a lapse: a minute missed is another provider's history to fill.
//!
//! Its tick holds ([`WindowStream::hold_ticks`]) are an equity's, an index's or a pair's `Quote`, `Trade` and
//! `TradeETH` rows, which the page receives for the rows Taji's watchlists draw, and a dated future's, which it
//! receives for the chart's front contract. A print goes out once and in order: one no newer than the last sent, or
//! the same, as a reconnect's snapshot resends, is dropped. A quote carries the newest `Trade` row's day volume. A
//! row's quotes go out only for the symbols the window serves ([`WindowStream::serve`]), which the poll's rotation
//! leaves out; a future's always, as no poll quotes it. A lapse serves none, so every row's quote hold is the poll's
//! again, and ends each trades hold and future quote hold, which have no other upstream here.
//!
//! Its depth holds ([`WindowStream::hold_depth`]) are an equity's `NTV`, a future's `GLBX` and a pair's `AGGREGATE`
//! book off the chart's `Order` rows, each folded a frame at a time ([`book::Book`]) and sent whole to the holds of
//! its symbol alone; a continuous holds its front contract's book. A lapse ends them. An equity's book is served
//! while the page subscribes its `Order` rows ([`WindowStream::serve_books`]), the poll's otherwise.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, Weak};

use rust_decimal::Decimal;
use serde_json::Value;
use taji_plugin::vendor::brokerage::data_request::{continuous_rank, future_root, is_dated_future};
use taji_plugin::vendor::brokerage::reference::depth;
use taji_plugin::vendor::brokerage::traits::LiveStream;
use taji_plugin::vendor::brokerage::{
    BarEvent, BrokerageError, DataProduct, Instrument, InstrumentClass, OptionRight, StreamStatus,
    Subject,
};
use taji_plugin::vendor::types::{BarSnapshot, OHLCV, Timeframe};
use taji_plugin::vendor::{TickEvent, ticks};
use tokio::sync::{broadcast, mpsc};

use super::dxlink::{self, Book, OrderRow, Print, book};
use super::refusals::{Cause, Refusals};
use crate::mcp::poll::RhPoller;

/// Events one fan-out buffers per consumer.
const DEPTH: usize = 1024;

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
    /// Whether its item is [`windowed`], so it holds the chart.
    windowed: bool,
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
        self.source == source
            && (self.spelled == symbol
                || self.front
                    && (symbol.strip_prefix('/'))
                        .filter(|dated| is_dated_future(dated))
                        .and_then(future_root)
                        .is_some_and(|root| self.spelled.strip_prefix('/') == Some(root)))
    }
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

/// The window task's end of the stream: where a new symbol wakes it, why the window is down while it is, and where
/// the chart's held symbol is refused to others.
pub(crate) struct WindowEnd {
    pub orders: mpsc::UnboundedSender<Control>,
    pub down: Arc<Mutex<Option<String>>>,
    pub refusals: &'static Refusals,
}

struct Inner {
    end: WindowEnd,
    /// Each held bars symbol, as the window's tap spells it.
    subs: Mutex<HashMap<String, Held>>,
    /// The windowed symbol last told to the refusals.
    charted: Mutex<Option<String>>,
    status: broadcast::Sender<StreamStatus>,
    /// Each tick hold, by its item's key.
    ticks: Mutex<HashMap<String, Ticked>>,
    /// The symbols, as the page spells them, whose quotes the window serves.
    serving: Mutex<BTreeSet<String>>,
    /// The poll whose rotation leaves out what the window serves.
    poll: Mutex<Weak<RhPoller>>,
    /// Each depth hold, by its item's key.
    depth: Mutex<HashMap<String, Deep>>,
    /// Each book the page receives, by its symbol as the page spells it and its source.
    books: Mutex<HashMap<(String, String), book::Book>>,
    /// The symbols, as the page spells them, whose `Order` rows the page subscribes.
    ordered: Mutex<BTreeSet<String>>,
}

/// The window's live bars.
pub(crate) struct WindowStream(Inner);

pub(crate) fn locked<T>(lock: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    lock.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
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
            charted: Mutex::default(),
            status: broadcast::channel(16).0,
            ticks: Mutex::default(),
            serving: Mutex::default(),
            poll: Mutex::default(),
            depth: Mutex::default(),
            books: Mutex::default(),
            ordered: Mutex::default(),
        })
    }

    /// `poll` is the one whose rotation leaves out the symbols the window serves.
    pub(crate) fn rotates(&self, poll: &Arc<RhPoller>) {
        *locked(&self.0.poll) = Arc::downgrade(poll);
    }

    /// The symbols, as the page spells them, whose `Quote` rows the page receives now: their quote holds take the
    /// window's rows and the poll's rotation asks none of them; every other is the poll's again.
    pub(crate) fn serve(&self, spelled: BTreeSet<String>) {
        if let Some(poll) = locked(&self.0.poll).upgrade() {
            poll.serving(spelled.iter().map(|s| polled(s)).collect());
        }
        *locked(&self.0.serving) = spelled;
    }

    /// Whether the window serves `item`'s quotes.
    pub(crate) fn serves(&self, item: &Subject) -> bool {
        spell_row(item).is_ok_and(|spelled| locked(&self.0.serving).contains(&spelled))
    }

    /// The symbols, as the page spells them, whose `Order` rows the page subscribes now: an equity's book is the
    /// window's while it is among them, the poll's otherwise.
    pub(crate) fn serve_books(&self, spelled: BTreeSet<String>) {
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

    /// The page's `Quote`, `Trade` and `TradeETH` rows to their holds: a print to its trades and quotes consumers
    /// once ([`Ticked::print`]), the book re-sent when the print moved the day volume; a book to its quotes
    /// consumers. A row's quotes only while the window serves the symbol.
    pub(crate) fn deliver_ticks(&self, rows: Vec<Value>) {
        let serving = locked(&self.0.serving).clone();
        let mut held = locked(&self.0.ticks);
        for row in rows {
            let (book, print) = (dxlink::quote(&row), dxlink::print(&row));
            let Some(symbol) = book.map(|(s, _)| s).or(print.map(|(s, _)| s)) else {
                continue;
            };
            for ticked in held.values_mut().filter(|t| t.spelled == symbol) {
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

    /// One frame's `Order` rows folded into each book of a [`SOURCES`] source, held or not, as a quiet book sends
    /// no rows a later hold could wait on; a book the frame changed goes out whole to its holds.
    pub(crate) fn deliver_book(&self, rows: &[Value]) {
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
            let Some(levels) = book.frame(&orders) else {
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

    /// The one bars symbol held, which the window's chart should show.
    pub(crate) fn wanted_bars(&self) -> Option<String> {
        locked(&self.0.subs).keys().next().cloned()
    }

    /// The trades holds of `spelled`, as the page spells them, end: each consumer's one `Lapsed`, the others held on.
    pub(crate) fn lapse_trades(&self, spelled: &BTreeSet<String>) {
        for ticked in (locked(&self.0.ticks).values_mut()).filter(|t| spelled.contains(&t.spelled))
        {
            ticked.trades = broadcast::channel(DEPTH).0;
        }
    }

    /// The window's live 1m `Candle` rows to their bars consumers: a row as its forming bar unless older than the
    /// newest sent, a newer minute's first after the last row held closed.
    pub(crate) fn deliver(&self, rows: Vec<Value>) {
        let mut subs = locked(&self.0.subs);
        for row in rows {
            let Some((symbol, Some(bar))) = dxlink::candle(&row) else {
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
        let _ = self.0.status.send(StreamStatus::Connected);
    }

    /// The symbols no consumer holds let go: a consumer leaves by dropping its receiver, which tells the stream
    /// nothing.
    pub(crate) fn sweep(&self) {
        let mut subs = locked(&self.0.subs);
        subs.retain(|_, held| held.tx.receiver_count() > 0);
        self.chart(&subs);
        drop(subs);
        locked(&self.0.ticks).retain(|_, t| t.held());
        locked(&self.0.depth).retain(|_, d| d.tx.receiver_count() > 0);
    }

    /// Every bars subscription, trades hold, future quote hold and depth hold drops and no row's quote or book is
    /// served, but the stream is not ended: a closed window comes back, and a later subscription opens.
    pub(crate) fn lapse(&self) {
        let mut subs = locked(&self.0.subs);
        subs.clear();
        self.chart(&subs);
        drop(subs);
        self.serve(BTreeSet::new());
        self.serve_books(BTreeSet::new());
        for ticked in locked(&self.0.ticks).values_mut() {
            ticked.trades = broadcast::channel(DEPTH).0;
            if ticked.class == InstrumentClass::Future {
                ticked.quotes = broadcast::channel(DEPTH).0;
            }
        }
        locked(&self.0.depth).clear();
        locked(&self.0.books).clear();
        let _ = self.0.status.send(StreamStatus::Disconnected);
    }

    /// `subs`' windowed symbol as the chart's, which refuses every other; told only of a change.
    fn chart(&self, subs: &HashMap<String, Held>) {
        let now = (subs.iter()).find_map(|(symbol, held)| held.windowed.then(|| symbol.clone()));
        let mut charted = locked(&self.0.charted);
        if *charted == now {
            return;
        }
        self.0.end.refusals.chart(
            now.iter()
                .map(|symbol| (DataProduct::Bars, symbol.clone(), Cause::Held))
                .collect(),
        );
        *charted = now;
    }

    /// `symbol`'s receiver, its fan-out new unless held, and the window woken for a new one. Under the lock, so a
    /// sweep never takes a fan-out before its consumer holds it.
    fn attach(
        &self,
        symbol: String,
        item: &Subject,
    ) -> Result<broadcast::Receiver<BarEvent>, BrokerageError> {
        let mut subs = locked(&self.0.subs);
        // A symbol no consumer holds is not the window's one symbol: let it go first, as a sweep would.
        subs.retain(|held, h| *held == symbol || h.tx.receiver_count() > 0);
        self.chart(&subs);
        if subs.keys().any(|held| *held != symbol) {
            return Err(BrokerageError::Provider(
                "Robinhood's window streams one symbol at a time".into(),
            ));
        }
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
            windowed: windowed(item),
        };
        subs.insert(symbol, held);
        self.chart(&subs);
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
        } else if timeframe == Timeframe::OneMinute {
            spell(item).and_then(|symbol| self.attach(symbol, item))
        } else {
            Err(BrokerageError::Provider(format!(
                "Robinhood's window streams 1m bars only, not {timeframe}"
            )))
        };
        Box::pin(async move { attached })
    }

    fn unsubscribe(&self, item: &Subject, _timeframe: Timeframe) -> BoxFut<'_, ()> {
        if let Ok(symbol) = spell(item) {
            let mut subs = locked(&self.0.subs);
            subs.remove(&symbol);
            self.chart(&subs);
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
