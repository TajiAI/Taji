//! A process's live reads. The hub opens one upstream per distinct ask and
//! hands it here as a sub, a tick read's ([`Streams::open`]) or a bars
//! read's ([`Streams::open_bars`]); the process is told the whole set it
//! streams in one `subscribe`, replacing the last, by one sender task woken
//! on each change and each start, so a restart is told again with no caller
//! acting. Each sub's rows arrive unasked (`push`) and are typed by
//! [`source::events`] or [`source::bars`]; `end` is the sub's terminal and
//! `shut` a tick sub's hours.
//!
//! As the hub requires of a source's task, each tick sub's task alone holds
//! its strong sender: its end, the hub's abort or the sub's own, closes the
//! channel and removes the sub. A by-order sub's sink holds one too, for its
//! book (`orders`), dropped when the sub leaves the set. A bars sub's sender
//! is held here, dropped at its close or its end; [`Streams::status`] says
//! when its process is down and back.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};
use std::time::UNIX_EPOCH;

use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_plugin::Cx;
use taji_plugin::vendor::brokerage::{
    BarEvent, DataProduct, InstrumentClass, ProviderId, StreamStatus, Subject,
};
use taji_plugin::vendor::types::{BarSnapshot, Timeframe};
use taji_plugin::vendor::{OrderAction, OrderEvent, TickAsk, TickEvent, TickTx, WeakTickTx};
use taji_plugin::{PUSH_ROWS, Refusal};
use tokio::sync::{Notify, broadcast, oneshot};
use tokio::task::AbortHandle;

use crate::process::{Life, Process, Wait, clip, lock};
use crate::source;

/// A bars sub's channel: a slow consumer lags rather than holds the process.
const BARS_DEPTH: usize = 256;

/// One process's open subs: the set it is sent and where each sub's rows go.
pub(crate) struct Streams {
    process: Process,
    plugin: String,
    owns: Arc<source::Owns>,
    held: Mutex<Held>,
    changed: Notify,
    /// The bars rail: `Reconnecting` at an exit, `Connected` once the next
    /// run's `subscribe` answers ok.
    status: broadcast::Sender<StreamStatus>,
}

struct Held {
    subs: BTreeMap<u64, Sub>,
    next: u64,
    /// The set last sent to this run; `None` once a send was refused, so the
    /// next is sent whatever it holds.
    sent: Option<Vec<Value>>,
    /// A send failed: none is tried again until the set changes or the
    /// process starts.
    waiting: bool,
    /// Whether the sender task runs.
    sending: bool,
    /// Why the process turned off; once set, the sender task ends and new
    /// opens lapse at once.
    stopped: Option<String>,
    /// Whether this run's message for an unknown sub was logged.
    strayed: bool,
    /// The process exited since a `subscribe` last answered ok.
    down: bool,
    /// Why each item's bars sub last ended.
    ended: BTreeMap<Subject, String>,
}

struct Sub {
    provider: ProviderId,
    /// Its `SubAsk`.
    body: Value,
    sink: Sink,
    /// Whether a `subscribe` this run answered `ok` carried it.
    carried: bool,
}

/// Where a sub's rows go.
enum Sink {
    Ticks {
        ask: TickAsk,
        tx: WeakTickTx,
        /// Dropped, its task ends.
        _end: oneshot::Sender<()>,
        /// Why it publishes nothing now, until its next row.
        shut: Option<String>,
        /// A sub of its plugin's own product.
        own: Option<Arc<source::Pushed>>,
        /// A sub its source reads by order.
        orders: Option<Orders>,
    },
    Bars {
        item: Subject,
        timeframe: Timeframe,
        tx: broadcast::Sender<BarEvent>,
    },
}

/// A by-order sub's book.
struct Orders {
    /// Strong: a weak sender's upgrade carries no book.
    tx: TickTx,
    /// Whether this run sent its `clear`.
    opened: bool,
}

/// What types a sub's pushed rows, which needs none of the subs.
type Typer = Box<dyn FnOnce(&Value) -> Result<Typed, String>>;

