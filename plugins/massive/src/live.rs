//! Massive's WebSocket feeds: minute and second aggregates as closed and
//! forming 1m bars and closed 1s bars behind [`LiveStream`], and trades, quotes, index values,
//! LULD bands and NOI imbalances as the vendor's own objects through
//! [`MassiveStream::subscribe_ticks`].
//!
//! An individual plan holds ONE connection per cluster: `stocks`, `futures`
//! and `indices` drop the older socket when another authenticates, `options`
//! refuses the new one at auth (`max_connections`). So one [`MassiveStream`]
//! owns every socket its key opens, one per cluster multiplexing every channel
//! and symbol, opened by the first subscription and closed once no consumer is
//! left, and the tier probe goes through it. The key goes only in the auth
//! frame, as a marker `Socket::authenticate` replaces, never in the URL
//! (`client-python` `massive/websocket/__init__.py`).
//! Nothing replays: the vendor has none, so a minute missed across a reconnect
//! is history's to fill.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::{SinkExt as _, Stream, StreamExt as _};
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::egress::{Frame, Login, LoginId, Ws};
use taji_plugin::vendor::brokerage::queue::Spend;
use taji_plugin::vendor::brokerage::traits::LiveStream;
use taji_plugin::vendor::brokerage::{
    Access, BarEvent, BrokerageError, InstrumentClass, StreamStatus, Subject,
};
use taji_plugin::vendor::types::{BarSnapshot, OHLCV, Timeframe, px};
use tokio::sync::{broadcast, mpsc};
use tokio_tungstenite::tungstenite::{self, Message};

use crate::{BoxFut, KEY, ws_spell};

pub const REALTIME_WS: &str = "wss://socket.massive.com";
pub const DELAYED_WS: &str = "wss://delayed.massive.com";

/// Events one fan-out buffers per consumer: a quote channel runs many a second.
const DEPTH: usize = 1024;

const BASE_BACKOFF: Duration = Duration::from_secs(1);
const MAX_BACKOFF: Duration = Duration::from_secs(30);
/// A session this long stayed up: the next drop starts the backoff over.
const STABLE_SESSION: Duration = Duration::from_secs(60);

/// How often a session lets go of the fan-outs no consumer holds: a consumer
/// leaves by dropping its receiver, which tells the stream nothing.
const PRUNE: Duration = Duration::from_secs(5);

/// The option contracts one options connection holds (`options/quotes.md`).
const OPTION_CONTRACTS: u32 = 1_000;

/// No frame (a pong counts) in this long and the socket is redialled: a client
/// ping every third of it draws the server's pong, so a quiet cluster stays
/// connected and a half-open one (sleep, a network change) is noticed.
pub(crate) const READ_DEADLINE: Duration = Duration::from_secs(30);

/// How long the socket may take to answer one handshake frame.
pub(crate) const HANDSHAKE: Duration = Duration::from_secs(10);

/// How long the next minute's forming bar waits for the last minute's `AM`.
/// The hub's relay closes a minute on the next one's first forming frame, so
/// `AM` must land first or the fold of seconds is what closes. The vendor
/// sends `AM` just after the minute; 5 s bounds the stall of the forming view
/// when it never comes (how late it runs is the walk's to measure).
pub(crate) const AM_GRACE: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Cluster {
    Stocks,
    Options,
    Indices,
    Futures,
    Crypto,
}

impl Cluster {
    const ALL: [Self; 5] = [
        Self::Stocks,
        Self::Options,
        Self::Indices,
        Self::Futures,
        Self::Crypto,
    ];

    #[must_use]
    pub fn of(class: InstrumentClass) -> Option<Self> {
        match class {
            InstrumentClass::Equity => Some(Self::Stocks),
            InstrumentClass::Option => Some(Self::Options),
            InstrumentClass::Index => Some(Self::Indices),
            InstrumentClass::Future => Some(Self::Futures),
            InstrumentClass::Crypto => Some(Self::Crypto),
            InstrumentClass::FutureOption | InstrumentClass::Forex => None,
        }
    }

    #[must_use]
    pub fn path(self) -> &'static str {
        match self {
            Self::Stocks => "stocks",
            Self::Options => "options",
            Self::Indices => "indices",
            Self::Futures => "futures",
            Self::Crypto => "crypto",
        }
    }

    /// The delayed host's access: futures 10 minutes late, the rest 15
    /// (`plugins/massive/README.md` § Fees and data subscriptions).
    #[must_use]
    pub fn delayed(self) -> Access {
        let late_s = if self == Self::Futures { 600 } else { 900 };
        Access::Delayed { late_s }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Channel {
    AggMin,
    AggSec,
    Trade,
    Quote,
    Value,
    Luld,
    Noi,
}

impl Channel {
    const ALL: [Self; 7] = [
        Self::AggMin,
        Self::AggSec,
        Self::Trade,
        Self::Quote,
        Self::Value,
        Self::Luld,
        Self::Noi,
    ];

    /// The channel's prefix on `cluster`'s socket, `None` where it has none.
    #[must_use]
    pub fn code(self, cluster: Cluster) -> Option<&'static str> {
        use Channel::{AggMin, AggSec, Luld, Noi, Quote, Trade, Value};
        use Cluster::{Crypto, Futures, Indices, Options, Stocks};
        match (cluster, self) {
            (Crypto, AggMin) => Some("XA"),
            (Crypto, AggSec) => Some("XAS"),
            (Crypto, Trade) => Some("XT"),
            (Crypto, Quote) => Some("XQ"),
            (Crypto, _) => None,
            (_, AggMin) => Some("AM"),
            (_, AggSec) => Some("A"),
            (Stocks | Options | Futures, Trade) => Some("T"),
            (Stocks | Options | Futures, Quote) => Some("Q"),
            (Indices, Value) => Some("V"),
            (Stocks, Luld) => Some("LULD"),
            (Stocks, Noi) => Some("NOI"),
            _ => None,
        }
    }

    fn of_code(code: &str, cluster: Cluster) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|channel| channel.code(cluster) == Some(code))
    }
}

