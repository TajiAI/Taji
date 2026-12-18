//! The window's live bars as a [`LiveStream`]: the [`super::run`] task's rows, fanned out to the hub's bars consumers.
//!
//! The stream holds one bars symbol at a time, the one the window's chart is steered to ([`WindowStream::wanted_bars`]).
//! A row is the whole bar, so each row goes out forming and a minute's last row goes out closed by the next minute's
//! first. Nothing replays across a lapse: a minute missed is another provider's history to fill.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde_json::Value;
use taji_plugin::vendor::brokerage::data_request::{continuous_rank, future_root};
use taji_plugin::vendor::brokerage::traits::LiveStream;
use taji_plugin::vendor::brokerage::{BarEvent, BrokerageError, Instrument, StreamStatus, Subject};
use taji_plugin::vendor::types::{BarSnapshot, OHLCV, Timeframe};
use tokio::sync::{broadcast, mpsc};

use super::dxlink;
use super::refusals::Refusals;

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

/// `item` as the window's tap keys its bars: an equity of 1-5 letters A-Z, a USD pair (`BTC/USD:CXBITS`), or a
/// future's front continuous as its root (`/MNQ`), since Legend charts no dated contract.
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
        })
    }

    /// The one bars symbol held, which the window's chart should show.
    pub(crate) fn wanted_bars(&self) -> Option<String> {
        locked(&self.0.subs).keys().next().cloned()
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
    }

    /// Every subscription drops, but the stream is not ended: a closed window comes back, and a later subscription
    /// opens.
    pub(crate) fn lapse(&self) {
        let mut subs = locked(&self.0.subs);
        subs.clear();
        self.chart(&subs);
        drop(subs);
        let _ = self.0.status.send(StreamStatus::Disconnected);
    }

    /// `subs`' windowed symbol as the chart's, which refuses every other; told only of a change.
    fn chart(&self, subs: &HashMap<String, Held>) {
        let now = (subs.iter()).find_map(|(symbol, held)| held.windowed.then(|| symbol.clone()));
        let mut charted = locked(&self.0.charted);
        if *charted == now {
            return;
        }
        let refusals = self.0.end.refusals;
        if let Some(was) = charted.take() {
            refusals.release(&was);
        }
        if let Some(symbol) = &now {
            refusals.hold(symbol);
        }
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
        let attached = if timeframe == Timeframe::OneMinute {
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