/// A push's rows, typed, and the sender they go to.
enum Typed {
    Ticks(WeakTickTx, Vec<TickEvent>),
    Bars(broadcast::WeakSender<BarEvent>, Vec<BarEvent>),
}

/// How a sub ends: the process's `end`, or the host's own words.
enum Last {
    End(u16, String),
    Lapsed(String),
}

/// What [`Streams::send`] does next.
enum Due {
    Send(Vec<Value>),
    Wait,
    Stop,
}

impl Held {
    /// The set as `subscribe` sends it.
    fn set(&self) -> Vec<Value> {
        self.subs.values().map(|sub| sub.body.clone()).collect()
    }

    /// `sink` in the set as a new sub of `provider`: its id, and whether the
    /// sender is yet to be spawned.
    fn add(&mut self, provider: ProviderId, sink: Sink) -> (u64, bool) {
        self.next += 1;
        let body = sub_ask(self.next, provider, &sink);
        self.subs.insert(
            self.next,
            Sub {
                provider,
                body,
                sink,
                carried: false,
            },
        );
        (
            self.next,
            self.stopped.is_none() && !std::mem::replace(&mut self.sending, true),
        )
    }

    /// The bars sub of `(provider, item, timeframe)`: its id and sender.
    fn bars(
        &self,
        provider: ProviderId,
        item: &Subject,
        timeframe: Timeframe,
    ) -> Option<(u64, &broadcast::Sender<BarEvent>)> {
        self.subs.iter().find_map(|(&id, sub)| match &sub.sink {
            Sink::Bars {
                item: held,
                timeframe: tf,
                tx,
            } if sub.provider == provider && held == item && *tf == timeframe => Some((id, tx)),
            _ => None,
        })
    }
}

impl Sink {
    fn product(&self) -> DataProduct {
        match self {
            Self::Ticks { ask, .. } => ask.product,
            Self::Bars { .. } => DataProduct::Bars,
        }
    }

    fn typer(&self, provider: ProviderId) -> Typer {
        match self {
            Self::Ticks { ask, tx, own, .. } => {
                let (product, class, symbol, tx) =
                    (ask.product, ask.class, ask.symbol(), tx.clone());
                let own = own.clone();
                Box::new(move |rows| {
                    let events = match own {
                        Some(own) => own.events(rows, now_ns())?,
                        None => source::events(product, class, &symbol, provider, rows, now_ns())?,
                    };
                    Ok(Typed::Ticks(tx, events))
                })
            }
            Self::Bars {
                item,
                timeframe,
                tx,
            } => {
                let (symbol, timeframe, tx) = (item.key(), *timeframe, tx.downgrade());
                Box::new(move |rows| {
                    let events = (source::bars(timeframe, rows)?.into_iter())
                        .map(|(bar, is_closed)| {
                            BarEvent::Live(BarSnapshot {
                                symbol: symbol.clone(),
                                timeframe,
                                bar,
                                is_closed,
                            })
                        })
                        .collect();
                    Ok(Typed::Bars(tx, events))
                })
            }
        }
    }
}

impl Typed {
    fn send(self) {
        match self {
            Self::Ticks(tx, events) => publish_ticks(&tx, events),
            Self::Bars(tx, events) => publish(&tx, events),
        }
    }
}

fn publish<T: Clone>(tx: &broadcast::WeakSender<T>, events: Vec<T>) {
    if let Some(tx) = tx.upgrade() {
        for event in events {
            let _ = tx.send(event);
        }
    }
}

fn publish_ticks(tx: &WeakTickTx, events: Vec<TickEvent>) {
    if let Some(tx) = tx.upgrade() {
        for event in events {
            let _ = tx.send(event);
        }
    }
}

impl Last {
    fn tick(self) -> TickEvent {
        match self {
            Self::End(status @ (400 | 404), why) => TickEvent::Refused { status, why },
            Self::End(403, why) => TickEvent::PlanRefused(why),
            Self::End(_, why) | Self::Lapsed(why) => TickEvent::Lapsed(why),
        }
    }