/// One subscription on a cluster's socket: a channel and the socket's ticker.
/// A 1m bar subscription is keyed `AggMin` and holds both aggregate channels; a
/// 1s one is keyed `AggSec` and holds `A` alone.
type Sub = (Channel, String);

#[derive(Clone)]
enum Fan {
    Bars {
        tx: broadcast::Sender<BarEvent>,
        symbol: String,
    },
    Ticks(broadcast::Sender<Value>),
}

enum Rx {
    Bars(broadcast::Receiver<BarEvent>),
    Ticks(broadcast::Receiver<Value>),
}

impl Fan {
    fn subscribe(&self) -> Rx {
        match self {
            Self::Bars { tx, .. } => Rx::Bars(tx.subscribe()),
            Self::Ticks(tx) => Rx::Ticks(tx.subscribe()),
        }
    }

    fn held(&self) -> bool {
        match self {
            Self::Bars { tx, .. } => tx.receiver_count() > 0,
            Self::Ticks(tx) => tx.receiver_count() > 0,
        }
    }

    /// A tick consumer hears why in the vendor's own status shape; a bar
    /// consumer hears its channel close.
    fn lapse(&self, why: &str) {
        if let Self::Ticks(tx) = self {
            let _ = tx.send(json!({"ev": "status", "status": "error", "message": why}));
        }
    }
}

/// The `subscribe` params one subscription holds.
fn params(cluster: Cluster, (channel, ticker): &Sub, fan: &Fan) -> Vec<String> {
    let channels: &[Channel] = match (fan, channel) {
        (Fan::Bars { .. }, Channel::AggSec) => &[Channel::AggSec],
        (Fan::Bars { .. }, _) => &[Channel::AggMin, Channel::AggSec],
        (Fan::Ticks(_), _) => std::slice::from_ref(channel),
    };
    channels
        .iter()
        .filter_map(|channel| channel.code(cluster))
        .map(|code| format!("{code}.{ticker}"))
        .collect()
}

/// `params` less what a fan of `fans` already holds at the vendor: a 1m and a
/// 1s subscription of one ticker share its `A` channel.
fn unheld(cluster: Cluster, fans: &HashMap<Sub, Fan>, params: Vec<String>) -> Vec<String> {
    let held: HashSet<String> = fans
        .iter()
        .flat_map(|(sub, fan)| self::params(cluster, sub, fan))
        .collect();
    params.into_iter().filter(|p| !held.contains(p)).collect()
}

enum Control {
    Subscribe(Vec<String>),
    Unsubscribe(Vec<String>),
}

struct Socket {
    /// Which session owns this entry: a closed one's successor is a new id.
    id: u64,
    control: mpsc::UnboundedSender<Control>,
    fans: HashMap<Sub, Fan>,
    /// The host the session authenticated on, once it has.
    host: Option<Access>,
    /// Real-time refused the key: the session is bound for the delayed host,
    /// which takes no bars.
    delayed: bool,
}

#[derive(Default)]
struct State {
    sockets: HashMap<Cluster, Socket>,
    next: u64,
    ended: Option<String>,
    /// Clusters a probe is shaking hands on: a session waits, since a second
    /// socket on a cluster kills one of the two.
    probing: HashSet<Cluster>,
}

/// A probe's hold on its cluster, let go however the probe ends.
struct Probing(Arc<Inner>, Cluster);

impl Drop for Probing {
    fn drop(&mut self) {
        locked(&self.0.state).probing.remove(&self.1);
    }
}

struct Inner {
    login: Login,
    /// The real-time host, then the delayed one.
    hosts: (String, String),
    /// Every cluster under ONE lock: whether a subscription is new and whether
    /// its socket exists is one decision.
    state: Mutex<State>,
    status: HashMap<Cluster, broadcast::Sender<StreamStatus>>,
    /// [`READ_DEADLINE`], but in tests.
    deadline: Duration,
    /// [`HANDSHAKE`], but in tests.
    handshake: Duration,
    /// [`AM_GRACE`], but in tests.
    grace: Duration,
}

impl Inner {
    fn status(&self, cluster: Cluster) -> &broadcast::Sender<StreamStatus> {
        &self.status[&cluster]
    }
}

