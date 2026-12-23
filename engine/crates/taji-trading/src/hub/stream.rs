//! [`Hub::stream`], the one way to attach to live data. Each symbol's upstream
//! is ONE per `(provider, product, symbol[, timeframe, words])`, refcounted and
//! fanned out over one `broadcast`; a consumer holds a [`Feed`] of [`Update`]s
//! over one hold per symbol. Bars ride the relays in `hub.rs`; every other
//! product rides a source's tick task here: a quote as a [`QuoteTick`], a
//! print as a [`TradeTick`], any other product's frame as an Arrow batch on
//! the schema its get answers ([`schema`]), mapped by the source's own
//! mapper; none is stored.
//!
//! A `session` word filters at the consumer's hold, never a second upstream:
//! a quote or print is kept when its `ts_event` (else `ts_init`) falls in the
//! session on its class's calendar, a bar when its open does.
//!
//! The tick upstream map holds only a WEAK sender: the source's task holds the
//! one strong one, so its end closes the channel and every consumer reads
//! `Lapsed` without a watcher of its own.
//!
//! A source's `PlanRefused`, a tick task's or a bars relay's refused
//! subscribe, moves each consumer, not the upstream: its hold learns the
//! refusal and re-opens its own ask and policy on the next provider routing
//! allows ([`Hub::reroute`]), joining whichever consumer opened it first.
//!
//! A source sends `Shut` at each edge into hours it does not publish in; each
//! hold also asks the source at its open ([`Hub::shut`]), since a joiner
//! missed the edge. A hold hands one `Shut` until a row resumes it.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use arrow::datatypes::SchemaRef;
use rust_decimal::Decimal;
use taji_brokerage::side::Tape;
use taji_brokerage::{
    DataProduct, EquitySession, InstrumentClass, Missing, OptionRight, Policy, ProviderId,
    QuoteTick, ReadError, StreamAsk, Subject, TradeTick, Update,
};
use taji_types::Timeframe;
use tokio::sync::broadcast;

use super::{Bars, FeedEvent, Hub, store};
use crate::error::TradingError;

mod book;
mod composite;
mod held;
mod spread;

pub use spread::Composed;
pub(crate) use spread::composed;
#[cfg(test)]
pub(super) use taji_plugin::vendor::ticks::quote_tick;
pub(super) use taji_plugin::vendor::ticks::{batched, whole_quote, whole_trade};
pub(crate) use taji_plugin::vendor::{Native, TickAsk};
pub use taji_plugin::vendor::{TickEvent, TickRx, TickTx, WeakTickTx, tick_channel};

/// Rows one upstream keeps for its consumers. A stream is best effort and
/// latest first: the oldest row is overwritten, and a consumer more than this
/// behind resumes at the oldest kept row, told the prints it lost.
const TICK_DEPTH: usize = 128;

/// The live read `source` orders `ask` at [`super::products::Span::Live`]:
/// its typed words by name.
fn read(ask: &TickAsk) -> taji_brokerage::Get {
    let words = [
        ("from", ask.from.is_some()),
        ("expiry", ask.expiry.is_some()),
        ("right", ask.right.is_some()),
        ("strike_min", ask.strike_min.is_some()),
        ("strike_max", ask.strike_max.is_some()),
    ]
    .into_iter()
    .filter(|&(_, asked)| asked)
    .map(|(word, _)| (word.to_string(), String::new()))
    .collect();
    taji_brokerage::Get {
        words,
        ..taji_brokerage::Get::new(
            ask.product,
            vec![ask.asked.clone()],
            chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now()).timestamp(),
        )
    }
}

/// The words a stream reads: `DataProduct::takes`'s chain filter, plus a
/// replay's `from` on any streamed product, a live chain's strike bounds,
/// which no span read takes, and a plugin product's own words.
fn streams_word(product: DataProduct, word: &str) -> bool {
    match word {
        "from" => product != DataProduct::Bars,
        "strike_min" | "strike_max" => product == DataProduct::Chains,
        "expiry" | "right" => product.takes().contains(&word),
        _ => own_words(product).contains(&word),
    }
}

/// A plugin product's declared words, which its source types as a get's;
/// none for a platform product.
fn own_words(product: DataProduct) -> &'static [&'static str] {
    product.own().map_or(&[], |own| own.words)
}

/// `ask` checked, and its words typed onto a [`TickAsk`] of its first item.
fn checked(ask: &StreamAsk) -> Result<TickAsk, ReadError> {
    let bad = |reason: String| ReadError::BadAsk { reason };
    let Some(first) = ask.symbols.first() else {
        return Err(bad("a stream takes symbols".into()));
    };
    if ask.since_utc.is_some() {
        return Err(bad(
            "since_utc is not built yet: read the span, then stream".into(),
        ));
    }
    match (ask.product, ask.timeframe) {
        (DataProduct::Bars, None) => return Err(bad("bars take a timeframe".into())),
        (DataProduct::Bars, _) | (_, None) => {}
        (product, Some(_)) => {
            return Err(bad(format!("{} take no timeframe", product.wire())));
        }
    }
    if let (Some(session), Some(timeframe)) = (ask.session, ask.timeframe) {
        for item in &ask.symbols {
            let Some(class) = item.class() else { continue };
            if let Some(reason) =
                super::products::item_session_refusal(session, item, class, timeframe)
            {
                return Err(bad(reason));
            }
        }
    }
    if let Some(word) = ask.words.keys().find(|w| !streams_word(ask.product, w)) {
        return Err(bad(format!(
            "a {} stream does not take {word}",
            ask.product.wire()
        )));
    }
    let word = |name: &str| ask.words.get(name).map(String::as_str);
    let typed = |name: &str| bad(format!("{name}: {}", word(name).unwrap_or_default()));
    let strike = |name: &str| {
        word(name)
            .map(|raw| {
                raw.parse::<Decimal>()
                    .ok()
                    .filter(|s| *s > Decimal::ZERO)
                    .ok_or_else(|| typed(name))
            })
            .transpose()
    };
    Ok(TickAsk {
        class: first.class().unwrap_or(InstrumentClass::Equity),
        product: ask.product,
        asked: first.clone(),
        from: word("from")
            .map(|raw| raw.parse().map_err(|_| typed("from")))
            .transpose()?,
        expiry: word("expiry")
            .map(|raw| raw.parse().map_err(|_| typed("expiry")))
            .transpose()?,
        right: word("right")
            .map(|raw| match raw {
                "call" => Ok(OptionRight::Call),
                "put" => Ok(OptionRight::Put),
                _ => Err(typed("right")),
            })
            .transpose()?,
        strike_min: strike("strike_min")?,
        strike_max: strike("strike_max")?,
        words: (ask.words.iter())
            .filter(|(name, _)| own_words(ask.product).contains(&name.as_str()))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect(),
        session: ask.session_for(first.class().unwrap_or(InstrumentClass::Equity)),
    })
}

/// Whether a quote or print of `item` at `ts_event`, else `ts_init` (ns), is
/// in `session`: an equity's closes inclusive ([`super::in_equity_session`]),
/// another class's is its [`super::chart_session`].
fn in_session(
    (item, class, session): (&Subject, InstrumentClass, EquitySession),
    ts_event: Option<i64>,
    ts_init: i64,
) -> bool {
    let secs = ts_event.unwrap_or(ts_init).div_euclid(1_000_000_000);
    match class {
        InstrumentClass::Equity => super::in_equity_session(session, secs),
        _ => super::chart_session(&item.key(), class, session, secs).is_some(),
    }
}

/// Whether a replay from `from` is inside a source's `window_s` back from
/// `now` (`Facts::replay_s`).
fn replays(window_s: i64, from: i64, now: i64) -> bool {
    (now - window_s..=now).contains(&from)
}

/// A replay window in the largest whole unit that holds it: hours, minutes or seconds.
fn window_words(window_s: i64) -> String {
    match window_s {
        s if s % 3_600 == 0 => format!("{} hours", s / 3_600),
        s if s % 60 == 0 => format!("{} minutes", s / 60),
        s => format!("{s} seconds"),
    }
}

/// What `asked` is streamed as: a chain's its options' class, else its own.
fn class_of(product: DataProduct, asked: &Subject) -> Result<InstrumentClass, ReadError> {
    let class = match product {
        DataProduct::Chains | DataProduct::OptionFlow => taji_brokerage::read::chain_class(asked),
        _ => asked.class(),
    };
    class.ok_or_else(|| ReadError::BadAsk {
        reason: match product {
            DataProduct::Chains => {
                format!("{asked}: a chain's underlying is an equity, an index or a dated future")
            }
            product => format!("{asked}: no {} stream", product.wire()),
        },
    })
}

/// A source's task, aborted as this drops.
struct Aborts(tokio::task::AbortHandle);

impl Drop for Aborts {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// The opened source task's events off `rx` onto `tx`, each quote and print
/// keyed `symbol` and each print a lag lost counted on `tx`, until one that
/// ends it, which is answered.
async fn rekeyed(
    opened: Result<tokio::task::AbortHandle, TradingError>,
    mut rx: TickRx,
    tx: &TickTx,
    symbol: String,
) -> TickEvent {
    let _task = match opened {
        Ok(task) => Aborts(task),
        Err(e) => return TickEvent::Lapsed(e.to_string()),
    };
    loop {
        let event = match rx.recv().await {
            Ok(TickEvent::Quote(mut quote)) => {
                quote.symbol.clone_from(&symbol);
                TickEvent::Quote(quote)
            }
            Ok(TickEvent::Trade(mut trade)) => {
                trade.symbol.clone_from(&symbol);
                TickEvent::Trade(trade)
            }
            Ok(
                end
                @ (TickEvent::Lapsed(_) | TickEvent::Refused { .. } | TickEvent::PlanRefused(_)),
            ) => return end,
            Ok(event) => event,
            Err(broadcast::error::RecvError::Lagged(n)) => {
                tx.lost(n);
                continue;
            }
            Err(broadcast::error::RecvError::Closed) => {
                return TickEvent::Lapsed("the contract's upstream ended".into());
            }
        };
        if tx.send(event).is_err() {
            return TickEvent::Lapsed("no consumer left".into());
        }
    }
}

/// Whether only the newest frame matters: a quote or a book restates the
/// whole of its state; a print, or a chain frame (one strike), does not.
#[must_use]
pub fn conflates(product: DataProduct) -> bool {
    matches!(product, DataProduct::Quotes | DataProduct::Depth)
}

/// The products the wire's `hold` word reads.
#[must_use]
pub fn streamed(product: DataProduct) -> bool {
    conflates(product)
        || matches!(
            product,
            DataProduct::Chains
                | DataProduct::Trades
                | DataProduct::OptionFlow
                | DataProduct::Status
                | DataProduct::Imbalance
        )
}

/// The schema `product`'s streamed frames ride, the one its get answers:
/// `None` for bars and quotes, which have their own.
#[must_use]
pub fn schema(product: DataProduct) -> Option<SchemaRef> {
    match product {
        DataProduct::Trades => Some(taji_brokerage::read::trades_schema()),
        DataProduct::Chains => Some(taji_brokerage::read::chains_schema()),
        product => super::reference::schema(product),
    }
}

/// One live chain line of `provider` as its frame on the chains schema,
/// snapshot at `ts` (UTC seconds), completed ([`taji_brokerage::option_model::complete_live`]),
/// its IV and greeks [`super::options::model_places`]d.
pub(super) fn chain_frame(
    provider: ProviderId,
    mut row: taji_brokerage::chain::ChainRow,
    ts: i64,
) -> Option<TickEvent> {
    let now = jiff::Timestamp::from_second(ts).ok()?;
    taji_brokerage::option_model::complete_live(&mut row, now);
    super::options::model_places(&mut row);
    let meta = taji_brokerage::read::ChainMeta {
        underlying: row.underlying.clone(),
        provider: Some(provider),
        snapshot_dt: ts.saturating_mul(1_000_000),
        spot: None,
        expiries: Vec::new(),
        feed: None,
    };
    batched("chain", taji_brokerage::read::chain_batch(meta, &[row]))
}

/// The ask's words; a strike as its bits, since a float is no key.
type Key = (
    ProviderId,
    InstrumentClass,
    DataProduct,
    String,
    Option<i64>,
    Option<jiff::civil::Date>,
    Option<OptionRight>,
    Option<Decimal>,
    Option<Decimal>,
    std::collections::BTreeMap<String, String>,
);

struct Upstream {
    tx: WeakTickTx,
    guard: std::sync::Weak<Guard>,
    /// A quote upstream's newest quote, kept by a receiver of its own that
    /// ends with the channel: no cache, it dies with the subscription.
    latest: Latest,
    /// A spread's: whether its provider streams it as one instrument.
    native: Option<Native>,
}

type Latest = Arc<Mutex<Option<QuoteTick>>>;

/// An upstream's life, shared by its consumers: the last one's drop aborts it.
struct Guard {
    task: tokio::task::AbortHandle,
    open: Open,
    key: Key,
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.task.abort();
        let mut open = self
            .open
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // A newer upstream may hold the key already.
        if open
            .get(&self.key)
            .is_some_and(|upstream| upstream.guard.strong_count() == 0)
        {
            open.remove(&self.key);
        }
    }
}

type Open = Arc<Mutex<HashMap<Key, Upstream>>>;

/// A source's open, as a test fakes it.
#[cfg(any(test, feature = "test-support"))]
pub(crate) type Opener = Arc<
    dyn Fn(&TickAsk, ProviderId, TickTx) -> Result<tokio::task::AbortHandle, TradingError>
        + Send
        + Sync,
>;

/// Each tick upstream's ask as it opened ([`Hub::serve_ticks_asked`]).
#[cfg(any(test, feature = "test-support"))]
pub type Asked = Arc<Mutex<Vec<TickAsk>>>;

/// The hub's open tick upstreams.
#[derive(Default)]
pub(crate) struct Streams {
    open: Open,
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fake: Mutex<Option<Opener>>,
    /// What every source answers [`Hub::shut`] with. Tests only.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) shut: Mutex<Option<String>>,
    /// Every provider sends its live depth order by order. Tests only.
    #[cfg(test)]
    pub(crate) by_order: std::sync::atomic::AtomicBool,
}

impl Streams {
    /// Each live upstream of `class` and `product`: its provider and symbol.
    pub(super) fn streaming(
        &self,
        class: InstrumentClass,
        product: DataProduct,
    ) -> Vec<(ProviderId, String)> {
        self.open
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .filter(|(key, upstream)| {
                key.1 == class
                    && key.2 == product
                    && upstream.guard.strong_count() > 0
                    && upstream.tx.upgrade().is_some()
            })
            .map(|(key, _)| (key.0, key.3.clone()))
            .collect()
    }

    /// Every upstream of `provider` ended: each consumer reads `Lapsed` in
    /// `why`, and the next ask opens a fresh upstream rather than join one.
    pub(super) fn end(&self, provider: ProviderId, why: &str) {
        // Taken out first: a guard's drop takes this lock.
        let ended: Vec<Upstream> = {
            let mut open = self
                .open
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let keys: Vec<Key> = open
                .keys()
                .filter(|key| key.0 == provider)
                .cloned()
                .collect();
            keys.iter().filter_map(|key| open.remove(key)).collect()
        };
        for upstream in ended {
            if let Some(tx) = upstream.tx.upgrade() {
                let _ = tx.send(TickEvent::Lapsed(why.to_string()));
            }
            if let Some(guard) = upstream.guard.upgrade() {
                guard.task.abort();
            }
        }
    }
}

/// One consumer's hold on a tick upstream, one part of a [`Feed`]. Dropping it
/// detaches; the last detach aborts the upstream.
struct Ticks {
    /// What a plan refusal re-opens on; none for a [`Feed::fed`] hold.
    hub: std::sync::Weak<Hub>,
    ask: TickAsk,
    policy: Policy,
    provider: ProviderId,
    /// `provider`'s delay ([`Feed::delay_s`]).
    delay_s: Option<i64>,
    rx: TickRx,
    /// A terminal update was handed out.
    ended: bool,
    /// A `Shut` was handed out and no row since.
    shut: bool,
    /// The upstream's newest quote where this hold joined one, handed out
    /// first: its source sent it before this hold subscribed.
    joined: Option<QuoteTick>,
    /// The source's answer at this hold's open, handed out after `joined`.
    opened_shut: Option<String>,
    /// A spread's: whether its provider streams it as one instrument.
    native: Option<Native>,
    /// The tick rule's memory over the prints handed out.
    tape: Tape,
    /// A live option flow's tick rule, over the prints handed out.
    flow: super::option_flow::Flow,
    /// A live trades hold's: its item's live quotes, held so
    /// [`Hub::live_quote`] answers for its prints; never read.
    quotes: Option<Feed>,
    _hold: Option<Arc<Guard>>,
}

impl Ticks {
    /// Whether `event` is in this hold's session; every frame not a quote or
    /// print passes.
    fn kept(&self, event: &TickEvent) -> bool {
        // Ticks are the tape: a future's is its whole Globex session.
        let class = self.ask.class;
        let session = self.ask.session.tape(class, Timeframe::OneMinute);
        if !store::cuts(class, session) {
            return true;
        }
        let on = (&self.ask.asked, class, session);
        match event {
            // A one-session class's quote after its close is its closing
            // state, no other session's: only an equity's is cut.
            TickEvent::Quote(q) if class == InstrumentClass::Equity => {
                in_session(on, q.ts_event, q.ts_init)
            }
            TickEvent::Trade(t) => in_session(on, t.ts_event, t.ts_init),
            _ => true,
        }
    }