    fn words(self) -> String {
        match self {
            Self::End(status, why) => format!("{status}: {why}"),
            Self::Lapsed(why) => why,
        }
    }
}

/// Held by a tick sub's task: dropped, the sub leaves the set.
struct Gone {
    streams: Weak<Streams>,
    sub: u64,
}

impl Drop for Gone {
    fn drop(&mut self) {
        if let Some(streams) = self.streams.upgrade() {
            streams.change(|held| {
                held.subs.remove(&self.sub);
            });
        }
    }
}

/// Whether a plugin's message of `kind` belongs to a sub's stream, not a node.
pub(crate) fn streamed(kind: &str) -> bool {
    matches!(kind, "push" | "orders" | "end" | "shut")
}

impl Streams {
    pub(crate) fn new(process: Process, plugin: &str, owns: Arc<source::Owns>) -> Arc<Self> {
        let streams = Arc::new(Self {
            process: process.clone(),
            plugin: plugin.into(),
            owns,
            held: Mutex::new(Held {
                subs: BTreeMap::new(),
                next: 0,
                sent: Some(Vec::new()),
                waiting: false,
                sending: false,
                stopped: None,
                strayed: false,
                down: false,
                ended: BTreeMap::new(),
            }),
            changed: Notify::new(),
            status: broadcast::channel(8).0,
        });
        // Weak: the process holds these, and the streams hold the process.
        let me = Arc::downgrade(&streams);
        let heard = me.clone();
        process.on_message(move |kind, msg| heard.upgrade()?.heard(kind, msg));
        let wanted = me.clone();
        process.restart_while(move || {
            wanted
                .upgrade()
                .is_some_and(|streams| !lock(&streams.held).subs.is_empty())
        });
        process.on_life(move |life| {
            if let Some(streams) = me.upgrade() {
                streams.lived(life);
            }
        });
        streams
    }

    /// Adds `ask` to the set; the returned task alone holds `tx`, and its end
    /// (the hub's abort, or the sub's own end) removes the sub.
    pub(crate) fn open(
        self: &Arc<Self>,
        cx: &Cx,
        provider: ProviderId,
        ask: &TickAsk,
        tx: TickTx,
        by_order: bool,
    ) -> AbortHandle {
        let own = (self.owns.of(ask.product))
            .map(|own| Arc::new(source::Pushed::new(own, &self.plugin, cx, provider, ask)));
        let (sub, spawn) = self.change(|held| {
            if let Some(why) = &held.stopped {
                let _ = tx.send(TickEvent::Lapsed(why.clone()));
                return (None, false);
            }
            let (end, ended) = oneshot::channel::<()>();
            let sink = Sink::Ticks {
                ask: ask.clone(),
                tx: tx.downgrade(),
                _end: end,
                shut: None,
                own,
                orders: by_order.then(|| Orders {
                    tx: tx.clone(),
                    opened: false,
                }),
            };
            let (sub, spawn) = held.add(provider, sink);
            (Some((sub, ended)), spawn)
        });
        if spawn {
            cx.spawn(self.clone().send());
        }
        let Some((sub, ended)) = sub else {
            return cx.spawn(async move {
                let _ = tx;
            });
        };
        let gone = Gone {
            streams: Arc::downgrade(self),
            sub,
        };
        cx.spawn(async move {
            let _held = (tx, gone);
            let _ = ended.await;
        })
    }