/// Massive's live plane over one login: one socket per cluster, one fan-out
/// per subscription.
pub struct MassiveStream(Arc<Inner>);

impl std::fmt::Debug for MassiveStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MassiveStream").finish_non_exhaustive()
    }
}

fn locked<T>(lock: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    lock.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl MassiveStream {
    /// The plane over `login`, dialing `hosts` (real-time, delayed) through
    /// it. Nothing connects until the first subscription or probe.
    #[must_use]
    pub fn new(login: Login, hosts: (String, String)) -> Self {
        Self::with_waits(login, hosts, READ_DEADLINE, HANDSHAKE, AM_GRACE)
    }

    pub(crate) fn with_waits(
        login: Login,
        hosts: (String, String),
        deadline: Duration,
        handshake: Duration,
        grace: Duration,
    ) -> Self {
        let status = Cluster::ALL
            .into_iter()
            .map(|c| (c, broadcast::channel(DEPTH).0))
            .collect();
        Self(Arc::new(Inner {
            login,
            hosts,
            state: Mutex::default(),
            status,
            deadline,
            handshake,
            grace,
        }))
    }

    #[must_use]
    pub fn same_login(&self, id: &LoginId) -> bool {
        self.0.login.id() == id
    }

    /// The login as a rate-limit row names it: the key's last four.
    #[must_use]
    pub fn label(&self) -> String {
        self.0.login.label().to_string()
    }

    /// The `stream` row: the distinct symbols the key's sockets carry now, the
    /// options socket's published 1,000 contracts the quota only while it
    /// carries them all (`plugins/massive/README.md`): each socket has its own.
    #[must_use]
    pub fn spend(&self) -> Spend {
        let state = locked(&self.0.state);
        let carried: HashSet<(Cluster, &str)> = (state.sockets.iter())
            .flat_map(|(cluster, socket)| {
                (socket.fans.keys()).map(|(_, ticker)| (*cluster, ticker.as_str()))
            })
            .collect();
        let options = carried
            .iter()
            .all(|(cluster, _)| *cluster == Cluster::Options);
        let quota = (options && !carried.is_empty()).then_some(OPTION_CONTRACTS);
        Spend::symbols(carried.len(), quota).as_scope("stream", &["bars", "quotes", "trades"])
    }

    /// Every fan-out lapses with `why` and every socket closes; a later
    /// subscription is refused.
    pub fn end(&self, why: &str) {
        let mut state = locked(&self.0.state);
        state.ended = Some(why.to_string());
        for (_, socket) in state.sockets.drain() {
            for fan in socket.fans.values() {
                fan.lapse(why);
            }
        }
        for tx in self.0.status.values() {
            let _ = tx.send(StreamStatus::Disconnected);
        }
    }

    /// What `cluster`'s sockets let this key do. An open cluster answers by the
    /// host it authenticated on, since a second socket would kill it or be
    /// refused; else one real-time auth, then one delayed, each socket closed
    /// once it answers. `History` only when both refused the key; `None`
    /// when either never answered (unreachable, timed out, `max_connections`),
    /// which says nothing about the plan.
    pub async fn probe(&self, cluster: Cluster) -> Option<Access> {
        let mut waited = 0;
        let _probing = loop {
            {
                let mut state = locked(&self.0.state);
                match state.sockets.get(&cluster).map(|s| s.host) {
                    Some(Some(host)) => return Some(host),
                    None if !state.probing.contains(&cluster) => {
                        state.probing.insert(cluster);
                        break Probing(self.0.clone(), cluster);
                    }
                    _ => {}
                }
            }
            if waited >= self.0.handshake.as_millis() {
                return None;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
            waited += 50;
        };
        let (realtime, delayed) = &self.0.hosts;
        match handshake(&self.0, realtime, cluster).await {
            Ok((mut tx, _)) => {
                let _ = tx.close().await;
                Some(Access::Realtime)
            }
            Err(Session::Auth(_)) => match handshake(&self.0, delayed, cluster).await {
                Ok((mut tx, _)) => {
                    let _ = tx.close().await;
                    Some(cluster.delayed())
                }
                Err(Session::Auth(_)) => Some(Access::History),
                Err(Session::Full(_) | Session::Lost(_)) => None,
            },
            Err(Session::Full(_) | Session::Lost(_)) => None,
        }
    }

    /// `channel` for `item` as the vendor's own objects, one per frame
    /// element. A last `{"ev": "status", "status": "error", message}` says why
    /// the subscription ended, then the channel closes.
    ///
    /// # Errors
    /// A channel the class's cluster has no code for, the bar channels (which
    /// [`LiveStream::subscribe_bars`] serves), a symbol Massive cannot spell,
    /// or an ended stream.
    pub fn subscribe_ticks(
        &self,
        channel: Channel,
        item: &Subject,
    ) -> Result<broadcast::Receiver<Value>, BrokerageError> {
        let class = crate::products::class_of(item)?;
        let cluster = Cluster::of(class)
            .filter(|cluster| channel.code(*cluster).is_some())
            .filter(|_| !matches!(channel, Channel::AggMin | Channel::AggSec))
            .ok_or_else(|| {
                BrokerageError::Unsupported(format!(
                    "massive streams no {channel:?} on {}",
                    class.wire()
                ))
            })?;
        let ticker = ws_spell(item).ok_or_else(|| crate::unspelled(item))?;
        match self.attach(cluster, (channel, ticker), None)? {
            Rx::Ticks(rx) => Ok(rx),
            Rx::Bars(_) => unreachable!("a tick channel fans out values"),
        }
    }

    /// The receiver for `sub` on `cluster`, subscribed at the vendor when it
    /// is new and the socket opened when it is the first. Subscribed under the
    /// lock, so a prune never takes a fan-out before its consumer holds it.
    fn attach(&self, cluster: Cluster, sub: Sub, bars: Option<&str>) -> Result<Rx, BrokerageError> {
        let fresh = || match bars {
            Some(symbol) => Fan::Bars {
                tx: broadcast::channel(DEPTH).0,
                symbol: symbol.to_string(),
            },
            None => Fan::Ticks(broadcast::channel(DEPTH).0),
        };
        let mut state = locked(&self.0.state);
        if let Some(why) = &state.ended {
            return Err(BrokerageError::Provider(format!(
                "the massive stream ended: {why}"
            )));
        }
        if let Some(socket) = state.sockets.get_mut(&cluster) {
            if bars.is_some() && socket.delayed {
                return Err(BrokerageError::Unsupported(format!(
                    "massive {}: the key is delayed, and bars stream real-time only",
                    cluster.path()
                )));
            }
            if let Some(fan) = socket.fans.get(&sub) {
                return Ok(fan.subscribe());
            }
            let fan = fresh();
            let rx = fan.subscribe();
            let new = unheld(cluster, &socket.fans, params(cluster, &sub, &fan));
            if !new.is_empty() {
                let _ = socket.control.send(Control::Subscribe(new));
            }
            socket.fans.insert(sub, fan);
            return Ok(rx);
        }
        let fan = fresh();
        let rx = fan.subscribe();
        let (control, orders) = mpsc::unbounded_channel();
        let id = state.next;
        state.next += 1;
        state.sockets.insert(
            cluster,
            Socket {
                id,
                control,
                fans: HashMap::from([(sub, fan)]),
                host: None,
                delayed: false,
            },
        );
        tokio::spawn(session_loop(self.0.clone(), cluster, id, orders));
        Ok(rx)
    }

    /// `sub` goes, and the socket with it when it was the last.
    fn detach(&self, cluster: Cluster, sub: &Sub) {
        let mut state = locked(&self.0.state);
        let Some(socket) = state.sockets.get_mut(&cluster) else {
            return;
        };
        let Some(fan) = socket.fans.remove(sub) else {
            return;
        };
        if socket.fans.is_empty() {
            state.sockets.remove(&cluster);
        } else {
            let gone = unheld(cluster, &socket.fans, params(cluster, sub, &fan));
            if !gone.is_empty() {
                let _ = socket.control.send(Control::Unsubscribe(gone));
            }
        }
    }
}

/// `item`'s cluster and socket ticker, else why not.
fn placed(item: &Subject) -> Result<(Cluster, String), BrokerageError> {
    item.class()
        .and_then(Cluster::of)
        .zip(ws_spell(item))
        .ok_or_else(|| crate::unspelled(item))
}

/// The key of a `timeframe` bar subscription: 1m folds `AM` and `A`, 1s is `A`.
fn bar_channel(timeframe: Timeframe) -> Result<Channel, BrokerageError> {
    match timeframe {
        Timeframe::OneMinute => Ok(Channel::AggMin),
        Timeframe::OneSecond => Ok(Channel::AggSec),
        other => Err(BrokerageError::Provider(format!(
            "massive streams 1m and 1s bars only, not {other}"
        ))),
    }
}

impl LiveStream for MassiveStream {
    fn subscribe_bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        _from_time: Option<i64>,
    ) -> BoxFut<'_, broadcast::Receiver<BarEvent>> {
        let item = item.clone();
        Box::pin(async move {
            let channel = bar_channel(timeframe)?;
            let (cluster, ticker) = placed(&item)?;
            match self.attach(cluster, (channel, ticker), Some(&item.key()))? {
                Rx::Bars(rx) => Ok(rx),
                Rx::Ticks(_) => unreachable!("a bar subscription fans out bars"),
            }
        })
    }

    fn unsubscribe(&self, item: &Subject, timeframe: Timeframe) -> BoxFut<'_, ()> {
        if let (Ok((cluster, ticker)), Ok(channel)) = (placed(item), bar_channel(timeframe)) {
            self.detach(cluster, &(channel, ticker));
        }
        Box::pin(async { Ok(()) })
    }

    fn stream_status_rx(&self, item: &Subject) -> Option<broadcast::Receiver<StreamStatus>> {
        let cluster = item.class().and_then(Cluster::of)?;
        Some(self.0.status(cluster).subscribe())
    }
}