    /// `event` as its update; `None` where a plan refusal moved this hold.
    fn update(&mut self, event: TickEvent) -> Option<Update> {
        let product = self.ask.product;
        let delayed = match &event {
            TickEvent::Quote(tick) => tick.delayed,
            TickEvent::Trade(tick) => tick.delayed,
            TickEvent::OptionPrint(print) => print.delayed,
            _ => None,
        };
        if self.policy.live_only && delayed == Some(true) {
            let reason = format!(
                "{}: {} sent a delayed tick; {}",
                self.ask.asked,
                self.provider.wire(),
                super::grants::LIVE_ONLY
            );
            return Some(self.end(reason));
        }
        if matches!(
            event,
            TickEvent::Quote(_)
                | TickEvent::Trade(_)
                | TickEvent::OptionPrint(_)
                | TickEvent::Batch(_)
        ) {
            self.shut = false;
        }
        // A quote or a print, the most of them, never clones the item.
        Some(match event {
            TickEvent::Quote(tick) => Update::Quote(tick),
            TickEvent::Trade(mut tick) => {
                let (bid, ask) = self.quote_at(&tick);
                tick.side = self.tape.side(tick.price, tick.aggressor, bid, ask);
                Update::Trade(tick)
            }
            TickEvent::OptionPrint(print) => {
                let row = self.flow.row(print)?;
                let batch = taji_brokerage::reference::option_flow::to_batch(&[row])
                    .inspect_err(|e| log::warn!("option_flow: a live print unframed: {e}"))
                    .ok()?;
                Update::Batch {
                    product,
                    symbol: self.ask.asked.clone(),
                    provider: self.provider,
                    batch,
                }
            }
            TickEvent::Batch(batch) => Update::Batch {
                product,
                symbol: self.ask.asked.clone(),
                provider: self.provider,
                batch,
            },
            TickEvent::PlanRefused(why) => return self.reroute(why),
            TickEvent::Shut(_) if self.shut => return None,
            TickEvent::Shut(reason) => {
                self.shut = true;
                Update::Shut {
                    product,
                    symbol: self.ask.asked.clone(),
                    timeframe: None,
                    provider: self.provider,
                    reason,
                }
            }
            TickEvent::Lapsed(reason) => {
                self.ended = true;
                Update::Lapsed {
                    product,
                    symbol: self.ask.asked.clone(),
                    timeframe: None,
                    reason,
                }
            }
            TickEvent::Refused { status, why } => {
                self.ended = true;
                // The two a source refuses with.
                let error = if status == 404 {
                    ReadError::NotListed {
                        tried: Vec::new(),
                        symbol: self.ask.asked.key(),
                        reason: why,
                    }
                } else {
                    ReadError::BadAsk { reason: why }
                };
                Update::Refused(Missing {
                    product,
                    symbol: self.ask.asked.clone(),
                    timeframe: None,
                    error,
                })
            }
        })
    }

    /// The bid and ask standing at `tick`: its own where it states both, else
    /// the item's live quote: none stamped after it or with another `delayed`.
    fn quote_at(&self, tick: &TradeTick) -> (Option<Decimal>, Option<Decimal>) {
        if tick.bid.is_some() && tick.ask.is_some() {
            return (tick.bid, tick.ask);
        }
        let at = |ts_event: Option<i64>, ts_init| ts_event.unwrap_or(ts_init);
        self.hub
            .upgrade()
            .and_then(|hub| hub.live_quote(&self.ask.asked))
            .filter(|q| {
                at(q.ts_event, q.ts_init) <= at(tick.ts_event, tick.ts_init)
                    && q.delayed == tick.delayed
            })
            .map_or((None, None), |q| (q.bid_price, q.ask_price))
    }

    /// The plan refused this hold's provider in `why`: [`Hub::reroute`].
    fn reroute(&mut self, why: String) -> Option<Update> {
        let Some(hub) = self.hub.upgrade() else {
            self.ended = true;
            return Some(Update::Lapsed {
                product: self.ask.product,
                symbol: self.ask.asked.clone(),
                timeframe: None,
                reason: why,
            });
        };
        let (ask, policy) = (&self.ask, &self.policy);
        let open = || {
            hub.open_ticks(ask, policy).map(|(p, _, hold)| match hold {
                Some(Hold::Ticks(next)) => (p, Some(next)),
                _ => (p, None),
            })
        };
        let (from, class, product) = (self.provider, ask.class, ask.product);
        match hub.reroute(from, class, product, &ask.asked, None, policy, why, open) {
            Ok(next) => {
                self.provider = next.provider;
                self.delay_s = next.delay_s;
                self.rx = next.rx;
                self.shut = false;
                self.joined = next.joined;
                self.opened_shut = next.opened_shut;
                self.native = next.native;
                self.tape = Tape::default();
                self.flow = super::option_flow::Flow::default();
                self.quotes = next.quotes;
                // The old upstream's guard drops here, after the new one holds.
                self._hold = next._hold;
                None
            }
            Err(ended) => {
                self.ended = true;
                Some(*ended)
            }
        }
    }

    /// `Lapsed` in `reason`, this hold detached from its upstream: nothing
    /// after it is heard.
    fn end(&mut self, reason: String) -> Update {
        self.ended = true;
        self._hold = None;
        self.rx = tick_channel(1).1;
        Update::Lapsed {
            product: self.ask.product,
            symbol: self.ask.asked.clone(),
            timeframe: None,
            reason,
        }
    }

    /// `Lapsed` for a channel that closed with no terminal update, once.
    fn closed(&mut self) -> Option<Update> {
        (!self.ended).then(|| {
            self.ended = true;
            Update::Lapsed {
                product: self.ask.product,
                symbol: self.ask.asked.clone(),
                timeframe: None,
                reason: "the upstream ended".into(),
            }
        })
    }

    /// `n` prints this hold fell behind by, dropped by the broadcast: the
    /// tapes start anew.
    fn lost(&mut self, n: u64) -> Update {
        self.tape = Tape::default();
        self.flow = super::option_flow::Flow::default();
        Update::Lost {
            product: self.ask.product,
            symbol: self.ask.asked.clone(),
            n,
        }
    }

    /// The next update; `None` once the upstream closed and said so.
    async fn recv(&mut self) -> Option<Update> {
        while let Some(opened) = self.opened() {
            if let Some(update) = opened {
                return Some(update);
            }
        }
        loop {
            match self.rx.recv().await {
                Ok(event) if !self.kept(&event) => {}
                Ok(event) => {
                    if let Some(update) = self.update(event) {
                        return Some(update);
                    }
                }
                Err(broadcast::error::RecvError::Lagged(n)) => return Some(self.lost(n)),
                Err(broadcast::error::RecvError::Closed) => return self.closed(),
            }
        }
    }

    /// The joined upstream's quote, then the `Shut` the source answered at
    /// this hold's open, each once; `None` once both are handed out.
    fn opened(&mut self) -> Option<Option<Update>> {
        let event = match self.joined.take() {
            Some(quote) => TickEvent::Quote(quote),
            None => TickEvent::Shut(self.opened_shut.take()?),
        };
        Some(self.kept(&event).then(|| self.update(event)).flatten())
    }

    /// Everything that arrived since the last call onto `out`, in wire order.
    fn drain(&mut self, out: &mut Vec<Update>) {
        while let Some(opened) = self.opened() {
            out.extend(opened);
        }
        loop {
            match self.rx.try_recv() {
                Ok(event) if !self.kept(&event) => {}
                Ok(event) => out.extend(self.update(event)),
                Err(broadcast::error::TryRecvError::Lagged(n)) => out.push(self.lost(n)),
                Err(broadcast::error::TryRecvError::Closed) => {
                    out.extend(self.closed());
                    return;
                }
                Err(broadcast::error::TryRecvError::Empty) => return,
            }
        }
    }
}

/// How [`Hub::stream`] opened a bars hold: what a refusal of its provider re-opens it on, and
/// that provider's delay ([`Feed::delay_s`]).
pub(super) struct Routed {
    class: InstrumentClass,
    session: EquitySession,
    policy: Policy,
    delay_s: Option<i64>,
}

impl Bars {
    /// The plan refused this hold's provider in `why`: [`Hub::reroute`].
    pub(super) fn reroute(&mut self, why: String) -> Option<Update> {
        let (item, timeframe) = (self.wire.item.clone(), self.wire.timeframe);
        let Some(Routed {
            class,
            session,
            policy,
            ..
        }) = self.routed
        else {
            return Some(Update::Lapsed {
                product: DataProduct::Bars,
                symbol: item,
                timeframe: Some(timeframe),
                reason: why,
            });
        };
        let hub = self.hub.clone();
        let open = || {
            hub.open_bars(&item, class, timeframe, session, &policy)
                .map(|(p, _, hold)| match hold {
                    Some(Hold::Bars(next)) => (p, Some(next)),
                    _ => (p, None),
                })
        };
        let (from, bars) = (self.wire.provider, DataProduct::Bars);
        match hub.reroute(
            from,
            class,
            bars,
            &item,
            Some(timeframe),
            &policy,
            why,
            open,
        ) {
            // The refused upstream detaches here, after the new one holds.
            Ok(next) => {
                *self = *next;
                None
            }
            Err(ended) => Some(*ended),
        }
    }
}

enum Hold {
    Bars(Box<Bars>),
    Ticks(Box<Ticks>),
}

impl Hold {
    async fn recv(&mut self) -> Option<Update> {
        match self {
            Self::Bars(bars) => bars.recv().await,
            Self::Ticks(ticks) => ticks.recv().await,
        }
    }

    fn drain(&mut self, out: &mut Vec<Update>) {
        match self {
            Self::Bars(bars) => bars.drain(out),
            Self::Ticks(ticks) => ticks.drain(out),
        }
    }

    /// The provider serving this hold and its delay, as a reroute left them,
    /// where it holds `symbol` (any, `None`); a bars hold [`Hub::stream`] did not open, none.
    fn served(&self, symbol: Option<&Subject>) -> Option<(ProviderId, Option<i64>)> {
        let held = |item: &Subject| symbol.is_none_or(|s| s == item);
        match self {
            Self::Bars(bars) if held(&bars.wire.item) => {
                (bars.routed.as_ref()).map(|routed| (bars.wire.provider, routed.delay_s))
            }
            Self::Ticks(ticks) if held(&ticks.ask.asked) => Some((ticks.provider, ticks.delay_s)),
            _ => None,
        }
    }
}

/// What [`Hub::stream`] answers: one hold per symbol that opened, each
/// detaching as this drops, and first each refused symbol's
/// [`Update::Refused`]. A `dry_run`'s holds nothing.
pub struct Feed {
    provider: ProviderId,
    /// Each opened symbol's provider.
    providers: HashMap<Subject, ProviderId>,
    delay_s: Option<i64>,
    refused: VecDeque<Update>,
    /// Each hold, and whether its upstream ended.
    holds: Vec<(Hold, bool)>,
}

impl std::fmt::Debug for Feed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Feed")
            .field("provider", &self.provider)
            .field("delay_s", &self.delay_s)
            .field("holds", &self.holds.len())
            .finish_non_exhaustive()
    }
}

impl Feed {
    /// `self` and `other` as one stream, `other`'s ticks `delay_s` late: a
    /// test's two symbols, the second delayed.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn beside_late(mut self, mut other: Feed, delay_s: i64) -> Self {
        for (hold, _) in &mut other.holds {
            if let Hold::Ticks(ticks) = hold {
                ticks.delay_s = Some(delay_s);
            }
        }
        self.providers.extend(other.providers);
        self.holds.extend(other.holds);
        self
    }

    /// A tick hold on no hub, fed by the sender it answers: how a plane that
    /// is not a hub (a test's) hands out a feed.
    #[must_use]
    pub fn fed(
        product: DataProduct,
        symbol: &Subject,
        session: EquitySession,
        provider: ProviderId,
    ) -> (TickTx, Self) {
        let (tx, rx) = tick_channel(TICK_DEPTH);
        let ticks = Ticks {
            hub: std::sync::Weak::new(),
            // Never re-opened: there is no hub to open it on.
            ask: TickAsk {
                class: class_of(product, symbol).unwrap_or(InstrumentClass::Equity),
                product,
                asked: symbol.clone(),
                from: None,
                expiry: None,
                right: None,
                strike_min: None,
                strike_max: None,
                words: Default::default(),
                session,
            },
            policy: Policy::default(),
            provider,
            delay_s: None,
            rx,
            ended: false,
            shut: false,
            joined: None,
            opened_shut: None,
            native: None,
            tape: Tape::default(),
            flow: super::option_flow::Flow::default(),
            quotes: None,
            _hold: None,
        };
        (
            tx,
            Self {
                provider,
                providers: HashMap::from([(symbol.clone(), provider)]),
                delay_s: None,
                refused: VecDeque::new(),
                holds: vec![(Hold::Ticks(Box::new(ticks)), false)],
            },
        )
    }

    /// This feed and `other`'s holds as one, as [`Hub::stream`] holds a list.
    #[must_use]
    pub fn and(mut self, other: Feed) -> Self {
        self.holds.extend(other.holds);
        self.providers.extend(other.providers);
        self
    }

    /// `symbol`'s tick hold, else the first one's: what a reroute moves.
    fn ticks(&self, symbol: Option<&Subject>) -> Option<&Ticks> {
        self.holds.iter().find_map(|(hold, _)| match hold {
            Hold::Ticks(ticks) if symbol.is_none_or(|s| *s == ticks.ask.asked) => {
                Some(ticks.as_ref())
            }
            _ => None,
        })
    }

    /// `symbol`'s hold's [`Hold::served`], else the first one's.
    fn served(&self, symbol: Option<&Subject>) -> Option<(ProviderId, Option<i64>)> {
        self.holds.iter().find_map(|(hold, _)| hold.served(symbol))
    }

    /// The provider serving the first symbol opened.
    #[must_use]
    pub fn provider(&self) -> ProviderId {
        self.served(None).map_or(self.provider, |(p, _)| p)
    }

    /// The provider serving `symbol`; `None` for one refused or not asked.
    #[must_use]
    pub fn provider_of(&self, symbol: &Subject) -> Option<ProviderId> {
        (self.served(Some(symbol)).map(|(p, _)| p)).or_else(|| self.providers.get(symbol).copied())
    }

    /// Whether `symbol`, a spread, streams as one instrument on its provider
    /// rather than composed of its legs; `None` for any other item.
    #[must_use]
    pub fn native(&self, symbol: &Subject) -> Option<bool> {
        (self.ticks(Some(symbol)))
            .and_then(|ticks| ticks.native.as_ref())
            .map(|native| native.load(std::sync::atomic::Ordering::Relaxed))
    }

    /// How late the first symbol's serving provider's data arrives
    /// ([`super::delay_s`]); `None` as it happens.
    #[must_use]
    pub fn delay_s(&self) -> Option<i64> {
        self.served(None)
            .map_or(self.delay_s, |(_, delay_s)| delay_s)
    }

    /// [`Feed::delay_s`] of `symbol`'s serving provider.
    #[must_use]
    pub fn delay_of(&self, symbol: &Subject) -> Option<i64> {
        (self.served(Some(symbol))).map_or(self.delay_s, |(_, delay_s)| delay_s)
    }

    /// Whether a bar upstream is re-dialing.
    #[must_use]
    pub fn dialing(&self) -> bool {
        self.holds.iter().any(|(hold, _)| match hold {
            Hold::Bars(bars) => bars.dialing(),
            Hold::Ticks(_) => false,
        })
    }

    /// The first bar hold's [`super::feed::Delivered::landed`].
    #[must_use]
    pub fn landed(&self) -> Option<i64> {
        self.holds
            .iter()
            .find_map(|(hold, _)| match hold {
                Hold::Bars(bars) => Some(bars.landed()),
                Hold::Ticks(_) => None,
            })
            .flatten()
    }

    /// The next update of any symbol; `None` once every upstream ended.
    pub async fn recv(&mut self) -> Option<Update> {
        if let Some(refused) = self.refused.pop_front() {
            return Some(refused);
        }
        loop {
            let live: Vec<_> = self
                .holds
                .iter_mut()
                .enumerate()
                .filter(|(_, (_, ended))| !ended)
                .map(|(at, (hold, _))| Box::pin(async move { (hold.recv().await, at) }))
                .collect();
            if live.is_empty() {
                return None;
            }
            // Each hold's `recv` is cancel-safe: the losers lose nothing.
            let ((got, at), ..) = futures_util::future::select_all(live).await;
            match got {
                Some(update) => return Some(update),
                None => self.holds[at].1 = true,
            }
        }
    }

    /// Everything that arrived since the last call, in wire order per symbol.
    /// Never blocks.
    pub fn drain(&mut self) -> Vec<Update> {
        let mut out: Vec<Update> = self.refused.drain(..).collect();
        for (hold, _) in &mut self.holds {
            hold.drain(&mut out);
        }
        out
    }

    /// The first bar hold's raw events from the instant it opened, for a
    /// consumer whose hold and pump live apart (the chart). Call once.
    pub fn events(&mut self) -> broadcast::Receiver<FeedEvent> {
        self.holds
            .iter_mut()
            .find_map(|(hold, _)| match hold {
                Hold::Bars(bars) => Some(bars.events()),
                Hold::Ticks(_) => None,
            })
            .unwrap_or_else(|| broadcast::channel(1).1)
    }

    /// Whether nothing waits to be drained. Tests only.
    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.refused.is_empty()
            && self.holds.iter().all(|(hold, _)| match hold {
                Hold::Bars(bars) => bars.rx.is_empty(),
                Hold::Ticks(ticks) => ticks.rx.is_empty(),
            })
    }
}

/// `error`, where it refused `symbol` a delayed plan alone, saying so.
fn delayed_only(symbol: &Subject, error: ReadError) -> ReadError {
    match error {
        ReadError::NotServed {
            product,
            class,
            skipped,
            ..
        } if skipped
            .iter()
            .any(|s| s.reason.ends_with(super::grants::LIVE_ONLY)) =>
        {
            ReadError::NotServed {
                tried: Vec::new(),
                product,
                class,
                skipped,
                reason: format!(
                    "{symbol}: only a delayed source streams it; {}",
                    super::grants::LIVE_ONLY
                ),
            }
        }
        error => error,
    }
}