    /// A receiver of `item`'s `timeframe` bars: one sub a `(provider, item,
    /// timeframe)`, held until [`Self::close_bars`] or its end. The sender
    /// task, where none runs yet, is spawned on the current runtime.
    pub(crate) fn open_bars(
        self: &Arc<Self>,
        provider: ProviderId,
        item: &Subject,
        timeframe: Timeframe,
    ) -> broadcast::Receiver<BarEvent> {
        let (rx, spawn) = self.change(|held| {
            if let Some((_, tx)) = held.bars(provider, item, timeframe) {
                return (tx.subscribe(), false);
            }
            if let Some(why) = &held.stopped {
                held.ended.insert(item.clone(), why.clone());
                return (broadcast::channel(1).1, false);
            }
            held.ended.remove(item);
            let (tx, rx) = broadcast::channel(BARS_DEPTH);
            let sink = Sink::Bars {
                item: item.clone(),
                timeframe,
                tx,
            };
            (rx, held.add(provider, sink).1)
        });
        if spawn {
            tokio::spawn(self.clone().send());
        }
        rx
    }

    /// The bars sub of `(provider, item, timeframe)` out of the set, its
    /// receivers closed.
    pub(crate) fn close_bars(&self, provider: ProviderId, item: &Subject, timeframe: Timeframe) {
        self.change(|held| {
            if let Some((id, _)) = held.bars(provider, item, timeframe) {
                held.subs.remove(&id);
            }
        });
    }

    /// Why `item`'s bars sub last ended: the process's `end` as `<status>:
    /// <reason>`, or the host's words.
    /// Whether a sub is open: a live read of the plugin's that the kernel holds.
    pub(crate) fn live(&self) -> bool {
        !lock(&self.held).subs.is_empty()
    }

    pub(crate) fn ended(&self, item: &Subject) -> Option<String> {
        lock(&self.held).ended.get(item).cloned()
    }

    pub(crate) fn status(&self) -> broadcast::Receiver<StreamStatus> {
        self.status.subscribe()
    }

    pub(crate) fn shut(&self, provider: ProviderId, ask: &TickAsk) -> Option<String> {
        let held = lock(&self.held);
        held.subs.values().find_map(|sub| match &sub.sink {
            // The hub's key: every word but the consumer's session.
            Sink::Ticks {
                ask: held, shut, ..
            } if sub.provider == provider
                && TickAsk {
                    session: ask.session,
                    ..held.clone()
                } == *ask =>
            {
                Some(shut.clone())
            }
            _ => None,
        })?
    }

    /// `f` on the held subs, then the sender woken.
    fn change<T>(&self, f: impl FnOnce(&mut Held) -> T) -> T {
        let out = {
            let mut held = lock(&self.held);
            held.waiting = false;
            f(&mut held)
        };
        self.changed.notify_one();
        out
    }

    /// `last`, what `sub` hears last, and the sub out of the set, the sender
    /// woken: a tick sub's task ends, a bars sub's receivers close.
    fn end(&self, held: &mut Held, sub: u64, last: Last) {
        let Some(sub) = held.subs.remove(&sub) else {
            return;
        };
        match sub.sink {
            Sink::Ticks { tx, .. } => publish_ticks(&tx, vec![last.tick()]),
            Sink::Bars { item, .. } => {
                held.ended.insert(item, last.words());
            }
        }
        held.waiting = false;
        self.changed.notify_one();
    }

    /// The sender: each set that differs from the last sent to this run,
    /// until the process turns off.
    async fn send(self: Arc<Self>) {
        loop {
            match self.due() {
                Due::Send(subs) => {
                    let answer = (self.process)
                        .call("subscribe", json!({ "subs": subs }))
                        .await;
                    self.answered(subs, answer);
                }
                Due::Wait => self.changed.notified().await,
                Due::Stop => return,
            }
        }
    }

    /// The set to send now; an empty set only to a running process.
    fn due(&self) -> Due {
        let held = lock(&self.held);
        if held.stopped.is_some() {
            return Due::Stop;
        }
        let set = held.set();
        if held.waiting
            || held.sent.as_ref() == Some(&set)
            || (set.is_empty() && !self.process.up())
        {
            return Due::Wait;
        }
        Due::Send(set)
    }