/// Why a session stopped: the key refused, the plan's connection held
/// elsewhere (`max_connections`), or anything else. The last two a reconnect
/// may cure: the other socket may be gone.
#[derive(Debug)]
enum Session {
    Auth(String),
    Full(String),
    Lost(String),
}

type Sink = futures_util::stream::SplitSink<Ws, Message>;
type Source = futures_util::stream::SplitStream<Ws>;

/// Connect to `host`'s `cluster` and authenticate `inner`'s login, both
/// through that login.
async fn handshake(inner: &Inner, host: &str, cluster: Cluster) -> Result<(Sink, Source), Session> {
    let url = format!("{host}/{}", cluster.path());
    let lost = |e: &dyn std::fmt::Display| Session::Lost(format!("{url}: {e}"));
    let mut socket = tokio::time::timeout(inner.handshake, inner.login.dial(url.as_str(), None))
        .await
        .map_err(|e| lost(&e))?
        .map_err(|e| lost(&e))?;
    let (status, words) = status_frame(socket.ws(), inner.handshake).await?;
    if status != "connected" {
        return Err(lost(&format!("{status}: {words}")));
    }
    let auth = json!({"action": "auth", "params": inner.login.secret(KEY)});
    socket
        .authenticate(Frame::Json(auth.to_string()))
        .await
        .map_err(|e| lost(&e))?;
    let (tx, mut rx) = socket.into_ws().split();
    match status_frame(&mut rx, inner.handshake).await? {
        (status, _) if status == "auth_success" => Ok((tx, rx)),
        (status, words) if status == "auth_failed" => Err(Session::Auth(words)),
        (status, words) if status == "max_connections" => {
            Err(Session::Full(format!("{url}: max_connections: {words}")))
        }
        (status, words) => Err(lost(&format!("{status}: {words}"))),
    }
}