/// What one symbol opened: its provider, its delay, and the hold
/// (`None` on a dry run).
type Opened = (ProviderId, Option<i64>, Option<Hold>);

impl Hub {
    /// Attach to the one upstream per distinct symbol of `ask`, opening each nothing
    /// holds yet on [`Hub::source`]'s first that streams it: a bars stream's
    /// first that holds a stream client. `policy.dry_run` opens nothing and
    /// answers which provider would.
    ///
    /// # Errors
    /// [`ReadError::BadAsk`] for no symbols, a word the product does not
    /// stream, bars without a timeframe or anything else with one, or a
    /// `since_utc`, or an equity's session other than `regular` on bars above
    /// intraday; a chain's malformed underlying is its symbol's;
    /// else, every symbol refused, the first one's refusal.
    pub fn stream(self: &Arc<Self>, ask: &StreamAsk, policy: &Policy) -> Result<Feed, ReadError> {
        let typed = checked(ask)?;
        let mut feed: Option<Feed> = None;
        let mut refused = VecDeque::new();
        let mut first = None;
        for (i, symbol) in ask.symbols.iter().enumerate() {
            if ask.symbols[..i].contains(symbol) {
                continue;
            }
            let opened = class_of(ask.product, symbol)
                .and_then(|class| match ask.timeframe {
                    Some(timeframe) => {
                        self.open_bars(symbol, class, timeframe, ask.session_for(class), policy)
                    }
                    None => self.open_ticks(
                        &TickAsk {
                            class,
                            asked: symbol.clone(),
                            session: ask.session_for(class),
                            ..typed.clone()
                        },
                        policy,
                    ),
                })
                .map_err(|error| match policy.live_only {
                    true => delayed_only(symbol, error),
                    false => error,
                });
            match opened {
                Ok((provider, delay_s, hold)) => {
                    let feed = feed.get_or_insert_with(|| Feed {
                        provider,
                        providers: HashMap::new(),
                        delay_s,
                        refused: VecDeque::new(),
                        holds: Vec::new(),
                    });
                    feed.providers.insert(symbol.clone(), provider);
                    feed.holds.extend(hold.map(|hold| (hold, false)));
                }
                Err(error) => {
                    first.get_or_insert_with(|| error.clone());
                    refused.push_back(Update::Refused(Missing {
                        product: ask.product,
                        symbol: symbol.clone(),
                        timeframe: ask.timeframe,
                        error,
                    }));
                }
            }
        }
        match (feed, first) {
            (Some(mut feed), _) => {
                feed.refused = refused;
                Ok(feed)
            }
            (None, first) => Err(first.expect("a symbol was asked")),
        }
    }

    fn open_bars(
        self: &Arc<Self>,
        item: &Subject,
        class: InstrumentClass,
        timeframe: Timeframe,
        session: EquitySession,
        policy: &Policy,
    ) -> Result<Opened, ReadError> {
        let (provider, client, delay) =
            self.bars_stream(item, class, timeframe, session, policy)?;
        let hold = if policy.dry_run {
            None
        } else {
            let mut bars = self.open(provider, client, item, timeframe, session)?;
            bars.routed = Some(Routed {
                class,
                session,
                policy: *policy,
                delay_s: delay,
            });
            Some(Hold::Bars(Box::new(bars)))
        };
        Ok((provider, delay, hold))
    }

    /// A live hold's answer to `from` refusing `class` `product` of `symbol`
    /// in `why`: the refusal learned, so routing passes over `from` until its
    /// grants are seated again ([`Hub::learn_refusal`]), then the hold
    /// re-opened by `open` on the next provider routing allows; else the
    /// hold's last update: lapsed off a dry run or `policy.live_only`, else
    /// the routing's refusal.
    #[allow(clippy::too_many_arguments)]
    fn reroute<T>(
        &self,
        from: ProviderId,
        class: InstrumentClass,
        product: DataProduct,
        symbol: &Subject,
        timeframe: Option<Timeframe>,
        policy: &Policy,
        why: String,
        open: impl FnOnce() -> Result<(ProviderId, Option<T>), ReadError>,
    ) -> Result<T, Box<Update>> {
        let lapsed = |reason| {
            Box::new(Update::Lapsed {
                product,
                symbol: symbol.clone(),
                timeframe,
                reason,
            })
        };
        self.learn_refusal(from, class, product, super::products::Span::Live);
        match open() {
            Ok((to, Some(next))) => {
                log::info!(
                    "hub: {symbol} {} moved from {} to {} ({why})",
                    product.wire(),
                    from.wire(),
                    to.wire()
                );
                Ok(next)
            }
            // A dry run holds nothing to move.
            Ok((_, None)) => Err(lapsed(why)),
            Err(_) if policy.live_only => Err(lapsed(format!(
                "{symbol}: no live source left after {} ({why}); {}",
                from.wire(),
                super::grants::LIVE_ONLY
            ))),
            Err(error) => Err(Box::new(Update::Refused(Missing {
                product,
                symbol: symbol.clone(),
                timeframe,
                error,
            }))),
        }
    }

    fn open_ticks(self: &Arc<Self>, ask: &TickAsk, policy: &Policy) -> Result<Opened, ReadError> {
        let providers = match &ask.asked {
            Subject::Spread(_) if ask.from.is_some() => {
                return Err(ReadError::BadAsk {
                    reason: format!("{}: a spread streams live alone", ask.asked),
                });
            }
            Subject::Spread(legs) => {
                return self
                    .open_ticks_from(ask, self.spread_source(legs, policy)?, policy)
                    .map_err(|(e, _)| e);
            }
            _ if policy.composite && ask.product == DataProduct::Depth => {
                if ask.class != InstrumentClass::Crypto {
                    return Err(ReadError::BadAsk {
                        reason: format!(
                            "composite: a crypto book's word; providers of one {} book share venues",
                            ask.class.wire()
                        ),
                    });
                }
                return self
                    .open_ticks_from(ask, ProviderId::COMPOSITE, policy)
                    .map_err(|(e, _)| e);
            }
            _ => self.source(&read(ask), super::products::Span::Live, ask.class, policy)?,
        };
        if policy.provider.is_some() {
            return self
                .open_ticks_from(ask, providers[0], policy)
                .map_err(|(e, _)| e);
        }
        let mut first = None;
        for provider in providers {
            match self.open_ticks_from(ask, provider, policy) {
                Ok(opened) => return Ok(opened),
                Err((err, true)) => {
                    first.get_or_insert(err);
                }
                Err((err, false)) => return Err(err),
            }
        }
        Err(first.expect("source returned at least one provider"))
    }

    /// How late `provider`'s rows of `ask` stream: its plan's or declared delay
    /// and, for a process source, each core product it derives from
    /// ([`super::plugin::Facts::derives_from`]) as the hub routes a plugin's read of it for
    /// `ask.asked` now (unpinned, `lagged`); the latest, `None` where none is late.
    fn late_s(&self, provider: ProviderId, ask: &TickAsk) -> Option<i64> {
        let late = |p, class, product| match self.grants().access(p, class, Some(product)) {
            Some(taji_brokerage::data_request::Access::Delayed { late_s }) => Some(late_s),
            _ => None,
        };
        let derived = super::plugin::facts(provider)
            .into_iter()
            .flat_map(|facts| {
                facts.derives_from.iter().filter_map(|&product| {
                    let class = class_of(product, &ask.asked).ok()?;
                    let input = TickAsk {
                        class,
                        product,
                        asked: ask.asked.clone(),
                        session: ask.session,
                        from: None,
                        expiry: None,
                        right: None,
                        strike_min: None,
                        strike_max: None,
                        words: Default::default(),
                    };
                    let policy = Policy {
                        lagged: true,
                        ..Policy::default()
                    };
                    let routed = self
                        .source(&read(&input), super::products::Span::Live, class, &policy)
                        .ok()?;
                    late(*routed.first()?, class, product)
                })
            });
        derived.chain(late(provider, ask.class, ask.product)).max()
    }