    fn answered(&self, set: Vec<Value>, answer: Result<Value, Refusal>) {
        let mut held = lock(&self.held);
        let ids = set.iter().filter_map(|sub| sub["sub"].as_u64());
        let r = match answer {
            Ok(_) => {
                for id in ids {
                    if let Some(sub) = held.subs.get_mut(&id) {
                        sub.carried = true;
                    }
                }
                held.sent = Some(set);
                if std::mem::replace(&mut held.down, false) {
                    let _ = self.status.send(StreamStatus::Connected);
                }
                return;
            }
            Err(r) => r,
        };
        let first: Vec<u64> = ids
            .filter(|id| held.subs.get(id).is_some_and(|sub| !sub.carried))
            .collect();
        // A change while the call was out is sent at once.
        held.waiting = held.set() == set;
        match (r.status, r.error.as_str()) {
            // Its next start sends the set again.
            (502, "plugin_exited") => {}
            (403, "plugin_disabled") => {
                held.stopped.get_or_insert_with(|| r.reason.clone());
                let every: Vec<u64> = held.subs.keys().copied().collect();
                for sub in every {
                    self.end(&mut held, sub, Last::Lapsed(r.reason.clone()));
                }
            }
            _ => {
                let why = clip(&format!(
                    "{}: {} {}: {}",
                    self.plugin, r.status, r.error, r.reason
                ));
                log::warn!("plugin {}: subscribe refused: {why}", self.plugin);
                held.sent = None;
                for sub in first {
                    self.end(&mut held, sub, Last::Lapsed(why.clone()));
                }
            }
        }
    }

    fn lived(&self, life: &Life) {
        match life {
            Life::Started => self.change(|held| {
                held.sent = Some(Vec::new());
                held.strayed = false;
                for sub in held.subs.values_mut() {
                    sub.carried = false;
                    if let Sink::Ticks {
                        orders: Some(orders),
                        ..
                    } = &mut sub.sink
                    {
                        orders.opened = false;
                    }
                }
            }),
            Life::Exited => {
                let why = format!("{} restarting", self.plugin);
                let mut held = lock(&self.held);
                for sub in held.subs.values_mut() {
                    if let Sink::Ticks {
                        tx, shut, orders, ..
                    } = &mut sub.sink
                    {
                        *shut = Some(why.clone());
                        publish_ticks(tx, vec![TickEvent::Shut(why.clone())]);
                        if let Some(Orders { tx, .. }) = orders {
                            let tx = tx.clone();
                            tokio::spawn(async move {
                                let _ = tx.order(gap()).await;
                            });
                        }
                    }
                }
                if !std::mem::replace(&mut held.down, true) {
                    let _ = self.status.send(StreamStatus::Reconnecting);
                }
            }
            Life::Off(why) => {
                {
                    let mut held = lock(&self.held);
                    held.stopped.get_or_insert_with(|| why.clone());
                    let every: Vec<u64> = held.subs.keys().copied().collect();
                    for sub in every {
                        self.end(&mut held, sub, Last::Lapsed(why.clone()));
                    }
                }
                self.changed.notify_one();
            }
        }
    }