/// The next status element's `status` and `message`.
async fn status_frame(
    rx: &mut (impl Stream<Item = Result<Message, tungstenite::Error>> + Unpin),
    wait: Duration,
) -> Result<(String, String), Session> {
    loop {
        let frame = tokio::time::timeout(wait, rx.next())
            .await
            .map_err(|_| Session::Lost("no handshake frame".into()))?
            .ok_or_else(|| Session::Lost("closed in the handshake".into()))?
            .map_err(|e| Session::Lost(e.to_string()))?;
        let Message::Text(text) = frame else {
            continue;
        };
        let elements: Vec<Value> = serde_json::from_str(text.as_str()).unwrap_or_default();
        if let Some(status) = elements.iter().find(|e| e["ev"] == "status") {
            return Ok((
                status["status"].as_str().unwrap_or_default().to_string(),
                status["message"].as_str().unwrap_or_default().to_string(),
            ));
        }
    }
}

fn backoff(attempt: u32) -> Duration {
    let shift = attempt.saturating_sub(1).min(10);
    (BASE_BACKOFF * (1 << shift)).min(MAX_BACKOFF)
}

/// The redial count after a drop: a session that stayed up starts over.
fn next_attempt(attempt: u32, uptime: Duration) -> u32 {
    if uptime >= STABLE_SESSION {
        1
    } else {
        attempt.saturating_add(1)
    }
}

/// The wait before redial `attempt` after `why`. The server holds a dropped
/// slot 10–30 s, so `max_connections` waits the whole [`MAX_BACKOFF`] rather
/// than burn the attempts on it.
fn redial_wait(attempt: u32, why: &Session) -> Duration {
    match why {
        Session::Full(_) => MAX_BACKOFF,
        _ => backoff(attempt),
    }
}

/// One cluster's socket for as long as a consumer holds it: real-time first,
/// the delayed host once real-time refuses the key, every held subscription
/// sent again on each reconnect, for as long as a consumer holds it.
async fn session_loop(
    inner: Arc<Inner>,
    cluster: Cluster,
    id: u64,
    mut orders: mpsc::UnboundedReceiver<Control>,
) {
    let mut delayed = false;
    let mut attempt = 0;
    loop {
        while locked(&inner.state).probing.contains(&cluster) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let host = if delayed {
            &inner.hosts.1
        } else {
            &inner.hosts.0
        };
        let up_since = Instant::now();
        match run(&inner, cluster, id, &mut orders, host, delayed).await {
            Ok(()) => return,
            // It costs no attempt: the delayed host is the rest of the answer.
            Err(Session::Auth(words)) if !delayed => {
                log::info!("massive {}: real-time refused ({words})", cluster.path());
                if !to_delayed(&inner, cluster, id, &words) {
                    return;
                }
                delayed = true;
            }
            Err(Session::Auth(words)) => {
                return close(&inner, cluster, id, &format!("auth_failed: {words}"));
            }
            Err(lost @ (Session::Full(_) | Session::Lost(_))) => {
                let (Session::Full(why) | Session::Lost(why)) = &lost else {
                    unreachable!("matched above")
                };
                attempt = next_attempt(attempt, up_since.elapsed());
                log::warn!("massive {}: {why}; reconnecting", cluster.path());
                let _ = inner.status(cluster).send(StreamStatus::Reconnecting);
                tokio::time::sleep(redial_wait(attempt, &lost)).await;
                if !prune(&inner, cluster, id) {
                    return;
                }
            }
        }
    }
}