    fn open_ticks_from(
        self: &Arc<Self>,
        ask: &TickAsk,
        provider: ProviderId,
        policy: &Policy,
    ) -> Result<Opened, (ReadError, bool)> {
        if let Some(from) = ask.from
            && let Some(window_s) = self.plugin(provider).ok().and_then(|s| s.facts().replay_s)
            && !replays(
                window_s,
                from,
                chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now()).timestamp(),
            )
        {
            return Err((
                ReadError::NoReplay {
                    provider,
                    reason: format!(
                        "{} replays its last {} alone",
                        provider.wire(),
                        window_words(window_s)
                    ),
                },
                false,
            ));
        }
        let delay_s = self.late_s(provider, ask);
        if policy.dry_run {
            return Ok((provider, delay_s, None));
        }
        // Opened before the prints' upstream, whose sender a test's fake then hands out last.
        let quotes = (ask.product == DataProduct::Trades && ask.from.is_none())
            .then(|| self.quotes_beside(ask, policy))
            .flatten();
        let key: Key = (
            provider,
            ask.class,
            ask.product,
            ask.symbol(),
            ask.from,
            ask.expiry,
            ask.right,
            ask.strike_min,
            ask.strike_max,
            ask.words.clone(),
        );
        let mut open = self
            .ticks
            .open
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // Judged off this lock: switched off since, [`Streams::end`] has run
        // or waits on it.
        if self.off().contains(&provider) {
            return Err((super::source::off(provider), false));
        }
        // A lapsed upstream (its source's sender gone) is replaced, not joined,
        // as a lapsed bar wire is: a holder that never let go must not pin it.
        let joined = open.get(&key).and_then(|upstream| {
            let guard = upstream.guard.upgrade()?;
            let tx = upstream.tx.upgrade()?;
            // Subscribed before `latest` is read: a quote between them is heard twice, never missed.
            let rx = tx.subscribe();
            let latest = upstream.latest.lock();
            let latest = latest.unwrap_or_else(std::sync::PoisonError::into_inner);
            Some((rx, guard, upstream.native.clone(), latest.clone()))
        });
        let (rx, guard, native, joined) = match joined {
            Some(joined) => joined,
            None => {
                let (tx, rx) = tick_channel(TICK_DEPTH);
                let weak = tx.downgrade();
                let latest = Latest::default();
                if ask.product == DataProduct::Quotes && ask.from.is_none() {
                    self.keep_latest(tx.subscribe(), latest.clone());
                }
                let opened = match &ask.asked {
                    Subject::Spread(legs) => self
                        .open_spread(ask, legs, provider, tx)
                        .map(|(task, native)| (task, Some(native))),
                    _ => self
                        .open_tick_task(ask, provider, tx)
                        .map(|task| (task, None)),
                };
                let (task, native) = opened.map_err(|e| {
                    let falls = matches!(
                        e,
                        TradingError::NoSource(_)
                            | TradingError::NotListed { .. }
                            | TradingError::NoContinuous(_)
                    );
                    let unseated = self.unseated();
                    let err = match e {
                        TradingError::NoStoredCredentials => {
                            match unseated.iter().find(|(q, _)| *q == provider) {
                                Some((_, why)) => super::source::not_running(
                                    ask.product,
                                    Some(ask.class),
                                    provider,
                                    why,
                                ),
                                None => ReadError::NotLinked {
                                    provider,
                                    reason: format!("{} is not linked", provider.wire()),
                                },
                            }
                        }
                        e @ TradingError::NoContinuous(_) => super::read::refusal(
                            ask.product,
                            provider,
                            Some(ask.class),
                            e,
                            &[],
                            &unseated,
                            self.wall(),
                        ),
                        e => ReadError::Vendor {
                            tried: Vec::new(),
                            provider,
                            reason: e.to_string(),
                        },
                    };
                    (err, falls)
                })?;
                let guard = Arc::new(Guard {
                    task,
                    open: self.ticks.open.clone(),
                    key: key.clone(),
                });
                open.insert(
                    key,
                    Upstream {
                        tx: weak,
                        guard: Arc::downgrade(&guard),
                        latest,
                        native: native.clone(),
                    },
                );
                (rx, guard, native, None)
            }
        };
        // The guard's drop takes this lock.
        drop(open);
        // Asked after the subscribe: an edge since is on `rx`, one before it here.
        let opened_shut = self.shut(provider, ask);
        let ticks = Ticks {
            hub: Arc::downgrade(self),
            ask: ask.clone(),
            policy: *policy,
            provider,
            delay_s,
            rx,
            ended: false,
            shut: false,
            joined,
            opened_shut,
            native,
            tape: Tape::default(),
            flow: super::option_flow::Flow::default(),
            quotes,
            _hold: Some(guard),
        };
        Ok((provider, delay_s, Some(Hold::Ticks(Box::new(ticks)))))
    }

    /// `ask`'s item's live quotes on `policy`, a live trades hold's; `None`
    /// where none opens, its prints then sided by stated or tick alone.
    fn quotes_beside(self: &Arc<Self>, ask: &TickAsk, policy: &Policy) -> Option<Feed> {
        let quotes = StreamAsk {
            product: DataProduct::Quotes,
            symbols: vec![ask.asked.clone()],
            timeframe: None,
            since_utc: None,
            session: Some(ask.session),
            words: Default::default(),
        };
        self.stream(&quotes, policy)
            .inspect_err(|e| log::info!("hub: {} prints hold no quotes: {e:?}", ask.asked))
            .ok()
    }

    /// `provider`'s task streaming `ask` onto `tx`. A continuous's quotes or
    /// prints `provider` streams none of are the contract's it says the
    /// continuous trades as, keyed by the continuous ([`super::contracts::traded`]);
    /// with no contract stated, a 404; a statement unread for now, lapsed.
    fn open_tick_task(
        &self,
        ask: &TickAsk,
        provider: ProviderId,
        tx: TickTx,
    ) -> Result<tokio::task::AbortHandle, TradingError> {
        if provider == ProviderId::COMPOSITE {
            let task = composite::composite(self.me.clone(), ask.clone(), tx);
            return Ok(self.runtime.spawn(task).abort_handle());
        }
        if ask.product == DataProduct::Depth {
            return self.open_held(ask, provider, tx);
        }
        let why = match self.source_ticks(ask, provider, tx.clone()) {
            Err(TradingError::NoContinuous(why))
                if matches!(ask.product, DataProduct::Quotes | DataProduct::Trades) =>
            {
                why
            }
            opened => return opened,
        };
        let (hub, ask) = (self.me.clone(), ask.clone());
        Ok(self
            .runtime
            .spawn(async move {
                let open = |contract| {
                    let (inner, rx) = tick_channel(TICK_DEPTH);
                    let traded = TickAsk {
                        asked: contract,
                        ..ask.clone()
                    };
                    let closed = || TradingError::Config("the hub closed".into());
                    let opened = (hub.upgrade().ok_or_else(closed))
                        .and_then(|hub| hub.source_ticks(&traded, provider, inner));
                    rekeyed(opened, rx, &tx, ask.symbol())
                };
                let end =
                    match super::contracts::traded(&hub, &ask.asked, provider, &why, open).await {
                        Ok(end) => end,
                        Err(super::contracts::Untraded::Unstated(why)) => {
                            TickEvent::Refused { status: 404, why }
                        }
                        Err(super::contracts::Untraded::Unread(why)) => TickEvent::Lapsed(why),
                    };
                let _ = tx.send(end);
            })
            .abort_handle())
    }

    fn source_ticks(
        &self,
        ask: &TickAsk,
        provider: ProviderId,
        tx: TickTx,
    ) -> Result<tokio::task::AbortHandle, TradingError> {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(open) = self
            .ticks
            .fake
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
        {
            return open(ask, provider, tx);
        }
        match provider {
            ProviderId::SYNTHETIC => Err(TradingError::NoSource(ask.product.wire().to_string())),
            _ => Ok((self.plugin(provider)?).open_ticks(&self.cx(provider), ask, tx)?),
        }
    }

    /// Whether `provider` sends its live depth of `class` order by order.
    fn by_order(&self, provider: ProviderId, class: InstrumentClass) -> bool {
        #[cfg(test)]
        if self
            .ticks
            .by_order
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            return true;
        }
        super::products::by_order(provider).contains(&class)
    }

    /// Why `provider` does not publish `ask` now; `None` while it does or
    /// keeps no hours.
    fn shut(&self, provider: ProviderId, ask: &TickAsk) -> Option<String> {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(reason) = self
            .ticks
            .shut
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
        {
            return Some(reason);
        }
        self.plugin(provider).ok()?.shut(&self.cx(provider), ask)
    }

    /// `latest` holds each quote `rx` hears until its channel closes.
    fn keep_latest(&self, mut rx: TickRx, latest: Latest) {
        self.runtime.spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(TickEvent::Quote(quote)) => {
                        *latest
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(quote);
                    }
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => return,
                }
            }
        });
    }

    /// The newest quote a live quote stream of `item` carries; `None` while
    /// none is open or none has printed. Reads no vendor.
    #[must_use]
    pub fn live_quote(&self, item: &Subject) -> Option<QuoteTick> {
        let symbol = item.key();
        self.ticks
            .open
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .filter(|(key, upstream)| {
                key.2 == DataProduct::Quotes
                    && key.3 == symbol
                    && key.4.is_none()
                    && upstream.guard.strong_count() > 0
                    && upstream.tx.upgrade().is_some()
            })
            .filter_map(|(_, upstream)| {
                upstream
                    .latest
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone()
            })
            .max_by_key(|quote| quote.ts_init)
    }

    /// Every source answers a hold's open ([`Self::shut`]) shut for `reason`,
    /// or as it would on `None`. Tests only.
    #[cfg(any(test, feature = "test-support"))]
    pub fn shut_ticks(&self, reason: Option<&str>) {
        *self
            .ticks
            .shut
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = reason.map(str::to_string);
    }

    /// Every tick upstream opened from here on is a task holding its sender
    /// until aborted, the newest one's handed to the returned slot. Tests only.
    #[cfg(any(test, feature = "test-support"))]
    pub fn serve_ticks(&self) -> Arc<Mutex<Option<TickTx>>> {
        self.serve_ticks_asked().0
    }

    /// [`Self::serve_ticks`], and each upstream's ask as it opened. Tests only.
    #[cfg(any(test, feature = "test-support"))]
    pub fn serve_ticks_asked(&self) -> (Arc<Mutex<Option<TickTx>>>, Asked) {
        let (slot, asked) = (Arc::new(Mutex::new(None)), Arc::new(Mutex::new(Vec::new())));
        let (held, asks) = (slot.clone(), asked.clone());
        // An open may come off the runtime: a wire thread's arm check.
        let runtime = self.runtime.clone();
        *self
            .ticks
            .fake
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(Arc::new(move |ask: &TickAsk, _, tx| {
                (asks
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner))
                .push(ask.clone());
                *held
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(tx.clone());
                Ok(runtime
                    .spawn(async move {
                        let _held = tx;
                        std::future::pending::<()>().await;
                    })
                    .abort_handle())
            }));
        (slot, asked)
    }

    /// Every tick upstream opened from here on is a task holding its sender
    /// until aborted, each sender handed to the returned receiver as it opens.
    /// Tests only.
    #[cfg(any(test, feature = "test-support"))]
    pub fn serve_ticks_each(&self) -> tokio::sync::mpsc::UnboundedReceiver<TickTx> {
        let (opened, opens) = tokio::sync::mpsc::unbounded_channel();
        let runtime = self.runtime.clone();
        *self
            .ticks
            .fake
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(Arc::new(move |_, _, tx: TickTx| {
                let _ = opened.send(tx.clone());
                Ok(runtime
                    .spawn(async move {
                        let _held = tx;
                        std::future::pending::<()>().await;
                    })
                    .abort_handle())
            }));
        opens
    }

    /// Every tick upstream opened from here on is a task holding its sender
    /// until aborted, each `(provider, sender)` recorded in open order. Tests only.
    #[cfg(any(test, feature = "test-support"))]
    pub fn serve_ticks_by_provider(&self) -> Arc<Mutex<Vec<(ProviderId, TickTx)>>> {
        let opens = Arc::new(Mutex::new(Vec::new()));
        let held = opens.clone();
        let runtime = self.runtime.clone();
        *self
            .ticks
            .fake
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(Arc::new(move |_, provider, tx| {
                held.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push((provider, tx.clone()));
                Ok(runtime
                    .spawn(async move {
                        let _held = tx;
                        std::future::pending::<()>().await;
                    })
                    .abort_handle())
            }));
        opens
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use taji_plugin::vendor::VendorError;

    use arrow::array::RecordBatch;
    use taji_brokerage::data_request::Access;

    use super::*;
    use crate::hub::tests::FakeStream;
    use taji_brokerage::reference::option_flow;
    use taji_plugin::vendor::ticks::trade_tick;

    /// A live chain line gets the get's spotless fill: the kernel's
    /// `breakeven` off its mid and a stated `be_iv`'s short complement.
    #[test]
    fn a_live_chain_frame_carries_breakeven_and_the_short_chance() {
        let mut row =
            taji_brokerage::chain::ChainRow::listing("SPY", "SPY261120C00500000").unwrap();
        row.mid = Some(Decimal::new(540, 2));
        row.probability = Some(taji_brokerage::chain::Probability {
            itm: None,
            otm: None,
            be: None,
            itm_iv: None,
            otm_iv: None,
            be_iv: Some(Decimal::new(35, 2)),
            be_short_iv: None,
        });
        let Some(TickEvent::Batch(batch)) = chain_frame(taji_alpaca::provider(), row, 1) else {
            panic!("a chain frame");
        };
        let at = |name: &str| {
            let column = batch.column_by_name(name).expect(name);
            taji_brokerage::read::dec_at(
                column
                    .as_any()
                    .downcast_ref::<arrow::array::Decimal128Array>()
                    .expect(name),
                0,
            )
        };
        assert_eq!(at("breakeven"), Some(Decimal::new(50540, 2)));
        assert_eq!(at("p_be_short_iv"), Some(Decimal::new(65, 2)));
    }

    /// At 03:11 ET an SPX line's IV and greeks are the vendor's off the last close: the line drops
    /// them and keeps its quote, where a SPY line's, and SPX's in session, stand.
    #[test]
    fn a_live_index_line_overnight_states_no_figure_of_the_vendors() {
        let sent = |underlying: &str, contract: &str, at: &str| {
            let at = at.parse::<jiff::Timestamp>().unwrap().as_second();
            let mut row = taji_brokerage::chain::ChainRow::listing(underlying, contract).unwrap();
            row.ts = jiff::Timestamp::from_second(at).ok();
            row.mid = Some(Decimal::new(1859, 2));
            let v = Some(Decimal::new(63, 3));
            (row.iv, row.delta, row.gamma, row.theta) = (v, v, v, v);
            (row.vega, row.rho, row.theo, row.std_dev) = (v, v, v, v);
            row.probability = Some(taji_brokerage::chain::Probability {
                itm: v,
                otm: v,
                be: v,
                itm_iv: v,
                otm_iv: v,
                be_iv: v,
                be_short_iv: None,
            });
            let frame = chain_frame(taji_alpaca::provider(), row, at);
            let Some(TickEvent::Batch(batch)) = frame else {
                panic!("a chain frame");
            };
            let stated = |name: &&str| {
                let column = batch.column_by_name(name).expect(name);
                !arrow::array::Array::is_null(column, 0)
            };
            let figures = [
                "iv",
                "delta",
                "gamma",
                "theta",
                "vega",
                "rho",
                "theo",
                "std_dev",
                "p_itm",
                "p_otm",
                "p_be",
                "p_itm_iv",
                "p_otm_iv",
                "p_be_iv",
                "p_be_short_iv",
            ];
            (
                figures.into_iter().filter(stated).count(),
                stated(&"mid") && stated(&"breakeven"),
            )
        };
        let night = "2026-12-22T08:11:00Z";
        assert_eq!(sent("SPX", "SPXW261222C07335000", night), (0, true));
        assert_eq!(sent("SPY", "SPY261222C00735000", night), (15, true));
        let day = "2026-12-22T15:00:00Z";
        assert_eq!(sent("SPX", "SPXW261222C07335000", day), (15, true));
    }

    #[test]
    fn a_replay_window_keeps_its_own_unit() {
        assert_eq!(window_words(86_400), "24 hours");
        assert_eq!(window_words(5_400), "90 minutes");
        assert_eq!(window_words(90), "90 seconds");
    }

    #[test]
    fn a_replay_reaches_back_one_day() {
        let now = 1_790_087_405;
        assert!(replays(86_400, now - 86_400, now));
        assert!(replays(86_400, now, now));
        assert!(!replays(86_400, now - 86_401, now));
        assert!(!replays(86_400, now + 1, now));
    }

    fn ask() -> StreamAsk {
        StreamAsk {
            product: DataProduct::Quotes,
            symbols: vec!["equity:AAPL".parse().unwrap()],
            timeframe: None,
            since_utc: None,
            session: Some(EquitySession::H24),
            words: BTreeMap::new(),
        }
    }

    /// `ask` with `words`.
    fn worded(product: DataProduct, words: &[(&str, &str)]) -> StreamAsk {
        StreamAsk {
            product,
            words: words
                .iter()
                .map(|(word, value)| (word.to_string(), value.to_string()))
                .collect(),
            ..ask()
        }
    }

    /// `ask` opened as every tick caller opens one: delayed feeds admitted, last.
    fn open(
        hub: &Arc<Hub>,
        ask: &StreamAsk,
        provider: Option<ProviderId>,
    ) -> Result<Feed, ReadError> {
        hub.stream(
            ask,
            &Policy {
                provider,
                lagged: true,
                ..Policy::default()
            },
        )
    }

    /// A `NotServed` refusal's providers passed over, with why.
    fn skipped(opened: Result<Feed, ReadError>) -> Option<Vec<(ProviderId, String)>> {
        match opened {
            Err(ReadError::NotServed { skipped, .. }) => Some(
                skipped
                    .into_iter()
                    .map(|s| (s.provider, s.reason))
                    .collect(),
            ),
            _ => None,
        }
    }

    /// A one-row status frame of AAPL whose `ts_init` is `n`.
    fn frame(n: i64) -> TickEvent {
        let row = taji_brokerage::reference::status::Row {
            symbol: "AAPL".into(),
            ts_event: n,
            ts_init: n,
            ..Default::default()
        };
        TickEvent::Batch(taji_brokerage::reference::status::to_batch(&[row]).expect("a status row"))
    }

    /// A frame's `ts_init`s.
    fn inits(batch: &RecordBatch) -> Vec<i64> {
        arrow::array::AsArray::as_primitive::<arrow::datatypes::Int64Type>(
            batch.column_by_name("ts_init").expect("ts_init"),
        )
        .values()
        .to_vec()
    }

    /// Each drained frame's `ts_init`s.
    fn rows(feed: &mut Feed) -> Vec<i64> {
        feed.drain()
            .into_iter()
            .filter_map(|update| match update {
                Update::Batch { batch, .. } => Some(inits(&batch)),
                _ => None,
            })
            .flatten()
            .collect()
    }

    /// Sets its flag when the task holding it is dropped, aborted included.
    struct Gone(Arc<AtomicBool>);

    impl Drop for Gone {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    /// The upstream's sender, once one opened.
    type Slot = Mutex<Option<TickTx>>;

    /// Each open's provider, in order.
    type Opens = Arc<Mutex<Vec<ProviderId>>>;

    /// A hub linked to `providers`, whose every tick upstream is a task that
    /// holds its sender (the last opened's handed to the test through
    /// `sender`) until aborted.
    fn faked(providers: &[ProviderId]) -> (Arc<Hub>, Opens, Arc<Slot>, Arc<AtomicBool>) {
        let hub = Hub::new(
            providers
                .iter()
                .map(|p| {
                    (
                        *p,
                        FakeStream::new() as Arc<dyn taji_brokerage::traits::LiveStream>,
                    )
                })
                .collect(),
            tokio::runtime::Handle::current(),
        );
        let opened: Opens = Arc::default();
        let sender = Arc::new(Mutex::new(None));
        let gone = Arc::new(AtomicBool::new(false));
        let (count, slot, flag) = (opened.clone(), sender.clone(), gone.clone());
        *hub.ticks.fake.lock().expect("the fake") = Some(Arc::new(move |_, provider, tx| {
            count.lock().expect("the opens").push(provider);
            *slot.lock().expect("the slot") = Some(tx.clone());
            let guard = Gone(flag.clone());
            Ok(tokio::spawn(async move {
                let _held = (tx, guard);
                std::future::pending::<()>().await;
            })
            .abort_handle())
        }));
        (hub, opened, sender, gone)
    }

    fn send(sender: &Slot, event: TickEvent) {
        let _ = sender
            .lock()
            .expect("the slot")
            .as_ref()
            .expect("an upstream opened")
            .send(event);
    }

    #[tokio::test]
    async fn two_consumers_share_one_upstream_and_the_last_drop_aborts_it() {
        let (hub, opened, sender, gone) = faked(&[taji_tradestation::provider()]);
        let mut first = open(&hub, &ask(), None).expect("served");
        let mut second = open(&hub, &ask(), None).expect("served");
        assert_eq!(opened.lock().expect("the opens").len(), 1);
        assert_eq!(first.provider(), taji_tradestation::provider());

        send(&sender, frame(1));
        assert_eq!(rows(&mut first), [1]);
        assert_eq!(rows(&mut second), [1]);

        drop(first);
        tokio::task::yield_now().await;
        assert!(!gone.load(Ordering::SeqCst), "one consumer still holds it");
        *sender.lock().expect("the slot") = None;
        drop(second);
        crate::hub::tests::settle("the upstream aborted", || gone.load(Ordering::SeqCst)).await;
        assert!(hub.ticks.open.lock().expect("the map").is_empty());
        let mut third = open(&hub, &ask(), None).expect("served");
        assert_eq!(
            opened.lock().expect("the opens").len(),
            2,
            "a fresh ask opens again"
        );
        assert_eq!(third.drain(), Vec::new());
    }

    /// A consumer joining a quote upstream after its only quote reads that
    /// quote at once, as one that opened the upstream did.
    #[tokio::test]
    async fn a_late_consumer_reads_the_upstreams_last_quote() {
        let (hub, _, sender, _) = faked(&[taji_tradestation::provider()]);
        let mut first = open(&hub, &ask(), None).expect("served");
        let quote = QuoteTick {
            volume: None,
            day: None,
            symbol: "AAPL".into(),
            class: InstrumentClass::Equity,
            provider: taji_tradestation::provider(),
            bid_price: Some(Decimal::ONE),
            ask_price: Some(Decimal::TWO),
            bid_size: None,
            ask_size: None,
            ts_event: None,
            ts_init: 1,
            delayed: None,
            halted: None,
            session: None,
        };
        send(&sender, TickEvent::Quote(quote.clone()));
        assert_eq!(first.drain(), [Update::Quote(quote.clone())]);
        let quoted = || hub.live_quote(&"equity:AAPL".parse().unwrap()).is_some();
        crate::hub::tests::settle("the upstream kept its quote", quoted).await;

        let mut second = open(&hub, &ask(), None).expect("served");
        assert_eq!(second.drain(), [Update::Quote(quote)]);
        assert_eq!(first.drain(), [], "the first hears nothing again");
    }

    /// A symbol asked twice is one hold: each row reaches the feed once.
    #[tokio::test]
    async fn a_repeated_symbol_is_one_subscription() {
        let (hub, opened, sender, _) = faked(&[taji_tradestation::provider()]);
        let twice = StreamAsk {
            symbols: vec![
                "equity:AAPL".parse().unwrap(),
                "equity:AAPL".parse().unwrap(),
            ],
            ..ask()
        };
        let mut feed = open(&hub, &twice, None).expect("served");
        assert_eq!(opened.lock().expect("the opens").len(), 1);
        send(&sender, frame(1));
        assert_eq!(rows(&mut feed), [1]);
    }

    /// Off ends a provider's tick upstream in the off words and forgets it;
    /// on again, a subscribe opens a live one rather than join the dead one.
    #[tokio::test]
    async fn off_ends_a_tick_upstream_and_on_again_opens_a_live_one() {
        let (hub, opened, sender, _) = faked(&[taji_tradestation::provider()]);
        let mut held = open(&hub, &ask(), None).expect("served");
        hub.data_off(vec![taji_tradestation::provider()]);
        assert!(
            matches!(&held.drain()[..], [Update::Lapsed { reason, .. }]
                if reason == "tradestation data is off: turn it on in Connections"),
            "the open upstream did not lapse in the off words"
        );
        hub.data_off(Vec::new());
        let mut fresh = open(&hub, &ask(), None).expect("served");
        assert_eq!(
            opened.lock().expect("the opens").len(),
            2,
            "a fresh upstream opened"
        );
        send(&sender, frame(1));
        assert_eq!(rows(&mut fresh), [1]);
    }

    #[tokio::test]
    async fn a_lag_over_frames_resumes_at_the_oldest_kept_untold_and_an_end_is_lapsed() {
        let (hub, _, sender, _) = faked(&[taji_tradestation::provider()]);
        let mut ticks = open(&hub, &ask(), None).expect("served");
        assert_eq!(TICK_DEPTH, 128);
        for n in 1..=200 {
            send(&sender, frame(n));
        }
        // A frame is no print: its loss is no `Lost`.
        let got: Vec<i64> = ticks
            .drain()
            .iter()
            .flat_map(|update| match update {
                Update::Batch { batch, .. } => inits(batch),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(got, (73..=200).collect::<Vec<i64>>());

        send(&sender, TickEvent::Lapsed("the vendor ended it".into()));
        assert!(
            matches!(&ticks.drain()[..], [Update::Lapsed { reason, .. }] if reason == "the vendor ended it")
        );
    }

    /// A tick hold that fell behind says how many prints it lost, then goes on
    /// from the oldest kept, on `recv` and `drain` alike.
    #[tokio::test]
    async fn a_lagged_trades_hold_yields_lost_then_the_next_print() {
        let fed = || {
            Feed::fed(
                DataProduct::Trades,
                &"equity:SPY".parse().unwrap(),
                EquitySession::H24,
                taji_tradestation::provider(),
            )
        };
        let (tx, mut feed) = fed();
        for secs in 1..=TICK_DEPTH as i64 + 5 {
            tx.send(spy_trade(secs)).expect("held");
        }
        let lost = feed.recv().await;
        assert!(
            matches!(
                &lost,
                Some(Update::Lost {
                    product: DataProduct::Trades,
                    n: 5,
                    ..
                })
            ),
            "{lost:?}"
        );
        let next = feed.recv().await;
        assert!(
            matches!(&next, Some(Update::Trade(t)) if t.ts_event == Some(6_000_000_000)),
            "{next:?}"
        );

        let (tx, mut feed) = fed();
        for secs in 1..=TICK_DEPTH as i64 + 3 {
            tx.send(spy_trade(secs)).expect("held");
        }
        let drained = feed.drain();
        assert_eq!(drained.len(), TICK_DEPTH + 1, "{drained:?}");
        assert!(
            matches!(drained[0], Update::Lost { n: 3, .. }),
            "{:?}",
            drained[0]
        );
        assert!(matches!(&drained[1], Update::Trade(t) if t.ts_event == Some(4_000_000_000)));
    }

    /// SPY's option print of `contract` at `price`, quoted 10 by 10.10, 2 contracts of 100.
    fn option_print(contract: &str, price: &str) -> taji_brokerage::read::OptionPrint {
        let d = |s: &str| s.parse::<Decimal>().expect("a decimal");
        taji_brokerage::read::OptionPrint {
            symbol: "SPY".into(),
            contract: contract.into(),
            price: d(price),
            size: Some(d("2")),
            bid: Some(d("10")),
            ask: Some(d("10.10")),
            multiplier: Some(d("100")),
            exchange: None,
            conditions: None,
            ts_event: 1,
            ts_init: 1,
            delayed: None,
        }
    }

    /// An option flow hold on SPY, fed by its sender.
    fn option_flow_fed() -> (TickTx, Feed) {
        Feed::fed(
            DataProduct::OptionFlow,
            &"equity:SPY".parse().unwrap(),
            EquitySession::H24,
            taji_tradestation::provider(),
        )
    }

    /// Each update's option flow frame, `None` for any other update.
    fn flow_frames(updates: Vec<Update>) -> Vec<Option<RecordBatch>> {
        updates
            .into_iter()
            .map(|update| match update {
                Update::Batch {
                    product: DataProduct::OptionFlow,
                    batch,
                    ..
                } => Some(batch),
                _ => None,
            })
            .collect()
    }

    /// `row` as the one-row frame a hold hands out.
    fn one_row(row: option_flow::Row) -> Option<RecordBatch> {
        Some(option_flow::to_batch(&[row]).expect("an option flow row"))
    }

    #[tokio::test]
    async fn a_live_option_print_reaches_a_feed_classed() {
        const SPY: &str = "SPY261218C00600000";
        let prints = [option_print(SPY, "9"), option_print(SPY, "10.05")];
        let (tx, mut feed) = option_flow_fed();
        for print in prints.clone() {
            tx.send(TickEvent::OptionPrint(print)).expect("held");
        }
        let classed = super::super::option_flow::classed(prints.to_vec());
        assert_eq!(classed[1].side_by.as_deref(), Some("tick"));
        assert_eq!(
            flow_frames(feed.drain()),
            classed.into_iter().map(one_row).collect::<Vec<_>>()
        );
    }

    #[tokio::test]
    async fn a_lagged_option_flow_hold_starts_its_tapes_anew() {
        const SPY: &str = "SPY261218C00600000";
        let (tx, mut feed) = option_flow_fed();
        tx.send(TickEvent::OptionPrint(option_print(SPY, "9")))
            .expect("held");
        assert_eq!(flow_frames(feed.drain()).len(), 1);
        for _ in 0..TICK_DEPTH + 3 {
            tx.send(TickEvent::OptionPrint(option_print(SPY, "10.05")))
                .expect("held");
        }
        let drained = feed.drain();
        assert!(
            matches!(
                drained[0],
                Update::Lost {
                    product: DataProduct::OptionFlow,
                    n: 3,
                    ..
                }
            ),
            "{:?}",
            drained[0]
        );
        // Over the 9 before the lag, the mid would be an uptick.
        let mut anew = super::super::option_flow::Flow::default();
        let expected: Vec<_> = (0..2)
            .map(|_| one_row(anew.row(option_print(SPY, "10.05")).expect("a row")))
            .collect();
        assert_eq!(flow_frames(drained[1..3].to_vec()), expected);
    }

    /// The prints a contract's relay lagged over reach its hold as `Lost`.
    #[tokio::test]
    async fn a_relays_lag_reaches_the_holds_lost() {
        let (inner, rx) = tick_channel(TICK_DEPTH);
        // With the end, one frame past the depth: prints 1 to 3 dropped.
        for secs in 1..=TICK_DEPTH as i64 + 2 {
            inner.send(spy_trade(secs)).expect("held");
        }
        inner
            .send(TickEvent::Lapsed("the contract ended".into()))
            .expect("held");
        let (tx, mut feed) = Feed::fed(
            DataProduct::Trades,
            &"equity:SPY".parse().unwrap(),
            EquitySession::H24,
            taji_tradestation::provider(),
        );
        let task = tokio::spawn(std::future::pending::<()>()).abort_handle();
        let end = rekeyed(Ok(task), rx, &tx, "SPY".into()).await;
        assert!(matches!(end, TickEvent::Lapsed(_)), "{end:?}");
        let drained = feed.drain();
        assert!(
            matches!(drained[0], Update::Lost { n: 3, .. }),
            "{:?}",
            drained[0]
        );
        assert!(matches!(&drained[1], Update::Trade(t) if t.ts_event == Some(4_000_000_000)));
    }

    /// A lag over prints and `Shut`s counts the prints alone; one over
    /// `Shut`s alone loses nothing.
    #[test]
    fn a_lag_counts_the_dropped_prints_never_a_shut() {
        let fed = || {
            Feed::fed(
                DataProduct::Trades,
                &"equity:SPY".parse().unwrap(),
                EquitySession::H24,
                taji_tradestation::provider(),
            )
        };
        let shut = || TickEvent::Shut("closed".into());
        let (tx, mut feed) = fed();
        for secs in 1..=5 {
            tx.send(spy_trade(secs)).expect("held");
            tx.send(shut()).expect("held");
        }
        for secs in 6..=TICK_DEPTH as i64 + 5 {
            tx.send(spy_trade(secs)).expect("held");
        }
        let drained = feed.drain();
        assert!(
            matches!(drained[0], Update::Lost { n: 5, .. }),
            "{:?}",
            drained[0]
        );
        assert!(matches!(&drained[1], Update::Trade(t) if t.ts_event == Some(6_000_000_000)));

        let (tx, mut feed) = fed();
        for _ in 0..10 {
            tx.send(shut()).expect("held");
        }
        for secs in 1..=TICK_DEPTH as i64 {
            tx.send(spy_trade(secs)).expect("held");
        }
        let drained = feed.drain();
        assert_eq!(drained.len(), TICK_DEPTH, "{:?}", drained[0]);
        assert!(matches!(&drained[0], Update::Trade(t) if t.ts_event == Some(1_000_000_000)));
    }

    /// A refusal ends the stream as a lapse does, in the read's error for its status.
    #[test]
    fn a_refusal_lapses_with_its_status() {
        let (tx, mut ticks) = Feed::fed(
            DataProduct::Chains,
            &"equity:AAPL".parse().unwrap(),
            EquitySession::H24,
            taji_ibkr::provider(),
        );
        tx.send(TickEvent::Refused {
            status: 400,
            why: "narrow it".into(),
        })
        .expect("held");
        let drained = ticks.drain();
        assert!(
            matches!(&drained[..], [Update::Refused(Missing { error, .. })]
                if error.status() == 400 && crate::hub::reason(error) == "narrow it"),
            "{drained:?}"
        );
    }

    /// Two providers streaming equity quotes; the first opened's sender.
    fn two_quoters() -> (Arc<Hub>, Opens, Arc<Slot>) {
        let (hub, opened, sender, _) =
            faked(&[taji_tradestation::provider(), taji_robinhood::provider()]);
        (hub, opened, sender)
    }

    /// The opens' providers.
    fn opens(opened: &Opens) -> Vec<ProviderId> {
        opened.lock().expect("the opens").clone()
    }

    fn plan_refused() -> TickEvent {
        TickEvent::PlanRefused("not entitled".into())
    }

    #[tokio::test]
    async fn a_plan_refused_stream_moves_to_the_next_provider() {
        let (hub, opened, sender) = two_quoters();
        let mut feed = open(&hub, &ask(), None).expect("served");
        let first = opens(&opened)[0];
        send(&sender, plan_refused());
        assert_eq!(feed.drain(), Vec::new(), "no lapse");
        let moved = opens(&opened);
        assert_eq!(moved.len(), 2);
        assert_ne!(moved[1], first, "another provider opened");
        send(&sender, frame(1));
        assert_eq!(rows(&mut feed), [1]);
        assert_eq!(
            hub.grants()
                .access(first, InstrumentClass::Equity, Some(DataProduct::Quotes)),
            Some(Access::History)
        );
    }

    /// A robinhood-agentic depth subscribe whose login the vendor refuses is
    /// the plan's refusal: learned and, with no other source, `Refused`,
    /// never `Lapsed`.
    #[tokio::test]
    async fn a_refused_robinhood_login_at_a_depth_subscribe_is_refused_not_lapsed() {
        use taji_brokerage::BrokerageError;
        use taji_robinhood::mcp::poll::{Fetched, RhPoller};
        fn refused<T: Send + 'static>() -> Fetched<T> {
            Box::pin(async { Err(BrokerageError::Auth("login refused".into())) })
        }
        let rh = taji_robinhood::provider();
        let poller = RhPoller::new(
            Arc::new(|_, _, _, _| refused()),
            Arc::new(|_| refused()),
            Arc::new(|_| refused()),
            Arc::new(|_| refused()),
            Arc::new(|_| refused()),
            Arc::new(|_, _, _| refused()),
            Arc::new(|_| refused()),
            Arc::new(|_| refused()),
            Arc::new(|_| refused()),
            Arc::new(|_| refused()),
            Arc::new(|| Some(taji_robinhood::mcp::Bounds::Extended)),
            Arc::new(|| true),
            Arc::new(|| true),
        );
        let hub = Hub::sourced(
            vec![(
                rh,
                FakeStream::new() as Arc<dyn taji_brokerage::traits::LiveStream>,
            )],
            crate::hub::tests::robinhood_agentic_over(Arc::new(
                taji_robinhood::source::RobinhoodAgentic::polling(poller),
            )),
            tokio::runtime::Handle::current(),
            crate::hub::store::Store::temp(),
        );
        let depth = StreamAsk {
            product: DataProduct::Depth,
            ..ask()
        };
        let mut feed = open(&hub, &depth, Some(rh)).expect("served");
        let mut drained = Vec::new();
        crate::hub::tests::settle("the subscribe ended", || {
            drained.extend(feed.drain());
            !drained.is_empty()
        })
        .await;
        assert!(matches!(&drained[..], [Update::Refused(_)]), "{drained:?}");
        assert_eq!(
            hub.grants()
                .access(rh, InstrumentClass::Equity, Some(DataProduct::Depth)),
            Some(Access::History)
        );
    }

    /// A robinhood-agentic quote stream outside the 24/5 day: `Shut` at the
    /// subscribe and to a joiner, rows once the day opens, one `Shut` at its
    /// close however many polls follow, the hold open throughout.
    #[tokio::test]
    async fn a_robinhood_quote_stream_shut_for_its_hours_says_so_and_resumes() {
        use taji_robinhood::mcp::poll::{Fetched, RhPoller};
        fn refused<T: Send + 'static>() -> Fetched<T> {
            Box::pin(async { Err(taji_brokerage::BrokerageError::NotFound("none".into())) })
        }
        let rh = taji_robinhood::provider();
        let polls = Arc::new(std::sync::atomic::AtomicI64::new(0));
        let h24 = Arc::new(AtomicBool::new(false));
        // The poll judges the day once per tick: a count of ticks run, whatever the machine's speed.
        let judged = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let poller = RhPoller::new(
            Arc::new(|_, _, _, _| refused()),
            Arc::new(|_| Box::pin(async { Ok(Vec::new()) })),
            Arc::new(move |_| {
                let n = polls.fetch_add(1, Ordering::Relaxed);
                let at = format!("2026-09-15T14:{:02}:{:02}Z", n / 60 % 60, n % 60);
                Box::pin(async move {
                    Ok(vec![serde_json::json!({
                        "symbol": "AAPL",
                        "last_trade_price": "100",
                        "venue_last_trade_time": "2026-09-15T14:00:00Z",
                        "bid_price": "99.9",
                        "venue_bid_time": at,
                        "ask_price": "100.1",
                        "venue_ask_time": "2026-09-15T14:00:00Z",
                    })])
                })
            }),
            Arc::new(|_| refused()),
            Arc::new(|_| refused()),
            Arc::new(|_, _, _| refused()),
            Arc::new(|_| refused()),
            Arc::new(|_| refused()),
            Arc::new(|_| refused()),
            Arc::new(|_| refused()),
            Arc::new(|| None),
            Arc::new({
                let (h24, judged) = (h24.clone(), judged.clone());
                move || {
                    judged.fetch_add(1, Ordering::Relaxed);
                    h24.load(Ordering::Relaxed)
                }
            }),
            Arc::new(|| false),
        );
        let hub = Hub::sourced(
            vec![(
                rh,
                FakeStream::new() as Arc<dyn taji_brokerage::traits::LiveStream>,
            )],
            crate::hub::tests::robinhood_agentic_over(Arc::new(
                taji_robinhood::source::RobinhoodAgentic::polling(poller),
            )),
            tokio::runtime::Handle::current(),
            crate::hub::store::Store::temp(),
        );
        /// Returns once the poll has run two more ticks: what a tick would
        /// have sent has been sent, so a feed silent since is silent for good.
        async fn ticked(judged: &std::sync::atomic::AtomicUsize) {
            let past = judged.load(Ordering::Relaxed) + 2;
            crate::hub::tests::settle("two more ticks", || judged.load(Ordering::Relaxed) >= past)
                .await;
        }
        let said = "robinhood-agentic: equity quotes publish Sun 20:00 to Fri 20:00 ET";
        let shuts = |drained: &[Update]| {
            drained
                .iter()
                .filter(|u| matches!(u, Update::Shut { reason, provider, .. } if reason == said && *provider == rh))
                .count()
        };
        let quotes = |drained: &[Update]| {
            drained
                .iter()
                .filter(|u| matches!(u, Update::Quote(_)))
                .count()
        };

        let mut feed = open(&hub, &ask(), Some(rh)).expect("served");
        assert_eq!(shuts(&feed.drain()), 1, "shut at the subscribe");
        let mut joiner = open(&hub, &ask(), Some(rh)).expect("joined");
        assert_eq!(shuts(&joiner.drain()), 1, "shut to a joiner");
        ticked(&judged).await;
        let drained = feed.drain();
        assert_eq!((shuts(&drained), quotes(&drained)), (0, 0), "{drained:?}");

        h24.store(true, Ordering::Relaxed);
        let mut drained = Vec::new();
        crate::hub::tests::settle("the day opened", || {
            drained.extend(feed.drain());
            quotes(&drained) > 0
        })
        .await;
        assert_eq!(shuts(&drained), 0);

        h24.store(false, Ordering::Relaxed);
        let mut drained = Vec::new();
        crate::hub::tests::settle("the day closed", || {
            drained.extend(feed.drain());
            shuts(&drained) > 0
        })
        .await;
        ticked(&judged).await;
        drained.extend(feed.drain());
        let tail = drained
            .iter()
            .position(|u| matches!(u, Update::Shut { .. }))
            .expect("shut");
        assert_eq!(shuts(&drained), 1, "one per edge: {drained:?}");
        assert_eq!(quotes(&drained[tail..]), 0, "nothing after it");
        assert!(
            !drained
                .iter()
                .any(|u| matches!(u, Update::Lapsed { .. } | Update::Refused(_))),
            "the hold stays open: {drained:?}"
        );
    }

    /// `p`'s equity plan streaming 15 minutes late.
    fn delayed_equity(hub: &Hub, p: ProviderId) {
        hub.seat_grants(
            p,
            BTreeMap::from([(
                InstrumentClass::Equity,
                Some(crate::hub::grants::ClassGrant {
                    access: Some(Access::Delayed { late_s: 900 }),
                    ..Default::default()
                }),
            )]),
        );
    }

    /// A rerouted feed names the provider now serving it, and that one's delay.
    #[tokio::test]
    async fn a_rerouted_feed_names_who_serves_it_now() {
        let (hub, opened, sender, _) =
            faked(&[taji_tradestation::provider(), taji_massive::provider()]);
        delayed_equity(&hub, taji_massive::provider());
        let mut feed = open(&hub, &ask(), None).expect("served");
        assert_eq!(
            (feed.provider(), feed.delay_s()),
            (taji_tradestation::provider(), None)
        );
        send(&sender, plan_refused());
        assert_eq!(feed.drain(), Vec::new(), "no lapse");
        assert_eq!(
            opens(&opened),
            [taji_tradestation::provider(), taji_massive::provider()]
        );
        assert_eq!(
            (feed.provider(), feed.delay_s()),
            (taji_massive::provider(), Some(900))
        );
        assert_eq!(
            feed.provider_of(&ask().symbols[0]),
            Some(taji_massive::provider())
        );
    }

    /// A live-only stream, delayed feeds otherwise admitted.
    fn live_only() -> Policy {
        Policy {
            live_only: true,
            lagged: true,
            ..Policy::default()
        }
    }

    /// A quote stream refuses a plan streaming quotes late, naming the symbol.
    #[tokio::test]
    async fn a_quote_stream_never_delayed_refuses_a_delayed_plan() {
        let (hub, _, _, _) = faked(&[taji_massive::provider()]);
        delayed_equity(&hub, taji_massive::provider());
        assert!(
            open(&hub, &ask(), None).is_ok(),
            "admitted, last, otherwise"
        );
        let Err(ReadError::NotServed {
            reason, skipped, ..
        }) = hub.stream(&ask(), &live_only())
        else {
            panic!("a delayed plan opened a live-only stream");
        };
        assert_eq!(
            reason,
            "equity:AAPL: only a delayed source streams it; live only"
        );
        assert_eq!(
            skipped[0].reason,
            "your plan streams equity quotes 15 min late; live only"
        );
    }

    /// A reroute passes over a delayed plan and lapses once no live one is left.
    #[tokio::test]
    async fn a_reroute_never_delayed_skips_a_delayed_plan_and_lapses_with_none_left() {
        let (hub, opened, sender, _) = faked(&[
            taji_robinhood::provider(),
            taji_tradestation::provider(),
            taji_massive::provider(),
        ]);
        delayed_equity(&hub, taji_massive::provider());
        let mut feed = hub.stream(&ask(), &live_only()).expect("served live");
        send(&sender, plan_refused());
        assert_eq!(feed.drain(), Vec::new(), "moved");
        assert_eq!(
            (feed.provider(), feed.delay_s()),
            (taji_robinhood::provider(), None)
        );
        send(&sender, plan_refused());
        let drained = feed.drain();
        assert!(
            matches!(&drained[..], [Update::Lapsed { reason, .. }]
                if reason == "equity:AAPL: no live source left after robinhood-agentic (not entitled); live only"),
            "{drained:?}"
        );
        assert_eq!(
            opens(&opened),
            [taji_tradestation::provider(), taji_robinhood::provider()]
        );
    }

    /// A tick its vendor marks delayed lapses a live-only stream, and nothing
    /// after it is heard.
    #[tokio::test]
    async fn a_tick_marked_delayed_lapses_a_stream_never_delayed() {
        let (hub, _, sender, _) = faked(&[taji_tradestation::provider()]);
        let mut feed = hub.stream(&ask(), &live_only()).expect("served");
        let quote = |delayed| {
            TickEvent::Quote(QuoteTick {
                volume: None,
                day: None,
                symbol: "AAPL".into(),
                class: InstrumentClass::Equity,
                provider: taji_tradestation::provider(),
                bid_price: Some(Decimal::ONE),
                ask_price: Some(Decimal::TWO),
                bid_size: None,
                ask_size: None,
                ts_event: None,
                ts_init: 1,
                delayed,
                halted: None,
                session: None,
            })
        };
        for delayed in [Some(false), Some(true), None] {
            send(&sender, quote(delayed));
        }
        let drained = feed.drain();
        assert!(
            matches!(&drained[..], [Update::Quote(_), Update::Lapsed { reason, .. }]
                if reason == "equity:AAPL: tradestation sent a delayed tick; live only"),
            "{drained:?}"
        );
        assert_eq!(feed.recv().await, None);
    }

    #[tokio::test]
    async fn two_consumers_move_onto_one_upstream() {
        let (hub, opened, sender) = two_quoters();
        let mut one = open(&hub, &ask(), None).expect("served");
        let mut two = open(&hub, &ask(), None).expect("served");
        send(&sender, plan_refused());
        assert_eq!(one.drain(), Vec::new());
        assert_eq!(two.drain(), Vec::new());
        assert_eq!(opens(&opened).len(), 2);
        send(&sender, frame(1));
        assert_eq!(rows(&mut one), [1]);
        assert_eq!(rows(&mut two), [1]);
    }

    #[tokio::test]
    async fn a_pinned_stream_its_plan_refuses_ends_refused() {
        let (hub, opened, sender) = two_quoters();
        let mut feed = open(&hub, &ask(), Some(taji_tradestation::provider())).expect("served");
        send(&sender, plan_refused());
        let drained = feed.drain();
        assert!(
            matches!(
                &drained[..],
                [Update::Refused(Missing {
                    error: ReadError::NotServed { .. },
                    ..
                })]
            ),
            "{drained:?}"
        );
        assert_eq!(opens(&opened).len(), 1);
    }

    #[tokio::test]
    async fn every_provider_refusing_ends_in_one_refusal() {
        let (hub, opened, sender) = two_quoters();
        let mut feed = open(&hub, &ask(), None).expect("served");
        send(&sender, plan_refused());
        assert_eq!(feed.drain(), Vec::new());
        send(&sender, plan_refused());
        let drained = feed.drain();
        assert!(
            matches!(
                &drained[..],
                [Update::Refused(Missing {
                    error: ReadError::NotServed { .. },
                    ..
                })]
            ),
            "{drained:?}"
        );
        assert_eq!(opens(&opened).len(), 2);
    }

    #[test]
    fn a_fed_feed_lapses_on_a_plan_refusal() {
        let (tx, mut feed) = Feed::fed(
            DataProduct::Quotes,
            &"equity:AAPL".parse().unwrap(),
            EquitySession::H24,
            taji_tradestation::provider(),
        );
        tx.send(plan_refused()).expect("held");
        let drained = feed.drain();
        assert!(
            matches!(&drained[..], [Update::Lapsed { reason, .. }] if reason == "not entitled"),
            "{drained:?}"
        );
    }

    #[tokio::test]
    async fn databento_is_skipped_for_equity_quotes() {
        let (hub, _, _, _) = faked(&[taji_databento::provider(), taji_tradestation::provider()]);
        crate::hub::tests::databento_plan(&hub, Access::Realtime);
        assert_eq!(
            open(&hub, &ask(), None).expect("served").provider(),
            taji_tradestation::provider()
        );
        assert_eq!(
            skipped(open(&hub, &ask(), Some(taji_databento::provider()))),
            Some(vec![(
                taji_databento::provider(),
                "streams no equity quotes".into()
            )])
        );
    }

    #[tokio::test]
    async fn a_named_unlinked_provider_a_product_nobody_streams_and_a_replay_are_refused() {
        let (hub, _, _, _) = faked(&[taji_tradestation::provider()]);
        assert!(matches!(
            open(&hub, &ask(), Some(taji_alpaca::provider())).err(),
            Some(ReadError::NotLinked { provider, .. }) if provider == taji_alpaca::provider()
        ));
        let news = StreamAsk {
            product: DataProduct::News,
            ..ask()
        };
        assert!(matches!(
            skipped(open(&hub, &news, None)),
            Some(skipped) if skipped[0].0 == taji_tradestation::provider()
        ));
        let replay = worded(DataProduct::Quotes, &[("from", "1")]);
        assert_eq!(
            skipped(open(&hub, &replay, Some(taji_tradestation::provider()))),
            Some(vec![(
                taji_tradestation::provider(),
                "does not take from".into()
            )])
        );
    }

    /// No provider replays a chain, so a live `from` on one is every
    /// provider's `does not take from`, Databento's plan included.
    #[tokio::test]
    async fn a_chain_replay_is_refused_by_every_provider() {
        let (hub, _, _, _) = faked(&[taji_tradestation::provider(), taji_databento::provider()]);
        crate::hub::tests::databento_plan(&hub, Access::Realtime);
        let from = (chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now())
            .timestamp()
            - 600)
            .to_string();
        let replay = worded(DataProduct::Chains, &[("from", &from)]);
        assert_eq!(
            skipped(open(&hub, &replay, None)),
            Some(vec![
                (taji_tradestation::provider(), "does not take from".into()),
                (taji_databento::provider(), "does not take from".into()),
            ])
        );
    }

    /// A replay is Databento's word: an unnamed one skips TradeStation, and
    /// reaches Databento only where its `READS` streams the product, which no
    /// quote does until a plan key measures a session.
    #[tokio::test]
    async fn an_unnamed_replay_skips_tradestation_for_databento() {
        let (hub, _, _, _) = faked(&[taji_tradestation::provider(), taji_databento::provider()]);
        crate::hub::tests::databento_plan(&hub, Access::Realtime);
        let from = (chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now())
            .timestamp()
            - 600)
            .to_string();
        let replay = worded(DataProduct::Quotes, &[("from", &from)]);
        assert_eq!(
            skipped(open(&hub, &replay, None)),
            Some(vec![
                (taji_tradestation::provider(), "does not take from".into()),
                (
                    taji_databento::provider(),
                    "streams no equity quotes".into()
                ),
            ])
        );
    }

    /// Two live chains filtered apart never share an upstream; the same
    /// filter does; a provider not declaring a filter word refuses it by name.
    #[tokio::test]
    async fn a_live_chains_filter_keys_its_upstream() {
        let (hub, opened, _, _) = faked(&[taji_ibkr::provider(), taji_alpaca::provider()]);
        let chain = |right: &str, strike_min: Option<&str>| {
            let mut words = vec![("expiry", "2026-12-18"), ("right", right)];
            words.extend(strike_min.map(|s| ("strike_min", s)));
            worded(DataProduct::Chains, &words)
        };
        let ibkr = Some(taji_ibkr::provider());
        let calls = open(&hub, &chain("call", None), ibkr).expect("served");
        let puts = open(&hub, &chain("put", None), ibkr).expect("served");
        let above = open(&hub, &chain("call", Some("200")), ibkr).expect("served");
        assert_eq!(opened.lock().expect("the opens").len(), 3);
        let again = open(&hub, &chain("call", None), ibkr).expect("served");
        assert_eq!(
            opened.lock().expect("the opens").len(),
            3,
            "the same filter shares one"
        );
        drop((calls, puts, above, again));
        assert_eq!(
            skipped(open(
                &hub,
                &chain("call", None),
                Some(taji_alpaca::provider())
            )),
            Some(vec![(
                taji_alpaca::provider(),
                "does not take expiry".into()
            )])
        );
    }

    /// Delayed IBKR data streams quotes; prints and the book wait for a
    /// real-time plan, refused in its words.
    #[tokio::test]
    async fn ibkr_streams_prints_and_the_book_on_a_realtime_plan_alone() {
        use taji_brokerage::data_request::Access;
        let (hub, _, _, _) = faked(&[taji_ibkr::provider()]);
        let product = |product| StreamAsk { product, ..ask() };
        let plan = |access| {
            hub.seat_grants(
                taji_ibkr::provider(),
                taji_ibkr::source::grants_of(&std::collections::BTreeMap::from([(
                    InstrumentClass::Equity,
                    Some(access),
                )])),
            );
        };
        plan(Access::Delayed { late_s: 900 });
        assert_eq!(
            open(&hub, &ask(), None).expect("served").provider(),
            taji_ibkr::provider()
        );
        for (words, wanted) in [
            ("trades", DataProduct::Trades),
            ("depth", DataProduct::Depth),
        ] {
            assert_eq!(
                skipped(open(&hub, &product(wanted), None)),
                Some(vec![(
                    taji_ibkr::provider(),
                    format!("your plan streams equity 15 min late, and no {words}")
                )])
            );
        }
        plan(Access::Realtime);
        assert!(open(&hub, &product(DataProduct::Trades), None).is_ok());
    }

    /// A lapsed quote upstream reopens on the next ask after its pump sees
    /// the lapse, no minute's wait.
    #[tokio::test]
    async fn a_lapsed_quote_upstream_reopens_on_the_next_ask() {
        use stadium::sim::Marks;

        let (hub, opened, sender, _) = faked(&[taji_tradestation::provider()]);
        let marks = crate::hub::HubMarks::new(hub);
        marks.quote("AAPL");
        assert_eq!(opened.lock().expect("the opens").len(), 1);
        send(&sender, TickEvent::Lapsed("the vendor ended it".into()));
        crate::hub::tests::settle("the pump saw the lapse", || {
            marks.held.lock().unwrap()["AAPL"].pump.is_none()
        })
        .await;
        marks.quote("AAPL");
        assert_eq!(
            opened.lock().expect("the opens").len(),
            2,
            "the next ask reopened"
        );
    }

    /// A lapsed book comes back on its consumer's next ask: the lapse closes
    /// the hold, whose drop frees the upstream's key, so the ask opens a fresh
    /// upstream on the same routing and its rows flow. The hub re-opens
    /// nothing of its own: a consumer that stops asking gets no upstream.
    #[tokio::test]
    async fn a_lapsed_book_reopens_on_its_consumers_next_ask_and_never_unasked() {
        let rh = taji_ibkr::provider();
        let (hub, opened, _, _) = faked(&[rh]);
        // The source's task holds no sender: the slot's is the only one, as a
        // real source's ends with its task.
        let slot: Arc<Slot> = Arc::default();
        let (count, held) = (opened.clone(), slot.clone());
        *hub.ticks.fake.lock().expect("the fake") = Some(Arc::new(move |_, provider, tx| {
            count.lock().expect("the opens").push(provider);
            *held.lock().expect("the slot") = Some(tx);
            Ok(tokio::spawn(std::future::pending::<()>()).abort_handle())
        }));
        let lapse = |slot: &Slot| {
            send(slot, TickEvent::Lapsed("ibkr: feed refused".into()));
            *slot.lock().expect("the slot") = None;
        };
        let depth = StreamAsk {
            product: DataProduct::Depth,
            ..ask()
        };
        let mut book = open(&hub, &depth, Some(rh)).expect("served");
        send(&slot, frame(1));
        // The held stage is a hop.
        tokio::task::yield_now().await;
        assert_eq!(rows(&mut book), [1]);
        lapse(&slot);
        tokio::task::yield_now().await;
        assert!(
            matches!(&book.drain()[..], [Update::Lapsed { reason, .. }] if reason == "ibkr: feed refused")
        );
        assert_eq!(book.recv().await, None, "the lapse ends the hold");
        drop(book);

        let mut again = open(&hub, &depth, Some(rh)).expect("served");
        assert_eq!(opened.lock().expect("the opens").clone(), [rh, rh]);
        send(&slot, frame(2));
        tokio::task::yield_now().await;
        assert_eq!(rows(&mut again), [2], "the book's rows resume");

        lapse(&slot);
        assert_eq!(
            again
                .recv()
                .await
                .map(|u| matches!(u, Update::Lapsed { .. })),
            Some(true)
        );
        drop(again);
        tokio::task::yield_now().await;
        assert_eq!(
            opened.lock().expect("the opens").len(),
            2,
            "nothing re-opens unasked"
        );
        assert!(hub.ticks.open.lock().expect("the map").is_empty());
    }

    /// A lapsed upstream whose first holder is still held is replaced on the
    /// next ask, not joined to read an instant `Lapsed`.
    #[tokio::test]
    async fn a_lapsed_upstream_a_holder_keeps_is_reopened_by_the_next_ask() {
        let rh = taji_ibkr::provider();
        let (hub, opened, _, _) = faked(&[rh]);
        let slot: Arc<Slot> = Arc::default();
        let (count, held) = (opened.clone(), slot.clone());
        *hub.ticks.fake.lock().expect("the fake") = Some(Arc::new(move |_, provider, tx| {
            count.lock().expect("the opens").push(provider);
            *held.lock().expect("the slot") = Some(tx);
            Ok(tokio::spawn(std::future::pending::<()>()).abort_handle())
        }));
        let depth = StreamAsk {
            product: DataProduct::Depth,
            ..ask()
        };
        let first = open(&hub, &depth, Some(rh)).expect("served");
        send(&slot, TickEvent::Lapsed("the source ended".into()));
        *slot.lock().expect("the slot") = None;
        // The held stage is a hop.
        tokio::task::yield_now().await;
        let mut again = open(&hub, &depth, Some(rh)).expect("served");
        assert_eq!(opened.lock().expect("the opens").len(), 2, "reopened");
        send(&slot, frame(1));
        tokio::task::yield_now().await;
        assert_eq!(rows(&mut again), [1], "the fresh upstream flows");
        drop(first);
        assert_eq!(hub.ticks.open.lock().expect("the map").len(), 1);
    }

    /// A word the product does not stream, a session no word names or past
    /// regular on daily bars, a timeframe off bars and bars without one are
    /// each the ask's error, before any source.
    #[tokio::test]
    async fn an_ask_the_stream_does_not_take_is_a_bad_ask() {
        let (hub, opened, _, _) = faked(&[taji_tradestation::provider()]);
        let bad = |ask: StreamAsk| matches!(open(&hub, &ask, None), Err(ReadError::BadAsk { .. }));
        assert!(bad(worded(DataProduct::Depth, &[("session", "regular")])));
        assert!(bad(worded(DataProduct::Quotes, &[("session", "lunch")])));
        assert!(bad(StreamAsk {
            timeframe: Some(Timeframe::Daily),
            ..worded(DataProduct::Bars, &[("session", "extended")])
        }));
        assert!(bad(worded(
            DataProduct::Quotes,
            &[("expiry", "2026-12-18")]
        )));
        assert!(bad(StreamAsk {
            timeframe: Some(Timeframe::OneMinute),
            ..ask()
        }));
        assert!(bad(StreamAsk {
            product: DataProduct::Bars,
            ..ask()
        }));
        assert_eq!(opened.lock().expect("the opens").len(), 0);
    }

    /// SPY's print at `secs` (Unix seconds), its own instant `ts_event`.
    fn spy_trade(secs: i64) -> TickEvent {
        let ns = secs * 1_000_000_000;
        TickEvent::Trade(
            trade_tick(
                (
                    "SPY",
                    InstrumentClass::Equity,
                    taji_tradestation::provider(),
                ),
                (Decimal::ONE, None),
                (Some(ns), ns),
                None,
            )
            .expect("a print"),
        )
    }

    /// One SPY quotes upstream, three holds: each session keeps its own
    /// prints, a quote with no `ts_event` classifies on arrival, a lapse
    /// reaches every hold, and `24h` keeps everything.
    #[tokio::test]
    async fn a_session_keeps_only_its_ticks() {
        let (hub, opened, sender, _) = faked(&[taji_tradestation::provider()]);
        let spy = |session| StreamAsk {
            symbols: vec!["equity:SPY".parse().unwrap()],
            session: Some(session),
            ..worded(DataProduct::Quotes, &[])
        };
        let mut regular = open(&hub, &spy(EquitySession::Regular), None).expect("served");
        let mut extended = open(&hub, &spy(EquitySession::Extended), None).expect("served");
        let mut h24 = open(&hub, &spy(EquitySession::H24), None).expect("served");
        assert_eq!(opens(&opened).len(), 1);
        assert_eq!(
            hub.ticks
                .streaming(InstrumentClass::Equity, DataProduct::Quotes),
            [(taji_tradestation::provider(), "SPY".to_string())]
        );

        // 2026-09-15 15:59:59, 18:16 and 21:00 ET.
        let (close, evening, night) = (1_789_502_399, 1_789_510_560, 1_789_520_400);
        for secs in [close, evening, night] {
            send(&sender, spy_trade(secs));
        }
        let arrived = quote_tick(
            (
                "SPY",
                InstrumentClass::Equity,
                taji_tradestation::provider(),
            ),
            [Some(Decimal::ONE), None, None, None],
            (None, night * 1_000_000_000),
            None,
        )
        .expect("a quote");
        send(&sender, TickEvent::Quote(arrived));
        send(&sender, TickEvent::Lapsed("the vendor ended it".into()));

        let seen = |feed: &mut Feed| -> Vec<String> {
            feed.drain()
                .into_iter()
                .map(|update| match update {
                    Update::Trade(t) => format!("trade {}", t.ts_event.unwrap() / 1_000_000_000),
                    Update::Quote(_) => "quote".into(),
                    Update::Lapsed { .. } => "lapsed".into(),
                    other => format!("{other:?}"),
                })
                .collect()
        };
        let trade = |secs: i64| format!("trade {secs}");
        assert_eq!(seen(&mut regular), [trade(close), "lapsed".into()]);
        assert_eq!(
            seen(&mut extended),
            [trade(close), trade(evening), "lapsed".into()]
        );
        let all = [
            trade(close),
            trade(evening),
            trade(night),
            "quote".into(),
            "lapsed".into(),
        ];
        assert_eq!(seen(&mut h24), all);
    }

    /// A session is an equity's: a future streams every session it trades,
    /// so one asked `regular` opens as any other.
    #[tokio::test]
    async fn a_session_on_a_future_is_ignored() {
        let (hub, opened, _, _) = faked(&[taji_tradestation::provider()]);
        let es = Subject::of_row(InstrumentClass::Future, "ESZ26").expect("a future");
        let ask = StreamAsk {
            symbols: vec![es],
            session: Some(EquitySession::Regular),
            ..worded(DataProduct::Quotes, &[])
        };
        open(&hub, &ask, None).expect("ESZ26 served");
        assert_eq!(opens(&opened).len(), 1);
    }

    /// An index's or option's quote after its close is its closing state and
    /// streams: 17:00 ET quotes of $SPX and an SPXW put are kept, stamped or
    /// classified on arrival.
    #[tokio::test]
    async fn a_one_session_quote_after_the_close_is_kept() {
        // 2026-09-15 17:00 ET.
        let five = 1_789_506_000_i64 * 1_000_000_000;
        for (text, class) in [
            ("index:$SPX", InstrumentClass::Index),
            ("option:SPXW261016P05000000", InstrumentClass::Option),
        ] {
            let (hub, _, sender, _) = faked(&[taji_tradestation::provider()]);
            let ask = StreamAsk {
                symbols: vec![text.parse().unwrap()],
                ..worded(DataProduct::Quotes, &[])
            };
            let mut feed = open(&hub, &ask, None).expect(text);
            for stamp in [(Some(five), five), (None, five)] {
                let quote = quote_tick(
                    (text, class, taji_tradestation::provider()),
                    [Some(Decimal::ONE), None, None, None],
                    stamp,
                    None,
                )
                .expect("a quote");
                send(&sender, TickEvent::Quote(quote));
            }
            let quotes = feed
                .drain()
                .into_iter()
                .filter(|update| matches!(update, Update::Quote(_)))
                .count();
            assert_eq!(quotes, 2, "{text}");
        }
    }

    /// A chain stream's underlying is judged before any source opens: an
    /// option's is the ask's error, and `index:SPX` and `index:$SPX` are
    /// TradeStation's `$SPX.X`.
    #[tokio::test]
    async fn a_chain_streams_underlying_is_judged_before_it_opens() {
        let (hub, opened, _, _) = faked(&[taji_tradestation::provider()]);
        let chain = |item: &str| StreamAsk {
            symbols: vec![item.parse().unwrap()],
            ..worded(DataProduct::Chains, &[])
        };
        assert!(matches!(
            open(&hub, &chain("option:AAPL261218C00330000"), None),
            Err(ReadError::BadAsk { .. })
        ));
        assert_eq!(opened.lock().expect("the opens").len(), 0);
        let asked: Arc<Mutex<Vec<TickAsk>>> = Arc::default();
        let held = asked.clone();
        // A source's task holds its sender while it streams.
        let senders = Mutex::new(Vec::new());
        *hub.ticks.fake.lock().expect("the fake") = Some(Arc::new(move |ask, _, tx| {
            held.lock().expect("the asks").push(ask.clone());
            senders.lock().expect("the senders").push(tx);
            Ok(tokio::spawn(std::future::pending::<()>()).abort_handle())
        }));
        let _feeds =
            ["index:SPX", "index:$SPX"].map(|item| open(&hub, &chain(item), None).expect("served"));
        let urls: Vec<String> = asked
            .lock()
            .expect("the asks")
            .iter()
            .map(|ask| taji_tradestation::source::chain_url(ask).expect("spelled"))
            .collect();
        let spx = taji_tradestation::quotes::chain_stream_url("$SPX.X", None, None, (None, None));
        // Both spell the one index: one upstream, shared.
        assert_eq!(urls, [spx]);
    }

    /// No caller needs a backfill yet, so `since_utc` is refused, not ignored.
    #[tokio::test]
    async fn a_since_utc_is_a_bad_ask() {
        let (hub, opened, _, _) = faked(&[taji_tradestation::provider()]);
        let since = StreamAsk {
            since_utc: Some(1),
            ..ask()
        };
        assert!(matches!(
            open(&hub, &since, None),
            Err(ReadError::BadAsk { .. })
        ));
        assert_eq!(opened.lock().expect("the opens").len(), 0);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn source_ticks_reach_a_registered_source() {
        use crate::hub::tests::reached::{REACHED, reached_hub};
        let (hub, p) = reached_hub();
        let (tx, mut rx) = tick_channel(TICK_DEPTH);
        let ask = TickAsk {
            class: InstrumentClass::Equity,
            product: DataProduct::Quotes,
            asked: "equity:AAPL".parse().unwrap(),
            from: None,
            expiry: None,
            right: None,
            strike_min: None,
            strike_max: None,
            words: Default::default(),
            session: EquitySession::Regular,
        };
        hub.source_ticks(&ask, p, tx).expect("opened");
        assert!(
            matches!(rx.try_recv(), Ok(TickEvent::Lapsed(why)) if why == REACHED.id),
            "the source's own tick"
        );
    }

    #[tokio::test]
    async fn an_unpinned_quote_stream_opens_past_a_source_that_cannot_spell_it() {
        use crate::hub::plugin::{Cx, Facts, Seated, Source};
        use crate::hub::products::Span;
        static FIRST: Facts = Facts {
            id: "first-q",
            reads: &[(InstrumentClass::Equity, DataProduct::Quotes, Span::Live)],
            ..Facts::NONE
        };
        static SECOND: Facts = Facts {
            id: "second-q",
            reads: &[(InstrumentClass::Equity, DataProduct::Quotes, Span::Live)],
            ..Facts::NONE
        };
        struct QuoteOnly(&'static Facts);
        #[async_trait::async_trait]
        impl Source for QuoteOnly {
            fn facts(&self) -> &'static Facts {
                self.0
            }
            fn seat(&self, _: &Cx) -> Option<Seated> {
                Some(Seated {
                    history: None,
                    live: None,
                    kept: true,
                })
            }
            async fn probe(&self, _: &Cx) -> Option<crate::hub::plugin::Plan> {
                None
            }
            async fn read(
                &self,
                _: &Cx,
                _: &taji_plugin::vendor::Unit,
            ) -> Result<serde_json::Value, VendorError> {
                unreachable!()
            }
        }
        let make = |f: &'static Facts| -> Arc<dyn Fn() -> Arc<dyn Source> + Send + Sync> {
            Arc::new(move || Arc::new(QuoteOnly(f)) as _)
        };
        let mut vendors = crate::hub::Vendors::default();
        vendors
            .add(vec![make(&FIRST), make(&SECOND)], Vec::new(), Vec::new())
            .expect("registered");
        let first = ProviderId::from_wire(FIRST.id).expect("first");
        let second = ProviderId::from_wire(SECOND.id).expect("second");
        let hub = Hub::sourced(
            vec![
                (first, FakeStream::new() as _),
                (second, FakeStream::new() as _),
            ],
            vendors.seat().0,
            tokio::runtime::Handle::current(),
            crate::hub::store::Store::temp(),
        );
        hub.reseat(first);
        hub.reseat(second);
        let opened: Opens = Arc::default();
        let count = opened.clone();
        *hub.ticks.fake.lock().expect("the fake") = Some(Arc::new(move |_, provider, _| {
            count.lock().expect("the opens").push(provider);
            if provider == first {
                return Err(TradingError::NoSource("first-q spells no AAPL".into()));
            }
            Ok(tokio::spawn(std::future::pending::<()>()).abort_handle())
        }));
        let feed = open(&hub, &ask(), None).expect("fell to second");
        assert_eq!(feed.provider(), second);
        assert_eq!(*opened.lock().expect("the opens"), [first, second]);
        let refused = open(&hub, &ask(), Some(first));
        assert!(matches!(
            refused,
            Err(ReadError::Vendor { provider, ref reason, .. })
                if provider == first && reason.contains("spells no AAPL")
        ));
    }

    /// A source of `facts` whose reads are never made.
    struct Relay(&'static crate::hub::plugin::Facts);

    #[async_trait::async_trait]
    impl crate::hub::plugin::Source for Relay {
        fn facts(&self) -> &'static crate::hub::plugin::Facts {
            self.0
        }
        fn seat(&self, _: &crate::hub::plugin::Cx) -> Option<crate::hub::plugin::Seated> {
            Some(crate::hub::plugin::Seated {
                history: None,
                live: None,
                kept: true,
            })
        }
        async fn probe(&self, _: &crate::hub::plugin::Cx) -> Option<crate::hub::plugin::Plan> {
            None
        }
        async fn read(
            &self,
            _: &crate::hub::plugin::Cx,
            _: &taji_plugin::vendor::Unit,
        ) -> Result<serde_json::Value, VendorError> {
            unreachable!()
        }
    }

    /// The delay a dry-run stream of AAPL's depth, pinned to `derived`, states
    /// over a hub linked to `inputs` (serving trades) and `derived`.
    fn depth_delay(
        inputs: &'static crate::hub::plugin::Facts,
        derived: &'static crate::hub::plugin::Facts,
    ) -> Option<i64> {
        let make = |f: &'static crate::hub::plugin::Facts| -> Arc<
            dyn Fn() -> Arc<dyn crate::hub::plugin::Source> + Send + Sync,
        > { Arc::new(move || Arc::new(Relay(f)) as _) };
        let mut vendors = crate::hub::Vendors::default();
        vendors
            .add(vec![make(inputs), make(derived)], Vec::new(), Vec::new())
            .expect("registered");
        let inputs = ProviderId::from_wire(inputs.id).expect("inputs");
        let derived = ProviderId::from_wire(derived.id).expect("derived");
        let hub = Hub::sourced(
            vec![
                (inputs, FakeStream::new() as _),
                (derived, FakeStream::new() as _),
            ],
            vendors.seat().0,
            tokio::runtime::Handle::current(),
            crate::hub::store::Store::temp(),
        );
        hub.reseat(inputs);
        hub.reseat(derived);
        let feed = hub
            .stream(
                &StreamAsk {
                    product: DataProduct::Depth,
                    ..ask()
                },
                &Policy {
                    provider: Some(derived),
                    lagged: true,
                    dry_run: true,
                    ..Policy::default()
                },
            )
            .expect("opened");
        feed.delay_s()
    }

    /// A process source's depth, itself real-time, over a trades source of
    /// `$inputs`' access, deriving from `$derives`.
    macro_rules! depth_over {
        ($inputs:literal, $derived:literal, $access:expr, $derives:expr) => {{
            use crate::hub::plugin::Facts;
            use crate::hub::products::Span;
            static INPUTS: Facts = Facts {
                id: $inputs,
                reads: &[(InstrumentClass::Equity, DataProduct::Trades, Span::Live)],
                live_access: &[(InstrumentClass::Equity, DataProduct::Trades, $access)],
                ..Facts::NONE
            };
            static DERIVED: Facts = Facts {
                id: $derived,
                reads: &[(InstrumentClass::Equity, DataProduct::Depth, Span::Live)],
                live_access: &[(
                    InstrumentClass::Equity,
                    DataProduct::Depth,
                    Access::Realtime,
                )],
                derives_from: $derives,
                process: true,
                ..Facts::NONE
            };
            depth_delay(&INPUTS, &DERIVED)
        }};
    }

    #[tokio::test]
    async fn a_process_sources_stream_is_as_late_as_the_core_product_it_derives_from() {
        assert_eq!(
            depth_over!(
                "late-prints",
                "derived",
                Access::Delayed { late_s: 900 },
                &[DataProduct::Trades]
            ),
            Some(900)
        );
    }

    #[tokio::test]
    async fn a_process_sources_stream_over_a_realtime_input_states_no_delay() {
        assert_eq!(
            depth_over!(
                "live-prints",
                "derived-live",
                Access::Realtime,
                &[DataProduct::Trades]
            ),
            None
        );
    }

    #[tokio::test]
    async fn a_process_source_deriving_from_nothing_states_its_declared_access_alone() {
        assert_eq!(
            depth_over!(
                "late-prints-2",
                "derived-none",
                Access::Delayed { late_s: 900 },
                &[]
            ),
            None
        );
    }

    /// A process source's live quotes serve a `live_only` stream (the
    /// recorder's), and are refused one an order acts on (an exit's).
    #[tokio::test]
    async fn a_process_source_feeds_a_live_only_stream_and_none_an_order_acts_on() {
        use crate::hub::plugin::Facts;
        use crate::hub::products::Span;
        static PROCESS: Facts = Facts {
            id: "process-quotes",
            reads: &[(InstrumentClass::Equity, DataProduct::Quotes, Span::Live)],
            live_access: &[(
                InstrumentClass::Equity,
                DataProduct::Quotes,
                Access::Realtime,
            )],
            process: true,
            ..Facts::NONE
        };
        let mut vendors = crate::hub::Vendors::default();
        let source: Arc<dyn Fn() -> Arc<dyn crate::hub::plugin::Source> + Send + Sync> =
            Arc::new(|| Arc::new(Relay(&PROCESS)) as _);
        vendors
            .add(vec![source], Vec::new(), Vec::new())
            .expect("registered");
        let process = ProviderId::from_wire(PROCESS.id).expect("registered");
        let hub = Hub::sourced(
            vec![(process, FakeStream::new() as _)],
            vendors.seat().0,
            tokio::runtime::Handle::current(),
            crate::hub::store::Store::temp(),
        );
        hub.reseat(process);
        let aapl: Subject = "equity:AAPL".parse().unwrap();
        let live = Policy {
            live_only: true,
            dry_run: true,
            ..Policy::default()
        };
        let feed = hub.stream(&ask(), &live).expect("a live-only stream");
        assert_eq!(feed.provider_of(&aapl), Some(process));
        let refused = hub.stream(&ask(), &Policy { acts: true, ..live });
        let Err(why) = refused else {
            panic!("an acting stream opened on a plugin's process");
        };
        assert!(
            format!("{why:?}").contains("a plugin's process feeds no stream an order acts on"),
            "{why:?}"
        );
    }

    /// A hub whose faked provider sends its depth order by order.
    fn by_order() -> (Arc<Hub>, ProviderId, Arc<Slot>, Arc<AtomicBool>) {
        let rh = taji_ibkr::provider();
        let (hub, _, sender, gone) = faked(&[rh]);
        hub.ticks.by_order.store(true, Ordering::SeqCst);
        (hub, rh, sender, gone)
    }

    fn depth() -> StreamAsk {
        StreamAsk {
            product: DataProduct::Depth,
            ..ask()
        }
    }

    fn order(
        action: taji_plugin::vendor::OrderAction,
        id: u64,
        bid: bool,
        price: i64,
        size: i64,
        last: bool,
    ) -> taji_plugin::vendor::OrderEvent {
        taji_plugin::vendor::OrderEvent {
            ts_event: 1,
            action,
            order_id: id,
            bid,
            price: Decimal::from(price),
            size: Decimal::from(size),
            last,
        }
    }

    /// `events` sent as the provider sends them, then one frame passed.
    async fn orders(sender: &Slot, events: &[taji_plugin::vendor::OrderEvent]) {
        let tx = sender.lock().expect("the slot").clone().expect("opened");
        for event in events {
            tx.order(*event).await.expect("a book attached");
        }
        tokio::time::sleep(book::FRAME + std::time::Duration::from_millis(1)).await;
    }

    /// `(side, price, size, count, peak)` of a book's row.
    type Level = (String, Decimal, Decimal, i64, Option<Decimal>);

    /// Each drained book's rows.
    fn books(feed: &mut Feed) -> Vec<Vec<Level>> {
        use arrow::array::{AsArray, Decimal128Array};
        use arrow::datatypes::Int64Type;
        let dec = |b: &RecordBatch, name, i| {
            let col = b.column_by_name(name).expect(name);
            let col = col.as_any().downcast_ref::<Decimal128Array>().expect(name);
            taji_brokerage::read::dec_at(col, i)
        };
        feed.drain()
            .into_iter()
            .filter_map(|update| match update {
                Update::Batch { batch, .. } => Some(batch),
                _ => None,
            })
            .map(|b| {
                let side = b.column_by_name("side").expect("side").as_string::<i32>();
                let count = b
                    .column_by_name("count")
                    .expect("count")
                    .as_primitive::<Int64Type>();
                (0..b.num_rows())
                    .map(|i| {
                        (
                            side.value(i).to_string(),
                            dec(&b, "price", i).expect("price"),
                            dec(&b, "size", i).expect("size"),
                            count.value(i),
                            dec(&b, "peak", i),
                        )
                    })
                    .collect()
            })
            .collect()
    }

    fn level(side: &str, price: i64, size: i64, count: i64, peak: i64) -> Level {
        (
            side.to_string(),
            Decimal::from(price),
            Decimal::from(size),
            count,
            Some(Decimal::from(peak)),
        )
    }

    /// A held book's row: its peak null.
    fn restated(side: &str, price: i64, size: i64, count: i64) -> Level {
        (
            side.to_string(),
            Decimal::from(price),
            Decimal::from(size),
            count,
            None,
        )
    }

    /// A by-level book of AAPL as a provider sends it: each `(side, price,
    /// size)` a row of one order, stamped `ts_event` by the vendor and
    /// received at `ts_init`.
    fn book_at(ts_event: i64, ts_init: i64, rows: &[(&str, i64, i64)]) -> TickEvent {
        use taji_brokerage::reference::depth;
        let rows: Vec<depth::Row> = rows
            .iter()
            .enumerate()
            .map(|(level, &(side, price, size))| depth::Row {
                symbol: "AAPL".into(),
                ts_event,
                ts_init,
                side: Some(side.into()),
                level: level as i64,
                price: Some(Decimal::from(price)),
                size: Some(Decimal::from(size)),
                count: Some(1),
                ..Default::default()
            })
            .collect();
        TickEvent::Batch(depth::to_batch(&rows).expect("depth rows"))
    }

    /// A hub whose faked provider sends its depth level by level, and it.
    fn by_level() -> (Arc<Hub>, ProviderId, Arc<Slot>) {
        let rh = taji_ibkr::provider();
        let (hub, _, sender, _) = faked(&[rh]);
        (hub, rh, sender)
    }

    /// One held stage's tick passed.
    async fn a_second() {
        tokio::time::sleep(std::time::Duration::from_millis(1_001)).await;
    }

    /// Each drained book's `(ts_init, confirmed, feed)` of its first row: every row's alike.
    fn marks(feed: &mut Feed) -> Vec<(i64, Option<i64>, Option<String>)> {
        use arrow::array::{Array, AsArray};
        use arrow::datatypes::Int64Type;
        feed.drain()
            .into_iter()
            .filter_map(|update| match update {
                Update::Batch { batch, .. } if batch.num_rows() > 0 => Some(batch),
                _ => None,
            })
            .map(|b| {
                let confirmed = b.column_by_name("confirmed").expect("confirmed");
                let confirmed = confirmed.as_primitive::<Int64Type>();
                let word = b.column_by_name("feed").expect("feed");
                let word = word.as_string::<i32>();
                (
                    inits(&b)[0],
                    confirmed.is_valid(0).then(|| confirmed.value(0)),
                    word.is_valid(0).then(|| word.value(0).to_string()),
                )
            })
            .collect()
    }

    /// The provider heard its vendor at `at`.
    fn hear(sender: &Slot, at: i64) {
        sender
            .lock()
            .expect("the slot")
            .as_ref()
            .expect("opened")
            .hear(at);
    }

    #[tokio::test(start_paused = true)]
    async fn a_frame_is_confirmed_at_its_receipt() {
        let (hub, rh, sender) = by_level();
        let mut feed = open(&hub, &depth(), Some(rh)).expect("served");
        send(&sender, book_at(1, 7, &[("bid", 100, 5)]));
        tokio::task::yield_now().await;
        assert_eq!(marks(&mut feed), [(7, Some(7), None)]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_frame_two_seconds_late_is_behind() {
        let (hub, rh, sender) = by_level();
        let mut feed = open(&hub, &depth(), Some(rh)).expect("served");
        let late = held::BEHIND_NS;
        for (ts_event, ts_init) in [(1, 1 + late), (1, 2 + late), (10 * late, 10 * late)] {
            send(&sender, book_at(ts_event, ts_init, &[("bid", 100, 5)]));
        }
        tokio::task::yield_now().await;
        let feeds: Vec<_> = marks(&mut feed).into_iter().map(|m| m.2).collect();
        assert_eq!(
            feeds,
            [None, Some("behind".into()), None],
            "2 s late is not behind, over it is; a source stamping its own receipt never is"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_silent_source_is_stale_at_5_s_and_lost_at_15_s_from_its_last_message() {
        let sleep = |ms| tokio::time::sleep(std::time::Duration::from_millis(ms));
        let (hub, rh, sender) = by_level();
        let mut feed = open(&hub, &depth(), Some(rh)).expect("served");
        send(&sender, book_at(1, 2, &[("bid", 100, 5)]));
        hear(&sender, 42);
        sleep(4_500).await;
        assert_eq!(marks(&mut feed), [(2, Some(2), None)], "live under 5 s");
        sleep(2_000).await;
        let stale = marks(&mut feed);
        assert_eq!(
            stale
                .iter()
                .map(|m| (m.1, m.2.as_deref()))
                .collect::<Vec<_>>(),
            [(Some(42), Some("stale"))],
            "stale, confirmed at the last message"
        );
        assert!(stale[0].0 > 2, "restated now");
        sleep(8_000).await;
        assert_eq!(marks(&mut feed), [], "said once");
        sleep(2_000).await;
        let lost: Vec<_> = marks(&mut feed).into_iter().map(|m| (m.1, m.2)).collect();
        assert_eq!(lost, [(Some(42), Some("lost".into()))]);
        send(&sender, book_at(30, 31, &[("bid", 100, 6)]));
        tokio::task::yield_now().await;
        assert_eq!(
            marks(&mut feed),
            [(31, Some(31), None)],
            "a real frame is live"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_quiet_book_whose_source_still_speaks_is_never_stale() {
        let (hub, rh, sender) = by_level();
        let mut feed = open(&hub, &depth(), Some(rh)).expect("served");
        send(&sender, book_at(1, 2, &[("bid", 100, 5)]));
        for at in 3..30 {
            hear(&sender, at);
            a_second().await;
        }
        assert_eq!(marks(&mut feed), [(2, Some(2), None)]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_source_that_never_heard_is_never_stale() {
        let (hub, rh, sender) = by_level();
        let mut feed = open(&hub, &depth(), Some(rh)).expect("served");
        send(&sender, book_at(1, 2, &[("bid", 100, 5)]));
        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        assert_eq!(marks(&mut feed), [(2, Some(2), None)]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_held_frame_states_no_pulled_row_peak_or_refill() {
        use arrow::array::Array;
        use taji_brokerage::reference::depth;
        let (hub, rh, sender) = by_level();
        let mut first = open(&hub, &depth(), Some(rh)).expect("served");
        let row = |level, price: i64, size: i64, peak: i64| depth::Row {
            symbol: "AAPL".into(),
            ts_event: 1,
            ts_init: 2,
            side: Some("bid".into()),
            level,
            price: Some(Decimal::from(price)),
            size: Some(Decimal::from(size)),
            count: Some(1),
            peak: Some(Decimal::from(peak)),
            refilled: Some(Decimal::from(2)),
            ..Default::default()
        };
        let sliced = depth::to_batch(&[row(0, 100, 5, 7), row(1, 99, 0, 3)]).expect("rows");
        send(&sender, TickEvent::Batch(sliced));
        a_second().await;
        assert_eq!(books(&mut first).len(), 1);
        let mut joiner = open(&hub, &depth(), Some(rh)).expect("served");
        a_second().await;
        let got: Vec<_> = joiner
            .drain()
            .into_iter()
            .filter_map(|update| match update {
                Update::Batch { batch, .. } => Some(batch),
                _ => None,
            })
            .collect();
        assert_eq!(got.len(), 1);
        let b = &got[0];
        assert_eq!(b.num_rows(), 1, "no pulled row");
        for name in ["peak", "refilled"] {
            assert!(b.column_by_name(name).expect(name).is_null(0), "{name}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_shut_drops_the_held_book() {
        let (hub, rh, sender) = by_level();
        let mut first = open(&hub, &depth(), Some(rh)).expect("served");
        send(&sender, book_at(1, 2, &[("bid", 100, 5)]));
        send(&sender, TickEvent::Shut("the venue closed".into()));
        a_second().await;
        assert_eq!(books(&mut first).len(), 1);
        let mut joiner = open(&hub, &depth(), Some(rh)).expect("served");
        a_second().await;
        assert_eq!(books(&mut joiner), Vec::<Vec<Level>>::new());
    }

    #[tokio::test(start_paused = true)]
    async fn no_book_follows_a_shut_until_its_orders_resume() {
        use taji_plugin::vendor::OrderAction::{Add, Clear, Gap};
        let (hub, rh, sender, _) = by_order();
        let mut first = open(&hub, &depth(), Some(rh)).expect("served");
        orders(
            &sender,
            &[
                order(Clear, 0, false, 0, 0, false),
                order(Add, 1, true, 100, 5, true),
            ],
        )
        .await;
        let tx = sender.lock().expect("the slot").clone().expect("opened");
        tx.order(order(Add, 2, true, 99, 1, true))
            .await
            .expect("a book attached");
        tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        send(&sender, TickEvent::Shut("the venue closed".into()));
        orders(&sender, &[order(Gap, 0, false, 0, 0, false)]).await;
        tokio::time::sleep(book::FRAME * 3).await;
        a_second().await;
        let got = first.drain();
        let shut = got
            .iter()
            .position(|u| matches!(u, Update::Shut { .. }))
            .expect("the shut");
        assert!(
            !got[shut..]
                .iter()
                .any(|u| matches!(u, Update::Batch { .. })),
            "a book after the shut"
        );
        let mut joiner = open(&hub, &depth(), Some(rh)).expect("served");
        a_second().await;
        assert_eq!(books(&mut joiner), Vec::<Vec<Level>>::new());
        orders(
            &sender,
            &[
                order(Clear, 0, false, 0, 0, false),
                order(Add, 3, true, 98, 2, true),
            ],
        )
        .await;
        a_second().await;
        assert_eq!(books(&mut first), [vec![level("bid", 98, 2, 1, 2)]]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_consumer_joining_mid_resync_gets_the_last_whole_book() {
        use taji_plugin::vendor::OrderAction::{Add, Clear};
        let (hub, rh, sender, _) = by_order();
        let mut first = open(&hub, &depth(), Some(rh)).expect("served");
        orders(
            &sender,
            &[
                order(Clear, 0, false, 0, 0, false),
                order(Add, 1, true, 100, 5, true),
            ],
        )
        .await;
        assert_eq!(books(&mut first), [vec![level("bid", 100, 5, 1, 5)]]);
        orders(
            &sender,
            &[
                order(Clear, 0, false, 0, 0, false),
                order(Add, 2, true, 99, 1, false),
            ],
        )
        .await;
        let mut joiner = open(&hub, &depth(), Some(rh)).expect("served");
        a_second().await;
        assert_eq!(books(&mut joiner), [vec![restated("bid", 100, 5, 1)]]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_consumer_joining_a_quiet_book_gets_it() {
        let (hub, rh, sender) = by_level();
        let mut first = open(&hub, &depth(), Some(rh)).expect("served");
        send(&sender, book_at(1, 2, &[("bid", 100, 5), ("ask", 101, 4)]));
        a_second().await;
        assert_eq!(books(&mut first).len(), 1);
        let mut joiner = open(&hub, &depth(), Some(rh)).expect("served");
        a_second().await;
        assert_eq!(
            books(&mut joiner),
            [vec![restated("bid", 100, 5, 1), restated("ask", 101, 4, 1)]]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn order_events_reach_a_feed_as_whole_books() {
        use taji_plugin::vendor::OrderAction::{Add, Clear, Modify, Remove};
        let (hub, rh, sender, _) = by_order();
        let mut feed = open(&hub, &depth(), Some(rh)).expect("served");
        orders(
            &sender,
            &[
                order(Clear, 0, false, 0, 0, false),
                order(Add, 1, true, 100, 5, false),
                order(Add, 2, true, 100, 3, false),
                order(Add, 3, false, 101, 4, true),
            ],
        )
        .await;
        assert_eq!(
            books(&mut feed),
            [vec![level("bid", 100, 8, 2, 8), level("ask", 101, 4, 1, 4)]]
        );
        orders(
            &sender,
            &[
                order(Modify, 3, false, 102, 6, false),
                order(Remove, 2, true, 0, 0, true),
            ],
        )
        .await;
        assert_eq!(
            books(&mut feed),
            [vec![
                level("bid", 100, 5, 1, 8),
                level("ask", 102, 6, 1, 6),
                level("ask", 101, 0, 0, 4),
            ]]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn no_book_goes_out_before_its_clear() {
        use taji_plugin::vendor::OrderAction::{Add, Clear};
        let (hub, rh, sender, _) = by_order();
        let mut feed = open(&hub, &depth(), Some(rh)).expect("served");
        orders(&sender, &[order(Add, 1, true, 100, 5, true)]).await;
        assert_eq!(books(&mut feed), Vec::<Vec<Level>>::new());
        orders(
            &sender,
            &[
                order(Clear, 0, false, 0, 0, false),
                order(Add, 2, true, 99, 1, true),
            ],
        )
        .await;
        assert_eq!(books(&mut feed), [vec![level("bid", 99, 1, 1, 1)]]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_three_thousand_row_book_arrives_whole() {
        use taji_plugin::vendor::OrderAction::{Add, Clear};
        let (hub, rh, sender, _) = by_order();
        let mut feed = open(&hub, &depth(), Some(rh)).expect("served");
        let mut events = vec![order(Clear, 0, false, 0, 0, false)];
        events.extend((1..=3_000).map(|p| order(Add, p, p <= 1_500, p as i64, 1, p == 3_000)));
        orders(&sender, &events).await;
        let got = books(&mut feed);
        assert_eq!(got.len(), 1);
        let book = &got[0];
        assert_eq!(book.len(), 3_000);
        assert_eq!(book[0], level("bid", 1_500, 1, 1, 1));
        assert_eq!(book[1_499], level("bid", 1, 1, 1, 1));
        assert_eq!(book[1_500], level("ask", 1_501, 1, 1, 1));
        assert_eq!(book[2_999], level("ask", 3_000, 1, 1, 1));
    }

    #[tokio::test(start_paused = true)]
    async fn a_joiner_on_a_quiet_book_gets_it_within_a_second() {
        use taji_plugin::vendor::OrderAction::{Add, Clear};
        let (hub, rh, sender, _) = by_order();
        let mut first = open(&hub, &depth(), Some(rh)).expect("served");
        orders(
            &sender,
            &[
                order(Clear, 0, false, 0, 0, false),
                order(Add, 1, true, 100, 5, true),
            ],
        )
        .await;
        let book = vec![level("bid", 100, 5, 1, 5)];
        assert_eq!(books(&mut first), std::slice::from_ref(&book));
        orders(&sender, &[]).await;
        assert_eq!(books(&mut first), Vec::<Vec<Level>>::new(), "quiet");
        let mut second = open(&hub, &depth(), Some(rh)).expect("served");
        a_second().await;
        assert_eq!(books(&mut second), [vec![restated("bid", 100, 5, 1)]]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_joiner_replacing_a_leaver_in_one_tick_gets_the_quiet_book() {
        use taji_plugin::vendor::OrderAction::{Add, Clear};
        let (hub, rh, sender, _) = by_order();
        let mut held = open(&hub, &depth(), Some(rh)).expect("served");
        let leaver = open(&hub, &depth(), Some(rh)).expect("served");
        orders(
            &sender,
            &[
                order(Clear, 0, false, 0, 0, false),
                order(Add, 1, true, 100, 5, true),
            ],
        )
        .await;
        let book = vec![level("bid", 100, 5, 1, 5)];
        assert_eq!(books(&mut held), std::slice::from_ref(&book));
        orders(&sender, &[]).await;
        drop(leaver);
        let mut joiner = open(&hub, &depth(), Some(rh)).expect("served");
        a_second().await;
        assert_eq!(books(&mut joiner), [vec![restated("bid", 100, 5, 1)]]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_by_order_providers_lapse_reaches_the_consumer() {
        let (hub, rh, sender, _) = by_order();
        let mut feed = open(&hub, &depth(), Some(rh)).expect("served");
        send(&sender, TickEvent::Lapsed("the venue hung up".into()));
        assert!(
            matches!(feed.recv().await, Some(Update::Lapsed { reason, .. }) if reason == "the venue hung up")
        );
    }

    #[tokio::test(start_paused = true)]
    async fn the_last_consumer_of_a_book_dropped_aborts_its_provider() {
        let (hub, rh, sender, gone) = by_order();
        let feed = open(&hub, &depth(), Some(rh)).expect("served");
        *sender.lock().expect("the slot") = None;
        drop(feed);
        crate::hub::tests::settle("the provider aborted", || gone.load(Ordering::SeqCst)).await;
        assert!(hub.ticks.open.lock().expect("the map").is_empty());
    }

    /// A live chain keys on its underlying under the option class, option
    /// prints on the contract under it, statistics on the underlying's own
    /// class; a class cap counts each apart.
    #[tokio::test]
    async fn rh5_holds_key_by_class() {
        use crate::hub::plugin::Facts;
        use crate::hub::products::Span;
        use InstrumentClass::{Equity, Option as Opt};
        static FACTS: Facts = Facts {
            id: "rh5-holds",
            reads: &[
                (Opt, DataProduct::Chains, Span::Live),
                (Opt, DataProduct::Trades, Span::Live),
                (Equity, DataProduct::Statistics, Span::Live),
            ],
            words: &[(DataProduct::Chains, Span::Live, "expiry")],
            class_capacity: &[
                (Opt, DataProduct::Trades, 70),
                (Equity, DataProduct::Statistics, 1),
            ],
            ..Facts::NONE
        };
        crate::hub::plugin::admit(&[&FACTS]).expect("admitted");
        let id = ProviderId::register(FACTS.id).expect("an id");
        let (hub, _, _, _) = faked(&[id]);
        let ask = |product, item: &str, words: &[(&str, &str)]| StreamAsk {
            symbols: vec![item.parse().unwrap()],
            ..worded(product, words)
        };
        let _holds = [
            ask(
                DataProduct::Chains,
                "equity:SPY",
                &[("expiry", "2026-12-24")],
            ),
            ask(DataProduct::Trades, "option:SPY261224C00500000", &[]),
            ask(DataProduct::Statistics, "equity:SPY", &[]),
        ]
        .map(|a| open(&hub, &a, Some(id)).expect("served"));
        let held = |class, product| hub.ticks.streaming(class, product);
        assert_eq!(held(Opt, DataProduct::Chains), [(id, "SPY".to_string())]);
        assert_eq!(
            held(Opt, DataProduct::Trades),
            [(id, "SPY261224C00500000".to_string())]
        );
        assert_eq!(
            held(Equity, DataProduct::Statistics),
            [(id, "SPY".to_string())]
        );
        assert!(held(Equity, DataProduct::Chains).is_empty());
        assert!(held(Equity, DataProduct::Trades).is_empty());
        assert!(held(Opt, DataProduct::Statistics).is_empty());
        assert!(
            hub.slots(id)
                .contains(&(DataProduct::Trades, Some(Opt), 1, 70))
        );
    }
}