    /// An unasked `push`, `orders`, `end` or `shut` of one sub; `orders`'
    /// wait hands its events to the book.
    fn heard(&self, kind: &str, msg: &Value) -> Option<Wait> {
        if !streamed(kind) {
            return None;
        }
        let id = msg["sub"].as_u64().unwrap_or_default();
        let mut held = lock(&self.held);
        let Some(sub) = held.subs.get_mut(&id) else {
            // It raced its close, or names no sub of this process.
            if !std::mem::replace(&mut held.strayed, true) {
                log::info!(
                    "plugin {}: dropped a {kind} of sub {id}, not open",
                    self.plugin
                );
            }
            return None;
        };
        let reason = clip(msg["reason"].as_str().unwrap_or_default());
        let by_order = matches!(
            sub.sink,
            Sink::Ticks {
                orders: Some(_),
                ..
            }
        );
        match kind {
            "push" if by_order => {
                let why = format!(
                    "{} pushed depth rows on a sub it reads by order: send orders",
                    self.plugin
                );
                log::warn!("plugin {}: {why}", self.plugin);
                self.end(&mut held, id, Last::Lapsed(why));
            }
            "orders" => return self.ordered(held, id, &msg["events"]),
            "push" => {
                let n = msg["rows"].as_array().map_or(0, Vec::len);
                if n > PUSH_ROWS {
                    let why = format!(
                        "{} pushed {n} rows in one push, over its {PUSH_ROWS}",
                        self.plugin
                    );
                    log::warn!("plugin {}: {why}", self.plugin);
                    self.end(&mut held, id, Last::Lapsed(why));
                    return None;
                }
                let (product, typer) = (sub.sink.product(), sub.sink.typer(sub.provider));
                // Typed apart from the subs: `open` takes them under the hub's lock.
                drop(held);
                let typed = typer(&msg["rows"]);
                let mut held = lock(&self.held);
                let sub = held.subs.get_mut(&id)?;
                match typed {
                    Ok(typed) => {
                        match &mut sub.sink {
                            Sink::Ticks { shut, .. } => *shut = None,
                            // The hub's relay dropped its receiver without a close
                            // (it aborts on its last consumer): close the sub as
                            // `close_bars` does. A tick sub's task holds its own
                            // sender, so its sub leaves with the task.
                            Sink::Bars { tx, .. } if tx.receiver_count() == 0 => {
                                held.subs.remove(&id);
                                held.waiting = false;
                                self.changed.notify_one();
                                return None;
                            }
                            Sink::Bars { .. } => {}
                        }
                        typed.send();
                    }
                    Err(why) => {
                        let why = format!(
                            "{} pushed a {} row off its schema: {why}",
                            self.plugin,
                            product.wire()
                        );
                        log::warn!("plugin {}: {why}", self.plugin);
                        self.end(&mut held, id, Last::Lapsed(why));
                    }
                }
            }
            "end" => {
                let status = msg["status"].as_u64().and_then(|s| u16::try_from(s).ok());
                let last = match status {
                    Some(status) => Last::End(status, reason),
                    None => Last::Lapsed(reason),
                };
                self.end(&mut held, id, last);
            }
            // A bars sub's is dropped: the relay keeps the hours.
            _ => {
                if let Sink::Ticks { tx, shut, .. } = &mut sub.sink {
                    *shut = Some(reason.clone());
                    publish_ticks(tx, vec![TickEvent::Shut(reason)]);
                }
            }
        }
        None
    }

    /// `orders` of sub `id`: typed, and a wait that hands each to its book in
    /// order, or the sub lapsed.
    fn ordered(
        &self,
        mut held: std::sync::MutexGuard<'_, Held>,
        id: u64,
        events: &Value,
    ) -> Option<Wait> {
        let lapse = |held: &mut Held, why: String| {
            log::warn!("plugin {}: {why}", self.plugin);
            self.end(held, id, Last::Lapsed(why));
            None
        };
        let Some(Sink::Ticks {
            orders: Some(orders),
            ..
        }) = held.subs.get(&id).map(|sub| &sub.sink)
        else {
            let why = format!(
                "{} sent order events on a sub it does not read by order",
                self.plugin
            );
            return lapse(&mut held, why);
        };
        let n = events.as_array().map_or(0, Vec::len);
        if n > PUSH_ROWS {
            let why = format!(
                "{} sent {n} order events in one message, over its {PUSH_ROWS}",
                self.plugin
            );
            return lapse(&mut held, why);
        }
        let (tx, opened) = (orders.tx.clone(), orders.opened);
        // Typed apart from the subs: `open` takes them under the hub's lock.
        drop(held);
        let typed = source::orders(events, opened);
        let mut held = lock(&self.held);
        let Some(Sink::Ticks { shut, orders, .. }) =
            held.subs.get_mut(&id).map(|sub| &mut sub.sink)
        else {
            return None;
        };
        let events = match typed {
            Ok(events) if events.is_empty() => return None,
            Ok(events) => events,
            Err(why) => {
                let why = format!("{} sent an order event off its schema: {why}", self.plugin);
                return lapse(&mut held, why);
            }
        };
        *shut = None;
        if let Some(orders) = orders {
            orders.opened = true;
        }
        Some(Box::pin(async move {
            for event in events {
                if tx.order(event).await.is_err() {
                    return;
                }
            }
        }))
    }
}