/// Real-time refused the key: bars lapse rather than
/// arrive 15 minutes late, and ticks go on to the delayed host. `false` when
/// nothing is left to take there.
fn to_delayed(inner: &Inner, cluster: Cluster, id: u64, words: &str) -> bool {
    let mut state = locked(&inner.state);
    let Some(socket) = state.sockets.get_mut(&cluster).filter(|s| s.id == id) else {
        return false;
    };
    socket.delayed = true;
    let why = format!("real-time refused the key ({words}); bars stream real-time only");
    socket.fans.retain(|_, fan| {
        let bars = matches!(fan, Fan::Bars { .. });
        if bars {
            fan.lapse(&why);
        }
        !bars
    });
    if socket.fans.is_empty() {
        state.sockets.remove(&cluster);
        return false;
    }
    true
}

/// `cluster`'s socket is over: its consumers lapse with `why`.
fn close(inner: &Inner, cluster: Cluster, id: u64, why: &str) {
    log::warn!("massive {}: {why}", cluster.path());
    let mut state = locked(&inner.state);
    if state.sockets.get(&cluster).is_some_and(|s| s.id == id)
        && let Some(socket) = state.sockets.remove(&cluster)
    {
        for fan in socket.fans.values() {
            fan.lapse(why);
        }
    }
}

/// Drop the fan-outs no consumer holds, unsubscribing them; `false` once the
/// socket is wanted no more (every one gone, or the entry not this session's).
fn prune(inner: &Inner, cluster: Cluster, id: u64) -> bool {
    let mut state = locked(&inner.state);
    let Some(socket) = state.sockets.get_mut(&cluster).filter(|s| s.id == id) else {
        return false;
    };
    let gone: Vec<Sub> = socket
        .fans
        .iter()
        .filter(|(_, fan)| !fan.held())
        .map(|(sub, _)| sub.clone())
        .collect();
    let params: Vec<String> = gone
        .iter()
        .filter_map(|sub| Some(params(cluster, sub, &socket.fans.remove(sub)?)))
        .flatten()
        .collect();
    let params = unheld(cluster, &socket.fans, params);
    if socket.fans.is_empty() {
        state.sockets.remove(&cluster);
        return false;
    }
    if !params.is_empty() {
        let _ = socket.control.send(Control::Unsubscribe(params));
    }
    true
}

async fn send(tx: &mut Sink, action: &str, params: &[String]) -> Result<(), Session> {
    if params.is_empty() {
        return Ok(());
    }
    tx.send(Message::text(
        json!({"action": action, "params": params.join(",")}).to_string(),
    ))
    .await
    .map_err(|e| Session::Lost(format!("{action}: {e}")))
}

/// One connection: authenticate, subscribe everything held, route frames until
/// the socket drops (`Err`) or no consumer is left (`Ok`).
async fn run(
    inner: &Inner,
    cluster: Cluster,
    id: u64,
    orders: &mut mpsc::UnboundedReceiver<Control>,
    host: &str,
    delayed: bool,
) -> Result<(), Session> {
    let (mut tx, mut rx) = handshake(inner, host, cluster).await?;
    // The held set is the truth: whatever was queued while down is in it.
    loop {
        match orders.try_recv() {
            Ok(_) => {}
            Err(mpsc::error::TryRecvError::Empty) => break,
            Err(mpsc::error::TryRecvError::Disconnected) => return Ok(()),
        }
    }
    let held: Vec<Vec<String>> = {
        let mut state = locked(&inner.state);
        let Some(socket) = state.sockets.get_mut(&cluster).filter(|s| s.id == id) else {
            return Ok(());
        };
        socket.host = Some(if delayed {
            cluster.delayed()
        } else {
            Access::Realtime
        });
        let mut seen = HashSet::new();
        (socket.fans.iter())
            .map(|(sub, fan)| {
                let mut params = params(cluster, sub, fan);
                params.retain(|p| seen.insert(p.clone()));
                params
            })
            .collect()
    };
    // Every subscribed param not yet answered by a status, oldest first.
    let mut waiting = VecDeque::new();
    for params in held {
        send(&mut tx, "subscribe", &params).await?;
        waiting.extend(params);
    }
    let _ = inner.status(cluster).send(StreamStatus::Connected);
    // Dropped with the connection: a fold missing seconds is not the minute.
    let mut forming: HashMap<String, Forming> = HashMap::new();
    let mut sweep = tokio::time::interval(PRUNE);
    let mut release = tokio::time::interval(inner.grace / 10);
    let deadline = inner.deadline;
    let beat = deadline / 3;
    let mut ping = tokio::time::interval_at(tokio::time::Instant::now() + beat, beat);
    let mut heard = tokio::time::Instant::now();
    loop {
        tokio::select! {
            order = orders.recv() => match order {
                None => {
                    let _ = tx.close().await;
                    return Ok(());
                }
                Some(Control::Subscribe(params)) => {
                    send(&mut tx, "subscribe", &params).await?;
                    waiting.extend(params);
                }
                Some(Control::Unsubscribe(params)) => send(&mut tx, "unsubscribe", &params).await?,
            },
            _ = ping.tick() => tx
                .send(Message::Ping(Vec::new().into()))
                .await
                .map_err(|e| Session::Lost(format!("ping: {e}")))?,
            frame = tokio::time::timeout_at(heard + deadline, rx.next()) => {
                let frame = frame
                    .map_err(|_| Session::Lost(format!("no frame in {deadline:?}")))?;
                heard = tokio::time::Instant::now();
                let frame = frame
                    .ok_or_else(|| Session::Lost("the socket ended".into()))?
                    .map_err(|e| Session::Lost(e.to_string()))?;
                match frame {
                    Message::Text(text) => {
                        let elements: Vec<Value> = serde_json::from_str(text.as_str()).unwrap_or_default();
                        for element in &elements {
                            route(inner, cluster, id, element, &mut forming, &mut waiting)?;
                        }
                    }
                    Message::Ping(p) => tx
                        .send(Message::Pong(p))
                        .await
                        .map_err(|e| Session::Lost(format!("pong: {e}")))?,
                    Message::Close(c) => return Err(Session::Lost(format!("closed: {c:?}"))),
                    _ => {}
                }
            }
            _ = sweep.tick() => {
                if !prune(inner, cluster, id) {
                    let _ = tx.close().await;
                    return Ok(());
                }
            }
            _ = release.tick() => {
                for minute in forming.values_mut() {
                    minute.release(false);
                }
            }
        }
    }
}

/// One ticker's minute as its second aggregates fold it. Weak, so a fan-out
/// the stream let go closes for its consumer.
struct Forming {
    tx: broadcast::WeakSender<BarEvent>,
    symbol: String,
    fold: OHLCV,
    /// The newest minute whose `AM` landed.
    closed: i64,
    /// The minute whose `AM` the fold waits for, and since when.
    awaiting: Option<(i64, Instant)>,
    /// [`Inner::grace`].
    grace: Duration,
}

impl Forming {
    fn new(tx: &broadcast::Sender<BarEvent>, symbol: String, fold: OHLCV, grace: Duration) -> Self {
        Self {
            tx: tx.downgrade(),
            symbol,
            fold,
            closed: i64::MIN,
            awaiting: None,
            grace,
        }
    }

    /// Send the fold unless it waits on the last minute's `AM`, which `force`
    /// or the grace ends.
    fn release(&mut self, force: bool) {
        match self.awaiting {
            Some((_, since)) if !force && since.elapsed() < self.grace => {}
            Some(_) => {
                self.awaiting = None;
                self.send(self.fold, false);
            }
            None if force => self.send(self.fold, false),
            None => {}
        }
    }

    fn send(&self, bar: OHLCV, is_closed: bool) {
        if let Some(tx) = self.tx.upgrade() {
            let _ = tx.send(snapshot(
                self.symbol.clone(),
                Timeframe::OneMinute,
                bar,
                is_closed,
            ));
        }
    }

    /// One second aggregate into the minute it starts in. A new minute waits
    /// on the old one's `AM`, since the hub's relay closes a minute at the
    /// next one's first forming frame.
    fn second(&mut self, second: OHLCV) {
        let minute = second.time.div_euclid(60) * 60;
        if minute <= self.closed {
            return;
        }
        if self.fold.time == minute {
            self.fold.high = self.fold.high.max(second.high);
            self.fold.low = self.fold.low.min(second.low);
            self.fold.close = second.close;
            self.fold.volume += second.volume;
        } else if minute > self.fold.time {
            let last = self.fold.time;
            self.fold = OHLCV {
                time: minute,
                vwap: None,
                ..second
            };
            if self.closed < last {
                let since = self.awaiting.map_or_else(Instant::now, |(_, since)| since);
                self.awaiting = Some((last, since));
            }
        } else {
            return;
        }
        match self.awaiting {
            Some(_) => self.release(false),
            None => self.release(true),
        }
    }

    /// The vendor's closed minute: it goes first, then the fold it held.
    fn minute(&mut self, bar: OHLCV) {
        self.send(bar, true);
        self.closed = self.closed.max(bar.time);
        if self.awaiting.is_some_and(|(minute, _)| minute <= bar.time) {
            self.release(true);
        }
    }
}