/// What a dead process cannot send its books: events before it may be missing.
fn gap() -> OrderEvent {
    OrderEvent {
        ts_event: now_ns(),
        action: OrderAction::Gap,
        order_id: 0,
        bid: false,
        price: Decimal::ZERO,
        size: Decimal::ZERO,
        last: false,
    }
}

/// `schema/taji.json`'s `SubAsk`: a tick sub's words are its plugin
/// product's own as asked, a platform product's none; a bars sub's word is
/// its timeframe.
fn sub_ask(sub: u64, provider: ProviderId, sink: &Sink) -> Value {
    let (class, asked) = match sink {
        Sink::Ticks { ask, .. } => (ask.class.wire(), ask.symbol()),
        Sink::Bars { item, .. } => (
            item.class().map_or(item.kind(), InstrumentClass::wire),
            item.key(),
        ),
    };
    let mut body = json!({
        "sub": sub,
        "source": provider.wire(),
        "product": sink.product().wire(),
        "class": class,
        "asked": asked,
    });
    match sink {
        Sink::Bars { timeframe, .. } => {
            body["words"] = json!({ "timeframe": timeframe.to_string() });
        }
        Sink::Ticks { ask, .. } if !ask.words.is_empty() => body["words"] = json!(ask.words),
        Sink::Ticks { .. } => {}
    }
    body
}