/// One frame element to its fan-out. A status is logged, never fanned; a
/// `success` or `error` answers a subscribe ([`answer`]), and
/// `max_connections` ends the connection.
fn route(
    inner: &Inner,
    cluster: Cluster,
    id: u64,
    element: &Value,
    forming: &mut HashMap<String, Forming>,
    waiting: &mut VecDeque<String>,
) -> Result<(), Session> {
    let ev = element["ev"].as_str().unwrap_or_default();
    if ev == "status" {
        let words = element["message"].as_str().unwrap_or_default();
        match element["status"].as_str().unwrap_or_default() {
            "success" => answer(inner, cluster, id, None, waiting),
            "error" => answer(inner, cluster, id, Some(words), waiting),
            "max_connections" => return Err(Session::Full(format!("max_connections: {words}"))),
            status => log::debug!("massive {}: {status}: {words}", cluster.path()),
        }
        return Ok(());
    }
    let Some(channel) = Channel::of_code(ev, cluster) else {
        return Ok(());
    };
    let Some(ticker) = ["sym", "pair", "T"]
        .into_iter()
        .find_map(|field| element[field].as_str())
    else {
        return Ok(());
    };
    let (fan, seconds) = {
        let state = locked(&inner.state);
        let fans = state
            .sockets
            .get(&cluster)
            .filter(|s| s.id == id)
            .map(|s| &s.fans);
        let held = |channel| fans.and_then(|f| f.get(&(channel, ticker.to_string())).cloned());
        match channel {
            Channel::AggMin | Channel::AggSec => (held(Channel::AggMin), held(Channel::AggSec)),
            other => (held(other), None),
        }
    };
    if let Some(Fan::Bars { tx, symbol }) = seconds
        && let Some(second) = bar(element)
    {
        let _ = tx.send(snapshot(symbol, Timeframe::OneSecond, second, true));
    }
    match (fan, channel) {
        (Some(Fan::Ticks(tx)), _) => {
            let _ = tx.send(element.clone());
        }
        (Some(Fan::Bars { tx, symbol }), Channel::AggMin) => {
            let Some(bar) = bar(element) else {
                return Ok(());
            };
            match forming.get_mut(ticker) {
                Some(minute) => {
                    minute.tx = tx.downgrade();
                    minute.minute(bar);
                }
                None => {
                    let _ = tx.send(snapshot(symbol, Timeframe::OneMinute, bar, true));
                }
            }
        }
        (Some(Fan::Bars { tx, symbol }), _) => {
            let Some(second) = bar(element) else {
                return Ok(());
            };
            match forming.get_mut(ticker) {
                Some(minute) => {
                    minute.tx = tx.downgrade();
                    minute.second(second);
                }
                None => {
                    let fold = OHLCV {
                        time: second.time.div_euclid(60) * 60,
                        vwap: None,
                        ..second
                    };
                    forming
                        .entry(ticker.to_string())
                        .or_insert(Forming::new(&tx, symbol, fold, inner.grace))
                        .release(true);
                }
            }
        }
        (None, _) => {}
    }
    Ok(())
}

/// A `success` or an `error` (`Some(words)`) answers the subscribed params it
/// names, token for token, else the oldest still `waiting`; an error ends the
/// subscriptions holding what it answered, with its words. The socket lives on.
fn answer(
    inner: &Inner,
    cluster: Cluster,
    id: u64,
    error: Option<&str>,
    waiting: &mut VecDeque<String>,
) {
    let words = error.unwrap_or_default();
    let named: HashSet<&str> = words
        .split(|c: char| c == ',' || c.is_whitespace())
        .map(|token| token.trim_end_matches('.'))
        .filter(|token| {
            token
                .split_once('.')
                .is_some_and(|(code, _)| Channel::of_code(code, cluster).is_some())
        })
        .collect();
    let answered: Vec<String> = if named.is_empty() {
        waiting.pop_front().into_iter().collect()
    } else {
        waiting.retain(|p| !named.contains(p.as_str()));
        named.iter().map(|p| (*p).to_string()).collect()
    };
    let Some(words) = error else {
        return;
    };
    log::warn!("massive {}: error: {words}", cluster.path());
    let mut state = locked(&inner.state);
    let Some(socket) = state.sockets.get_mut(&cluster).filter(|s| s.id == id) else {
        return;
    };
    let ended: Vec<Sub> = socket
        .fans
        .iter()
        .filter(|(sub, fan)| {
            params(cluster, sub, fan)
                .iter()
                .any(|p| answered.contains(p))
        })
        .map(|(sub, _)| sub.clone())
        .collect();
    for sub in ended {
        if let Some(fan) = socket.fans.remove(&sub) {
            fan.lapse(words);
        }
    }
    if socket.fans.is_empty() {
        state.sockets.remove(&cluster);
    }
}

/// An aggregate element's bar at its start `s` (epoch ms); an index carries
/// no `v`. A negative volume is logged and dropped.
fn bar(element: &Value) -> Option<OHLCV> {
    let volume = px::from_json(&element["v"]).unwrap_or_default();
    let volume = px::count("massive", volume, element["pair"].is_string())
        .map_err(|e| log::warn!("{e}"))
        .ok()?;
    Some(OHLCV {
        time: element["s"].as_i64()?.div_euclid(1000),
        open: px::from_json(&element["o"])?,
        high: px::from_json(&element["h"])?,
        low: px::from_json(&element["l"])?,
        close: px::from_json(&element["c"])?,
        volume,
        vwap: px::from_json(&element["vw"]),
        ..OHLCV::default()
    })
}

fn snapshot(symbol: String, timeframe: Timeframe, bar: OHLCV, is_closed: bool) -> BarEvent {
    BarEvent::Live(BarSnapshot {
        symbol,
        timeframe,
        bar,
        is_closed,
    })
}

#[cfg(test)]
pub(crate) mod tests;