fn now_ns() -> i64 {
    taji_plugin::clock::system_now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_nanos()).unwrap_or(i64::MAX))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Duration;

    use arrow::datatypes::{DataType, Field, Schema};
    use taji_plugin::vendor::brokerage::{EquitySession, parse_item};

    use super::*;
    use crate::process::{Process, Spec};
    use crate::sandbox::Backend;

    #[tokio::test(flavor = "current_thread")]
    async fn the_sender_task_ends_when_its_process_turns_off() {
        let dir = tempfile::tempdir().unwrap();
        let spec = Spec {
            id: "test".into(),
            argv: vec!["false".into()],
            code: PathBuf::from(dir.path()),
            home: dir.path().join("home"),
            state: dir.path().to_path_buf(),
            call_timeout: Duration::from_secs(5),
            hosts: Vec::new(),
            installed: false,
            relay: None,
            read: Vec::new(),
            env: Vec::new(),
            python: None,
            bun: None,
            ceiling: None,
            resolve: crate::proxy::system,
        };
        let process = Process::new(spec, &Ok(Backend::Unsandboxed));
        let streams = Streams::new(process.clone(), "test", Arc::default());
        let weak = Arc::downgrade(&streams);
        let provider = ProviderId::register("test").unwrap();
        let item = Subject::of_row(InstrumentClass::Equity, "AAPL").unwrap();

        let _rx = streams.open_bars(provider, &item, Timeframe::OneMinute);
        streams.close_bars(provider, &item, Timeframe::OneMinute);
        tokio::task::yield_now().await;
        assert_eq!(Arc::strong_count(&streams), 2);
        drop(streams);
        assert!(weak.upgrade().is_some());

        process.stop().await;
        for _ in 0..8 {
            tokio::task::yield_now().await;
        }
        assert!(
            weak.upgrade().is_none(),
            "sender task still holds Streams after Life::Off"
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn opens_after_off_lapse_immediately_without_spawning_sender() {
        use taji_plugin::Post;

        let dir = tempfile::tempdir().unwrap();
        let spec = Spec {
            id: "test".into(),
            argv: vec!["false".into()],
            code: PathBuf::from(dir.path()),
            home: dir.path().join("home"),
            state: dir.path().to_path_buf(),
            call_timeout: Duration::from_secs(5),
            hosts: Vec::new(),
            installed: false,
            relay: None,
            read: Vec::new(),
            env: Vec::new(),
            python: None,
            bun: None,
            ceiling: None,
            resolve: crate::proxy::system,
        };
        let process = Process::new(spec, &Ok(Backend::Unsandboxed));
        let streams = Streams::new(process.clone(), "test", Arc::default());
        let weak = Arc::downgrade(&streams);
        let provider = ProviderId::register("test").unwrap();
        let aapl = Subject::of_row(InstrumentClass::Equity, "AAPL").unwrap();
        let msft = Subject::of_row(InstrumentClass::Equity, "MSFT").unwrap();

        let _rx = streams.open_bars(provider, &aapl, Timeframe::OneMinute);
        streams.close_bars(provider, &aapl, Timeframe::OneMinute);
        tokio::task::yield_now().await;

        process.stop().await;
        for _ in 0..8 {
            tokio::task::yield_now().await;
        }

        // Bars open after Off: receiver closes immediately and ended() carries the reason.
        let mut bars_rx = streams.open_bars(provider, &msft, Timeframe::OneMinute);
        assert!(matches!(
            tokio::time::timeout(Duration::from_millis(100), bars_rx.recv()).await,
            Ok(Err(broadcast::error::RecvError::Closed))
        ));
        assert_eq!(streams.ended(&msft).as_deref(), Some("stopped"));

        // Ticks open after Off: receiver gets Lapsed(reason) and closes.
        let cx = Cx::new("test", Post::new(|_| {}));
        let (tx, mut tick_rx) = taji_plugin::vendor::tick_channel(8);
        let ask = TickAsk {
            class: InstrumentClass::Equity,
            product: DataProduct::Quotes,
            asked: msft.clone(),
            from: None,
            expiry: None,
            right: None,
            strike_min: None,
            strike_max: None,
            words: Default::default(),
            session: EquitySession::H24,
        };
        let _handle = streams.open(&cx, provider, &ask, tx, false);
        assert_eq!(
            tokio::time::timeout(Duration::from_millis(100), tick_rx.recv()).await,
            Ok(Ok(TickEvent::Lapsed("stopped".into())))
        );
        for _ in 0..8 {
            tokio::task::yield_now().await;
        }
        assert!(matches!(
            tick_rx.try_recv(),
            Err(broadcast::error::TryRecvError::Closed)
        ));

        drop(streams);
        for _ in 0..8 {
            tokio::task::yield_now().await;
        }
        assert!(
            weak.upgrade().is_none(),
            "open after Off must not respawn a sender task"
        );
    }

    /// A plugin product's tick sub carries its words as asked; one asked
    /// with none carries no `words`.
    #[test]
    fn a_tick_sub_carries_its_own_words() {
        let product = DataProduct::register(
            "host-sub.p",
            "P.",
            &[("lens".to_string(), "gamma".to_string())],
            Arc::new(Schema::new(vec![Field::new(
                "ts_utc",
                DataType::Int64,
                false,
            )])),
        )
        .unwrap();
        let provider = ProviderId::register("host-sub").unwrap();
        let body = |words: &[(&str, &str)]| {
            let (tx, _) = taji_plugin::vendor::tick_channel(1);
            let sink = Sink::Ticks {
                ask: TickAsk {
                    class: InstrumentClass::Index,
                    product,
                    asked: parse_item("index:$TOY").unwrap(),
                    from: None,
                    expiry: None,
                    right: None,
                    strike_min: None,
                    strike_max: None,
                    words: (words.iter())
                        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                        .collect(),
                    session: EquitySession::H24,
                },
                tx: tx.downgrade(),
                _end: oneshot::channel().0,
                shut: None,
                own: None,
                orders: None,
            };
            sub_ask(1, provider, &sink)
        };
        assert_eq!(
            body(&[("lens", "delta")])["words"],
            json!({ "lens": "delta" })
        );
        assert!(body(&[]).get("words").is_none());
    }
}
