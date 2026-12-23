//! Databento live: 1m bars behind [`taji_brokerage::traits::LiveStream`], and
//! the record schemas (`trades`, `mbp-1`, `mbp-10`, `cmbp-1`, `status`) as
//! [`Tick`]s through [`DatabentoStream::subscribe_records`].
//!
//! The `dbn` types come through `databento::dbn`, the vendor's own re-export,
//! and each record reads as its history row does ([`crate::record_of`],
//! [`crate::status_of`], [`crate::bar_of`]).
//!
//! A live connection binds one dataset, so there is ONE session per dataset per
//! process: the first subscriber opens it and later ones are added to the
//! running session (the vendor client chunks a subscribe at 500 symbols per
//! message itself). Every `(schema, symbol)` fans out to its own consumers and
//! is subscribed once while any consumer holds it: a re-attach shares the
//! gateway's subscription, never a second that would deliver every record
//! twice, and the session unsubscribes it at its first prune (`PRUNE`) after
//! the last consumer goes.
//!
//! A dropped session is dialled again on a fresh connection, backing off to
//! `MAX_BACKOFF`, every held subscription sent again; it ends for good only
//! when the gateway refuses the key, and once no consumer is left it lets its
//! dataset go, so a later subscriber opens a fresh session.
//!
//! The shared sessions are real time only. A replay (`start`, inside the
//! gateway's intraday window, [`REPLAY_SECS`]) runs on a session of its own, so
//! its history never reaches a real-time consumer. So does each symbol's `mbo`
//! ([`DatabentoStream::orders`]): a snapshot is asked before `start`, the one
//! sequence the vendor documents, and a stalled book stalls that symbol alone.

use std::collections::HashMap;
use std::str::FromStr as _;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use databento::dbn::{
    self, ErrorCode, ErrorRec as _, RecordRef, SType, Schema, SymbolIndex as _, rtype,
};
use databento::live::Subscription;
use databento::{LiveClient, Symbols};
use taji_plugin::vendor::brokerage::data_request::Access;
use taji_plugin::vendor::brokerage::egress::Login;
use taji_plugin::vendor::brokerage::queue::Spend;
use taji_plugin::vendor::brokerage::traits::LiveStream;
use taji_plugin::vendor::brokerage::{
    BarEvent, BrokerageError, InstrumentClass, StreamStatus, Subject,
};
use taji_plugin::vendor::types::{BarSnapshot, Timeframe};
use taji_plugin::vendor::{OrderAction, OrderEvent, TickTx};
use tokio::sync::{broadcast, mpsc};

use crate::{BoxFut, DATASET, KEY, Record, Status, bar_of, mbo, record_of, status_of, typed};

/// How many events one fan-out buffers per consumer. A closed 1m bar is one
/// event a minute, so this is a full RTH session; a record schema is a burst
/// buffer, and a consumer that lags it past this hears `Lagged`.
const DEPTH: usize = 512;

/// The first redial waits the second the vendor asks before a reconnect,
/// which also keeps under its 5 connects/s per IP.
const BASE_BACKOFF: Duration = Duration::from_secs(1);
const MAX_BACKOFF: Duration = Duration::from_secs(30);
/// A session this long stayed up: the next drop starts the backoff over.
const STABLE_SESSION: Duration = Duration::from_secs(60);

/// How often a session lets go of the fan-outs no consumer holds: a consumer
/// leaves by dropping its receiver, which tells the stream nothing.
const PRUNE: Duration = Duration::from_secs(5);

/// How long a session waits on the gateway before it is lost: its default 30 s
/// heartbeat plus the vendor client's 5 s margin (databento 0.65
/// `live/client.rs` `heartbeat_timeout`). The client's own timeout restarts
/// with every `next_record` call, which each prune and order cancels.
const SILENCE: Duration = Duration::from_secs(35);

/// The record schemas [`DatabentoStream::subscribe_records`] streams.
const RECORDS: [Schema; 5] = [
    Schema::Trades,
    Schema::Mbp1,
    Schema::Mbp10,
    Schema::Cmbp1,
    Schema::Status,
];

/// How far back a replay's `start` reaches: the live gateway serves the last
/// 24 hours, the historical API everything older (`databento` 0.64
/// `README.md`: "historical client for data older than 24 hours", "live client
/// for real-time and intraday historical data").
pub const REPLAY_SECS: i64 = 86_400;

/// One streamed record: a book or print (`trades`, `mbp-*`, `cmbp-1`), or a
/// trading-state change (`status`).
#[derive(Debug, Clone, PartialEq)]
pub enum Tick {
    Record(Record),
    Status(Status),
}

/// The datasets the probe connects to, each with the class it grants. A live
/// session binds one dataset, and a plan may cover the equities or the CME
/// futures alone.
pub const PROBED: [(&str, InstrumentClass); 2] = [
    (DATASET, InstrumentClass::Equity),
    ("GLBX.MDP3", InstrumentClass::Future),
];

/// One live connect and authenticate per [`PROBED`] dataset, each then closed:
/// the access of every class whose dataset answered either way. The gateway
/// authenticating the key is a plan on it, `realtime`; a refusal is not, and
/// history on it is still bought ad hoc, `history`.
///
/// This is the whole of how a plan is detected — no plan word is ever typed.
///
/// # Errors
/// No dataset answered: the gateway was unreachable, or the key was malformed
/// or not revealed before it was ever sent. The caller leaves the plan
/// unknown; it is not a refusal.
pub async fn probe(login: &Login) -> Result<Vec<(InstrumentClass, Access)>, BrokerageError> {
    let mut grants = Vec::new();
    let mut last = None;
    for (dataset, class) in PROBED {
        let answer = open(login, None, dataset).await;
        match (access_of(&answer), answer) {
            (Some(access), answer) => {
                grants.push((class, access));
                if let Ok(mut client) = answer {
                    let _ = client.close().await;
                }
            }
            (None, answer) => last = answer.err().map(|why| format!("{dataset}: {why}")),
        }
    }
    match (grants.is_empty(), last) {
        (true, Some(why)) => Err(BrokerageError::Provider(format!("databento live: {why}"))),
        _ => Ok(grants),
    }
}

/// One dataset's connect: authenticated is a plan on it, an auth refusal is
/// not, anything else answered neither.
fn access_of<T>(answer: &databento::Result<T>) -> Option<Access> {
    match answer {
        Ok(_) => Some(Access::Realtime),
        Err(databento::Error::Auth(_)) => Some(Access::History),
        Err(_) => None,
    }
}

/// One subscription on a dataset's session: a schema and a raw symbol.
type Sub = (Schema, String);

/// What a subscriber asks of a running session: subscribe the gateway to one
/// more schema and symbol.
struct Control(Sub);

/// One subscription's consumers: bars for `ohlcv-1m`, ticks for the rest.
#[derive(Clone)]
enum Fan {
    Bars(broadcast::Sender<BarEvent>),
    Ticks(broadcast::Sender<Tick>),
}

impl Fan {
    fn held(&self) -> bool {
        match self {
            Self::Bars(tx) => tx.receiver_count() > 0,
            Self::Ticks(tx) => tx.receiver_count() > 0,
        }
    }
}

/// One dataset's session and its fan-outs.
#[derive(Default)]
struct Feed {
    fans: HashMap<Sub, Fan>,
    /// Every subscription the gateway carries on this session.
    subscribed: std::collections::HashSet<Sub>,
    /// Set when the gateway refused the key. Every later subscriber is refused
    /// rather than handed a receiver nothing will ever send to; a new key
    /// seats a new plane.
    ended: bool,
    /// The session's control channel, opened by the first subscriber. The
    /// session ends only under this lock, clearing it or the whole feed.
    control: Option<mpsc::UnboundedSender<Control>>,
}

/// Every dataset's feed under ONE lock: whether a subscription is new and
/// whether its session exists is one decision, and two locks would open it to
/// two sessions or a double subscribe.
type State = HashMap<String, Feed>;

/// Databento's live plane: one session per dataset, one fan-out per
/// subscription.
pub struct DatabentoStream {
    login: Login,
    /// The gateway's address; `None` is the vendor's own for the dataset.
    gateway: Option<String>,
    /// [`SILENCE`], but in tests.
    silence: Duration,
    state: Arc<Mutex<State>>,
    status: broadcast::Sender<StreamStatus>,
}

impl std::fmt::Debug for DatabentoStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DatabentoStream").finish_non_exhaustive()
    }
}

impl DatabentoStream {
    /// The live plane over one login. Nothing connects until the first
    /// subscriber.
    #[must_use]
    pub fn new(login: Login) -> Self {
        Self {
            login,
            gateway: None,
            silence: SILENCE,
            state: Arc::new(Mutex::new(State::new())),
            status: broadcast::channel(DEPTH).0,
        }
    }

    /// The plane against `gateway` instead of the vendor's: a loopback fake.
    #[cfg(test)]
    fn at(login: Login, gateway: &str) -> Self {
        Self {
            gateway: Some(gateway.to_string()),
            ..Self::new(login)
        }
    }

    /// The `stream` row: the distinct symbols the sessions carry now; no
    /// quota, the vendor states none.
    #[must_use]
    pub fn spend(&self) -> Spend {
        let state = locked(&self.state);
        let carried: std::collections::HashSet<(&str, &str)> = (state.iter())
            .filter(|(_, feed)| !feed.ended)
            .flat_map(|(dataset, feed)| {
                (feed.subscribed.iter()).map(|(_, symbol)| (dataset.as_str(), symbol.as_str()))
            })
            .collect();
        Spend::symbols(carried.len(), None)
            .as_scope("stream", &["bars", "quotes", "trades", "depth"])
    }

    /// `schema` (`trades`, `mbp-1`, `mbp-10`, `cmbp-1` or `status`) for one
    /// raw symbol (`crate::raw_symbol`) on `dataset`'s session, as [`Tick`]s —
    /// the same rows `timeseries.get_range` answers for that schema. A `start`
    /// (UTC seconds, inside [`REPLAY_SECS`]) replays from there on a session
    /// of its own; the channel closes when that session ends.
    ///
    /// # Errors
    /// Another schema, a `start` outside the replay window, or a dataset whose
    /// key the gateway refused.
    pub async fn subscribe_records(
        &self,
        dataset: &str,
        schema: &str,
        symbol: &str,
        start: Option<i64>,
    ) -> Result<broadcast::Receiver<Tick>, BrokerageError> {
        let schema = Schema::from_str(schema)
            .ok()
            .filter(|schema| RECORDS.contains(schema))
            .ok_or_else(|| {
                BrokerageError::Provider(format!(
                    "databento streams trades, mbp-1, mbp-10, cmbp-1 and status records, \
                     not {schema}"
                ))
            })?;
        let sub = (schema, symbol.to_string());
        if let Some(start) = start {
            let start = replay_start(start, now_secs())?;
            let tx = broadcast::channel(DEPTH).0;
            let rx = tx.subscribe();
            tokio::spawn(replay(
                self.login.clone(),
                self.gateway.clone(),
                dataset.to_string(),
                sub,
                start,
                tx,
            ));
            return Ok(rx);
        }
        self.attach(
            dataset,
            sub,
            || Fan::Ticks(broadcast::channel(DEPTH).0),
            |fan| match fan {
                Fan::Ticks(tx) => tx.subscribe(),
                Fan::Bars(_) => unreachable!("a record schema fans out ticks"),
            },
        )
    }

    /// `rx` of the fan-out for `sub` on `dataset`, made by `fresh` and
    /// subscribed at the gateway when it is new, the session opened when it
    /// is the first. The receiver is taken under the lock, so a prune never
    /// sees the fan-out unheld in between.
    fn attach<R>(
        &self,
        dataset: &str,
        sub: Sub,
        fresh: impl FnOnce() -> Fan,
        rx: impl FnOnce(&Fan) -> R,
    ) -> Result<R, BrokerageError> {
        let mut state = locked(&self.state);
        let feed = state.entry(dataset.to_string()).or_default();
        if feed.ended {
            return Err(BrokerageError::Provider(format!(
                "databento live on {dataset}: the gateway refused the key"
            )));
        }
        if let Some(fan) = feed.fans.get(&sub) {
            return Ok(rx(fan));
        }
        let fan = fresh();
        let held = rx(&fan);
        feed.fans.insert(sub.clone(), fan);
        if !feed.subscribed.insert(sub.clone()) {
            return Ok(held);
        }
        match feed.control.as_ref() {
            // The session ends only under this lock, taking `control` with it,
            // so the send cannot fail.
            Some(control) => {
                let _ = control.send(Control(sub));
            }
            None => {
                let (control, orders) = mpsc::unbounded_channel();
                tokio::spawn(session_loop(
                    self.login.clone(),
                    self.gateway.clone(),
                    self.silence,
                    dataset.to_string(),
                    self.state.clone(),
                    self.status.clone(),
                    orders,
                ));
                feed.control = Some(control);
            }
        }
        Ok(held)
    }

    /// `symbol`'s (a raw symbol) order events on `dataset` into `tx`'s book,
    /// on a session of its own: each connection opens on the gateway's
    /// snapshot, so with `Clear`, and a lost one sends `Gap` before it is
    /// dialled again after [`backoff`]. A record whose book may be bad
    /// (`F_MAYBE_BAD_BOOK`) redials once; until a live record comes without
    /// the bit, later ones send their `Gap` alone. Answers why it ended: the
    /// gateway refused the key or the symbol, or `tx` has no book.
    pub async fn orders(&self, dataset: &str, symbol: &str, tx: &TickTx) -> String {
        let mut seen = Seen {
            armed: true,
            stamp: 0,
        };
        let mut attempt = 0;
        loop {
            let up_since = Instant::now();
            let connection = book(
                &self.login,
                self.gateway.as_deref(),
                self.silence,
                dataset,
                symbol,
                tx,
                &mut seen,
            );
            let why = match connection.await {
                Over::Idle => return "no book is attached".to_string(),
                Over::Refused(why) => return why,
                Over::Lost(why) => why,
            };
            // `last`: the book as it stands is whole, marked suspect, until
            // the redial's snapshot clears it.
            let gap = OrderEvent {
                ts_event: seen.stamp,
                action: OrderAction::Gap,
                order_id: 0,
                bid: false,
                price: rust_decimal::Decimal::ZERO,
                size: rust_decimal::Decimal::ZERO,
                last: true,
            };
            if tx.order(gap).await.is_err() {
                return "no book is attached".to_string();
            }
            attempt = next_attempt(attempt, up_since.elapsed());
            log::warn!("databento orders {dataset} {symbol}: {why}; reconnecting");
            tokio::time::sleep(backoff(attempt)).await;
        }
    }

    /// The fan-out goes; the session's next prune unsubscribes the gateway.
    fn detach(&self, dataset: &str, sub: &Sub) {
        if let Some(feed) = locked(&self.state).get_mut(dataset) {
            feed.fans.remove(sub);
        }
    }
}

fn locked<T>(lock: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    lock.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl LiveStream for DatabentoStream {
    fn subscribe_bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        _from_time: Option<i64>,
    ) -> BoxFut<'_, broadcast::Receiver<BarEvent>> {
        let symbol = raw(item);
        Box::pin(async move {
            let symbol = symbol?;
            if timeframe != Timeframe::OneMinute {
                return Err(BrokerageError::Provider(format!(
                    "databento streams ohlcv-1m only, not {timeframe}"
                )));
            }
            self.attach(
                DATASET,
                (Schema::Ohlcv1M, symbol),
                || Fan::Bars(broadcast::channel(DEPTH).0),
                |fan| match fan {
                    Fan::Bars(tx) => tx.subscribe(),
                    Fan::Ticks(_) => unreachable!("ohlcv-1m fans out bars"),
                },
            )
        })
    }

    fn unsubscribe(&self, item: &Subject, _timeframe: Timeframe) -> BoxFut<'_, ()> {
        if let Ok(symbol) = raw(item) {
            self.detach(DATASET, &(Schema::Ohlcv1M, symbol));
        }
        Box::pin(async { Ok(()) })
    }

    fn stream_status_rx(&self, _item: &Subject) -> Option<broadcast::Receiver<StreamStatus>> {
        Some(self.status.subscribe())
    }
}

/// `item`'s raw symbol ([`crate::spell`]), the one stype the bar stream asks.
fn raw(item: &Subject) -> Result<String, BrokerageError> {
    match crate::spell(item) {
        Some((crate::Stype::RawSymbol, symbol)) => Ok(symbol),
        _ => Err(BrokerageError::Unsupported(format!(
            "databento streams no bars of {item}"
        ))),
    }
}

/// One subscription, real time only.
fn one((schema, symbol): &Sub) -> Subscription {
    Subscription::builder()
        .symbols(Symbols::from(symbol.as_str()))
        .schema(*schema)
        .stype_in(SType::RawSymbol)
        .build()
}

fn now_secs() -> i64 {
    chrono::DateTime::<chrono::Utc>::from(taji_plugin::clock::system_now()).timestamp()
}

/// `start` as the gateway's replay start, refused outside the last
/// [`REPLAY_SECS`] before `now` or after it.
fn replay_start(start: i64, now: i64) -> Result<chrono::DateTime<chrono::Utc>, BrokerageError> {
    if start < now - REPLAY_SECS || start > now {
        return Err(BrokerageError::Provider(format!(
            "a databento replay starts inside the last {REPLAY_SECS} s; {start} is outside it"
        )));
    }
    chrono::DateTime::from_timestamp(start, 0)
        .ok_or_else(|| BrokerageError::Provider(format!("replay start {start} is not a time")))
}

/// One replay on a session of its own: from `start` through real time, until
/// the gateway ends it or no consumer is left. Nothing reconnects: a second
/// replay would deliver the span again.
async fn replay(
    login: Login,
    gateway: Option<String>,
    dataset: String,
    sub: Sub,
    start: chrono::DateTime<chrono::Utc>,
    tx: broadcast::Sender<Tick>,
) {
    let subscription = Subscription::builder()
        .symbols(Symbols::from(sub.1.as_str()))
        .schema(sub.0)
        .stype_in(SType::RawSymbol)
        .start(start)
        .build();
    let mut client = match open(&login, gateway.as_deref(), &dataset).await {
        Ok(client) => client,
        Err(why) => return log::warn!("databento replay {dataset}: no session ({why})"),
    };
    if let Err(why) = async {
        client.subscribe(subscription).await?;
        client.start().await
    }
    .await
    {
        return log::warn!("databento replay {dataset}: refused ({why})");
    }
    let mut symbols = dbn::PitSymbolMap::new();
    while let Ok(Some(record)) = client.next_record().await {
        let _ = symbols.on_record(record);
        let read = match (symbols.get_for_rec(&record)).map(|symbol| event(&record, symbol)) {
            Some(Err(why)) => return log::warn!("databento replay {dataset}: {why}"),
            Some(Ok(read)) => read,
            None => None,
        };
        let Some((_, Event::Tick(tick))) = read else {
            continue;
        };
        if tx.send(tick).is_err() {
            break;
        }
    }
    let _ = client.close().await;
}

/// What a by-order session carries from one connection to the next.
struct Seen {
    /// Whether a bad-book record redials: unset by the redial, set again by a
    /// live record without the bit.
    armed: bool,
    /// The newest record's `ts_event`, the stamp of a lost connection's `Gap`.
    stamp: i64,
}

/// One connection of [`DatabentoStream::orders`]: `mbo` of `symbol` from its
/// snapshot, each record's events sent to `tx`'s book, until the connection
/// drops, a bad-book record redials, or the session ends.
async fn book(
    login: &Login,
    gateway: Option<&str>,
    silence: Duration,
    dataset: &str,
    symbol: &str,
    tx: &TickTx,
    seen: &mut Seen,
) -> Over {
    let mut client = match open(login, gateway, dataset).await {
        Ok(client) => client,
        Err(databento::Error::Auth(why)) => {
            return Over::Refused(format!("the gateway refused the key ({why})"));
        }
        Err(why) => return Over::Lost(format!("no session ({why})")),
    };
    let subscription = Subscription::builder()
        .symbols(Symbols::from(symbol))
        .schema(Schema::Mbo)
        .stype_in(SType::RawSymbol)
        .use_snapshot(true)
        .build();
    if let Err(why) = async {
        client.subscribe(subscription).await?;
        client.start().await
    }
    .await
    {
        return Over::Lost(format!("session refused ({why})"));
    }
    let mut out = Vec::new();
    let over = 'read: loop {
        let record = match tokio::time::timeout(silence, client.next_record()).await {
            Err(_) => break Over::Lost(format!("no record in {silence:?}")),
            Ok(Ok(Some(record))) => record,
            Ok(Ok(None)) => break Over::Lost("the gateway closed the connection".to_string()),
            Ok(Err(why)) => break Over::Lost(why.to_string()),
        };
        match typed::<dbn::ErrorMsg>(&record) {
            Ok(Some(error)) => {
                let why = error.err().unwrap_or_default().to_string();
                match error.code().ok() {
                    // A redial would be refused the same.
                    Some(
                        ErrorCode::AuthFailed
                        | ErrorCode::ApiKeyDeactivated
                        | ErrorCode::SymbolResolutionFailed
                        | ErrorCode::InvalidSubscription,
                    ) => break Over::Refused(why),
                    _ => log::warn!("databento orders {dataset} {symbol}: {why}"),
                }
                continue;
            }
            Ok(None) => {}
            Err(why) => break Over::Lost(why.to_string()),
        }
        let msg = match typed::<dbn::MboMsg>(&record) {
            Ok(Some(msg)) => msg,
            Ok(None) => continue,
            Err(why) => break Over::Lost(why.to_string()),
        };
        let mut bad = false;
        mbo::events(msg, &mut bad, &mut out);
        seen.stamp = msg.hd.ts_event as i64;
        let snapshot = msg.flags.is_snapshot();
        for event in out.drain(..) {
            if tx.order(event).await.is_err() {
                break 'read Over::Idle;
            }
        }
        if bad && seen.armed {
            seen.armed = false;
            break Over::Lost("the gateway marked the book maybe bad".to_string());
        }
        // A snapshot record is no sign of healing: the redial's own snapshot
        // would re-arm it on every connection.
        seen.armed |= !bad && !snapshot;
    };
    let _ = client.close().await;
    over
}

/// Connect and authenticate. Split out so [`probe`] and the sessions share one
/// definition of what a Databento live connection is. A refused reveal is no
/// `Auth` answer, which [`access_of`] would read as a plan.
async fn open(
    login: &Login,
    gateway: Option<&str>,
    dataset: &str,
) -> databento::Result<LiveClient> {
    let builder = LiveClient::builder();
    let builder = match gateway {
        Some(addr) => builder.addr(addr).await?,
        None => builder,
    };
    builder
        .key(
            &*login
                .reveal(KEY)
                .map_err(|e| databento::Error::Internal(e.to_string()))?,
        )?
        .dataset(dataset)
        .build()
        .await
}

/// What one decoded record is, and whose.
enum Event {
    Bar(BarEvent),
    Tick(Tick),
}

/// What one turn of a connection produced.
enum Step {
    /// A subscriber's order; `None` once the plane is gone.
    Order(Option<Control>),
    /// Time to let go of the fan-outs no consumer holds.
    Prune,
    /// A record was read: an event for a subscription, or something this plane
    /// ignores (a heartbeat, a symbol mapping).
    Read(Option<Box<(Sub, Event)>>),
    /// The gateway's error record: its code and its words.
    Refusal(Option<ErrorCode>, String),
    /// The socket gave nothing more, in the gateway's or the decoder's words,
    /// or nothing for [`SILENCE`].
    Lost(String),
}

/// How one connection ended.
enum Over {
    /// No consumer is left: the dataset's feed, or a by-order session's book,
    /// is gone.
    Idle,
    /// The gateway refused the key, or a by-order session's symbol.
    Refused(String),
    /// The connection dropped, in the gateway's or the decoder's words.
    Lost(String),
}

/// One dataset's session for as long as a consumer holds a fan-out: each
/// dropped connection dialled again after [`backoff`], until the gateway
/// refuses the key.
async fn session_loop(
    login: Login,
    gateway: Option<String>,
    silence: Duration,
    dataset: String,
    state: Arc<Mutex<State>>,
    status: broadcast::Sender<StreamStatus>,
    mut orders: mpsc::UnboundedReceiver<Control>,
) {
    let mut attempt = 0;
    loop {
        let up_since = Instant::now();
        let connection = run(
            &login,
            gateway.as_deref(),
            silence,
            &dataset,
            &state,
            &status,
            &mut orders,
        );
        let why = match connection.await {
            Over::Idle => return,
            Over::Refused(why) => return ended(&state, &dataset, &status, &why),
            Over::Lost(why) => why,
        };
        attempt = next_attempt(attempt, up_since.elapsed());
        log::warn!("databento live {dataset}: {why}; reconnecting");
        let _ = status.send(StreamStatus::Reconnecting);
        tokio::time::sleep(backoff(attempt)).await;
    }
}

/// One connection on a fresh client, so the gateway's name is resolved again
/// (the vendor's `reconnect` dials the address it first found): every held
/// subscription sent, then each record fanned out until the connection drops,
/// the gateway refuses the key, or no consumer is left.
async fn run(
    login: &Login,
    gateway: Option<&str>,
    silence: Duration,
    dataset: &str,
    state: &Mutex<State>,
    status: &broadcast::Sender<StreamStatus>,
    orders: &mut mpsc::UnboundedReceiver<Control>,
) -> Over {
    if prune(state, dataset).is_none() {
        return Over::Idle;
    }
    let mut client = match open(login, gateway, dataset).await {
        Ok(client) => client,
        Err(databento::Error::Auth(why)) => {
            return Over::Refused(format!("the gateway refused the key ({why})"));
        }
        Err(why) => return Over::Lost(format!("no session ({why})")),
    };
    for sub in held(state, dataset, orders) {
        if let Err(why) = client.subscribe(one(&sub)).await {
            return Over::Lost(format!("{} not subscribed ({why})", sub.1));
        }
    }
    if let Err(why) = client.start().await {
        return Over::Lost(format!("session refused ({why})"));
    }
    let _ = status.send(StreamStatus::Connected);
    // Instrument ids are per-session: the gateway's own symbol mappings are the
    // only way back to the symbol a consumer asked for.
    let mut symbols = dbn::PitSymbolMap::new();
    let mut prunes = tokio::time::interval_at(tokio::time::Instant::now() + PRUNE, PRUNE);
    let mut last_read = tokio::time::Instant::now();

    loop {
        // `next_record` is cancel safe (databento 0.65 `live/client.rs`), so
        // an order reaches the gateway while the session is idle.
        let step = tokio::select! {
            order = orders.recv() => Step::Order(order),
            _ = prunes.tick() => Step::Prune,
            () = tokio::time::sleep_until(last_read + silence) => {
                Step::Lost(format!("no record in {silence:?}"))
            }
            read = client.next_record() => {
                last_read = tokio::time::Instant::now();
                step(read, &mut symbols)
            }
        };

        match step {
            Step::Order(None) => return Over::Idle,
            Step::Order(Some(Control(sub))) => {
                if let Err(why) = client.subscribe(one(&sub)).await {
                    return Over::Lost(format!("{} not subscribed ({why})", sub.1));
                }
            }
            Step::Prune => {
                let Some(gone) = prune(state, dataset) else {
                    let _ = client.close().await;
                    return Over::Idle;
                };
                for sub in gone {
                    if let Err(why) = client.unsubscribe(one(&sub).to_unsubscription()).await {
                        return Over::Lost(format!("{} not unsubscribed ({why})", sub.1));
                    }
                }
            }
            Step::Read(None) => {}
            Step::Read(Some(read)) => {
                let (sub, event) = *read;
                let fan = locked(state)
                    .get(dataset)
                    .and_then(|feed| feed.fans.get(&sub).cloned());
                match (fan, event) {
                    (Some(Fan::Bars(tx)), Event::Bar(bar)) => {
                        let _ = tx.send(bar);
                    }
                    (Some(Fan::Ticks(tx)), Event::Tick(tick)) => {
                        let _ = tx.send(tick);
                    }
                    _ => {}
                }
            }
            Step::Refusal(Some(ErrorCode::AuthFailed | ErrorCode::ApiKeyDeactivated), why) => {
                return Over::Refused(why);
            }
            Step::Refusal(
                Some(ErrorCode::SymbolResolutionFailed | ErrorCode::InvalidSubscription),
                why,
            ) => refuse(state, dataset, &why),
            Step::Refusal(_, why) => log::warn!("databento live {dataset}: {why}"),
            Step::Lost(why) => return Over::Lost(why),
        }
    }
}

/// One read as a [`Step`], each symbol mapping learnt on the way.
fn step(read: databento::Result<Option<RecordRef<'_>>>, symbols: &mut dbn::PitSymbolMap) -> Step {
    let record = match read {
        Ok(Some(record)) => record,
        Ok(None) => return Step::Lost("the gateway closed the connection".to_string()),
        Err(why) => return Step::Lost(why.to_string()),
    };
    match typed::<dbn::ErrorMsg>(&record) {
        Ok(Some(error)) => {
            return Step::Refusal(
                error.code().ok(),
                error.err().unwrap_or_default().to_string(),
            );
        }
        Ok(None) => {}
        Err(why) => return Step::Lost(why.to_string()),
    }
    if let Err(why) = symbols.on_record(record) {
        log::warn!("databento live: symbol mapping ({why})");
    }
    let Some(symbol) = symbols.get_for_rec(&record).cloned() else {
        return Step::Read(None);
    };
    match event(&record, &symbol) {
        Ok(read) => Step::Read(read.map(|(schema, event)| Box::new(((schema, symbol), event)))),
        Err(why) => Step::Lost(why.to_string()),
    }
}

/// Let go of the fan-outs no consumer holds: the subscriptions the gateway is
/// to drop, or `None` once no consumer is left, the feed then gone so a later
/// subscriber opens a fresh session.
fn prune(state: &Mutex<State>, dataset: &str) -> Option<std::collections::HashSet<Sub>> {
    let mut state = locked(state);
    let feed = state.get_mut(dataset)?;
    feed.fans.retain(|_, fan| fan.held());
    if feed.fans.is_empty() {
        state.remove(dataset);
        return None;
    }
    let (kept, gone) = (feed.subscribed.drain()).partition(|sub| feed.fans.contains_key(sub));
    feed.subscribed = kept;
    Some(gone)
}

/// What a fresh connection subscribes: every held fan-out. An order queued
/// while it was down is in that already, so it is dropped, under the lock
/// its sender took.
fn held(
    state: &Mutex<State>,
    dataset: &str,
    orders: &mut mpsc::UnboundedReceiver<Control>,
) -> Vec<Sub> {
    let mut state = locked(state);
    while orders.try_recv().is_ok() {}
    let Some(feed) = state.get_mut(dataset) else {
        return Vec::new();
    };
    feed.subscribed = feed.fans.keys().cloned().collect();
    feed.subscribed.iter().cloned().collect()
}

/// The gateway refused a subscription in `why`: every subscription of the
/// symbol it names goes, its consumers closed (the relay's terminal signal)
/// rather than left waiting on records that never come. A refusal naming no
/// subscribed symbol is only logged.
fn refuse(state: &Mutex<State>, dataset: &str, why: &str) {
    log::warn!("databento live {dataset}: {why}");
    if let Some(feed) = locked(state).get_mut(dataset) {
        feed.fans.retain(|(_, symbol), _| !names(why, symbol));
        feed.subscribed.retain(|(_, symbol)| !names(why, symbol));
    }
}

/// Whether the gateway's `words` end on `symbol`, as its "Failed to resolve
/// symbol" ones do (dbn 0.74 `v2.rs`); the rest of their shape is not measured.
fn names(words: &str, symbol: &str) -> bool {
    (words.trim_end_matches(['.', '\'', '"', ' ']))
        .strip_suffix(symbol)
        .is_some_and(|head| head.ends_with([' ', ':', '\'', '"']))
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

/// The gateway refused `dataset`'s key: its fan-outs close (the relay's
/// terminal signal) and a later subscriber there is refused. Consumers hear
/// `Disconnected` only once no dataset's session lives, since the status
/// channel is the whole plane's and would lapse a healthy dataset's consumers.
fn ended(state: &Mutex<State>, dataset: &str, status: &broadcast::Sender<StreamStatus>, why: &str) {
    log::warn!("databento live {dataset}: {why}");
    let state = &mut *locked(state);
    let feed = state.entry(dataset.to_string()).or_default();
    feed.ended = true;
    feed.control = None;
    feed.fans.clear();
    if state.values().all(|feed| feed.control.is_none()) {
        let _ = status.send(StreamStatus::Disconnected);
    }
}

/// One DBN record as the schema it came on and its event, or `None` for every
/// record no subscription here asks (heartbeats, symbol mappings, gateway
/// errors); an error for a record shorter than its rtype.
fn event(record: &RecordRef<'_>, symbol: &str) -> dbn::Result<Option<(Schema, Event)>> {
    let schema = match record.header().rtype {
        rtype::OHLCV_1M => Schema::Ohlcv1M,
        rtype::MBP_0 => Schema::Trades,
        rtype::MBP_1 => Schema::Mbp1,
        rtype::MBP_10 => Schema::Mbp10,
        rtype::CMBP_1 => Schema::Cmbp1,
        rtype::STATUS => Schema::Status,
        _ => return Ok(None),
    };
    let event = match schema {
        Schema::Ohlcv1M => decode(record, symbol)?.map(Event::Bar),
        Schema::Status => status_of(record)?.map(|status| Event::Tick(Tick::Status(status))),
        _ => record_of(record)?.map(|record| Event::Tick(Tick::Record(record))),
    };
    Ok(event.map(|event| (schema, event)))
}

/// One DBN record into a bar, or `None` for every record that is not an
/// `ohlcv-1m` frame (heartbeats, symbol mappings, gateway errors).
///
/// The bar is [`bar_of`]'s, as history reads it. A live `ohlcv-1m` frame carries a finished interval — the aggregate cannot
/// exist before the minute ends — so it is a closed bar. Whether the gateway
/// ever republishes one is "not measured" (`plugins/databento/README.md`); the
/// hub's relay drops a bar that does not advance its watermark either way.
pub fn decode(record: &RecordRef<'_>, symbol: &str) -> dbn::Result<Option<BarEvent>> {
    Ok(bar_of(record)?.map(|bar| {
        BarEvent::Live(BarSnapshot {
            symbol: symbol.to_string(),
            timeframe: Timeframe::OneMinute,
            bar,
            is_closed: true,
        })
    }))
}

#[cfg(test)]
mod tests {

    fn it(text: &str) -> taji_plugin::vendor::brokerage::Subject {
        text.parse().expect("an item")
    }
    use databento::dbn::encode::EncodeRecord;
    use databento::dbn::{Cmbp1Msg, Mbp1Msg, Mbp10Msg, OhlcvMsg, RecordHeader, StatusMsg, rtype};
    use taji_plugin::vendor::types::OHLCV;

    use super::*;
    use crate::tests::LOOPBACK;

    fn d(v: f64) -> rust_decimal::Decimal {
        taji_plugin::vendor::types::px::from_f64(v).unwrap()
    }

    /// A CME-only plan: `EQUS.MINI` refuses the key, `GLBX.MDP3` authenticates
    /// it. Each dataset keeps its own answer.
    #[test]
    fn a_futures_only_plan_is_a_plan_on_its_dataset_alone() {
        let equities: databento::Result<()> = Err(databento::Error::Auth("refused".into()));
        let futures: databento::Result<()> = Ok(());
        assert_eq!(access_of(&equities), Some(Access::History));
        assert_eq!(access_of(&futures), Some(Access::Realtime));
        let unreachable: databento::Result<()> = Err(databento::Error::Internal("down".into()));
        assert_eq!(access_of(&unreachable), None);
    }

    /// A DBN frame through the live path's decode: encoded with the
    /// vendor's own encoder, decoded with its own decoder, no network.
    #[test]
    fn an_ohlcv_1m_frame_decodes_to_a_closed_bar() {
        let mut msg = OhlcvMsg::default_for_schema(Schema::Ohlcv1M);
        msg.hd = RecordHeader::new::<OhlcvMsg>(rtype::OHLCV_1M, 1, 42, 1_704_205_860_000_000_000);
        msg.open = 100_000_000_000;
        msg.high = 101_000_000_000;
        msg.low = 99_000_000_000;
        msg.close = 100_500_000_000;
        msg.volume = 1000;

        let mut frame = Vec::new();
        databento::dbn::encode::dbn::RecordEncoder::new(&mut frame)
            .encode_record(&msg)
            .expect("encode");

        let mut decoder = databento::dbn::decode::dbn::RecordDecoder::new(frame.as_slice());
        let record = decoder.decode_ref().expect("decode").expect("a record");

        let Some(BarEvent::Live(snapshot)) = decode(&record, "AAPL").unwrap() else {
            panic!("an ohlcv-1m frame is a live bar");
        };
        assert_eq!(snapshot.symbol, "AAPL");
        assert_eq!(snapshot.timeframe, Timeframe::OneMinute);
        assert!(snapshot.is_closed);
        assert_eq!(
            snapshot.bar,
            OHLCV {
                time: 1_704_205_860,
                open: d(100.0),
                high: d(101.0),
                low: d(99.0),
                close: d(100.5),
                volume: d(1000.0),
                vwap: None,
                ..OHLCV::default()
            }
        );
    }

    #[test]
    fn a_record_that_is_not_a_bar_is_no_event() {
        let msg = databento::dbn::TradeMsg::default();
        let mut frame = Vec::new();
        databento::dbn::encode::dbn::RecordEncoder::new(&mut frame)
            .encode_record(&msg)
            .expect("encode");
        let mut decoder = databento::dbn::decode::dbn::RecordDecoder::new(frame.as_slice());
        let record = decoder.decode_ref().expect("decode").expect("a record");
        assert!(decode(&record, "AAPL").unwrap().is_none());
    }

    /// One frame through the vendor's own encoder and decoder, then `event`.
    fn through<R: databento::dbn::encode::DbnEncodable>(msg: &R) -> Option<(Schema, Event)> {
        let mut frame = Vec::new();
        databento::dbn::encode::dbn::RecordEncoder::new(&mut frame)
            .encode_record(msg)
            .expect("encode");
        let mut decoder = databento::dbn::decode::dbn::RecordDecoder::new(frame.as_slice());
        let record = decoder.decode_ref().expect("decode").expect("a record");
        event(&record, "ESZ6").expect("a whole record")
    }

    fn record(event: Option<(Schema, Event)>, schema: Schema) -> Record {
        match event {
            Some((got, Event::Tick(Tick::Record(record)))) if got == schema => record,
            _ => panic!("a {schema} frame is a {schema} record"),
        }
    }

    /// ESZ6 GLBX.MDP3 rows, their figures made up, as live frames: each reads as
    /// its record does.
    #[test]
    fn each_record_schema_decodes_as_its_record_reads() {
        let trade = databento::dbn::TradeMsg {
            hd: RecordHeader::new::<databento::dbn::TradeMsg>(
                rtype::MBP_0,
                1,
                1001,
                1_790_056_800_100_000_000,
            ),
            ts_recv: 1_790_056_800_200_000_000,
            price: 5_000_500_000_000,
            size: 1,
            action: b'T' as std::ffi::c_char,
            side: b'A' as std::ffi::c_char,
            sequence: 1001,
            ..Default::default()
        };
        let print = record(through(&trade), Schema::Trades);
        assert_eq!(
            print,
            Record {
                ts_recv_ns: 1_790_056_800_200_000_000,
                ts_event_ns: 1_790_056_800_100_000_000,
                publisher_id: 1,
                instrument_id: 1001,
                action: "T".into(),
                side: "A".into(),
                depth: Some(0),
                price: Some(d(5000.5)),
                size: 1,
                flags: 0,
                sequence: Some(1001),
                levels: Vec::new(),
            }
        );

        let mut top = Mbp1Msg {
            hd: RecordHeader::new::<Mbp1Msg>(rtype::MBP_1, 1, 1001, 0),
            ..Default::default()
        };
        top.levels[0].bid_px = 5_000_500_000_000;
        top.levels[0].ask_px = 5_001_000_000_000;
        top.levels[0].bid_sz = 11;
        top.levels[0].ask_ct = 18;
        let quote = record(through(&top), Schema::Mbp1);
        assert_eq!(quote.levels.len(), 1);
        assert_eq!(quote.levels[0].bid_px, Some(d(5000.5)));
        assert_eq!(quote.levels[0].ask_ct, Some(18));
        assert_eq!(quote.levels[0].bid_pb, None);

        let book = Mbp10Msg {
            hd: RecordHeader::new::<Mbp10Msg>(rtype::MBP_10, 1, 1001, 0),
            ..Default::default()
        };
        assert_eq!(record(through(&book), Schema::Mbp10).levels.len(), 10);

        let mut nbbo = Cmbp1Msg::default_for_schema(Schema::Cmbp1);
        nbbo.hd = RecordHeader::new::<Cmbp1Msg>(rtype::CMBP_1, 30, 1002, 0);
        nbbo.levels[0].bid_px = 2_500_000_000;
        nbbo.levels[0].bid_pb = 24;
        nbbo.levels[0].ask_pb = 29;
        let consolidated = record(through(&nbbo), Schema::Cmbp1);
        assert_eq!((consolidated.depth, consolidated.sequence), (None, None));
        assert_eq!(consolidated.levels[0].bid_px, Some(d(2.5)));
        assert_eq!(
            (consolidated.levels[0].bid_pb, consolidated.levels[0].bid_ct),
            (Some(24), None)
        );
    }

    #[test]
    fn records_stream_the_four_record_schemas_alone() {
        let stream = DatabentoStream::new(crate::tests::login(
            "test-databento-key-zero-0000000000",
            LOOPBACK,
        ));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime");
        for schema in ["ohlcv-1m", "definition", "tbbo"] {
            let refused =
                runtime.block_on(stream.subscribe_records("GLBX.MDP3", schema, "ESZ6", None));
            assert!(
                matches!(refused, Err(BrokerageError::Provider(_))),
                "{schema}"
            );
        }
    }

    /// A status frame through the vendor's own encoder and decoder reads as
    /// its fields, the three states as their characters.
    #[test]
    fn a_status_frame_decodes_to_its_fields() {
        let msg = StatusMsg {
            hd: RecordHeader::new::<StatusMsg>(rtype::STATUS, 2, 38, 1_790_056_800_000_000_000),
            ts_recv: 1_790_056_800_000_100_000,
            action: 8,
            reason: 1,
            trading_event: 0,
            is_trading: b'N' as std::ffi::c_char,
            is_quoting: b'Y' as std::ffi::c_char,
            is_short_sell_restricted: b'~' as std::ffi::c_char,
            ..Default::default()
        };
        let Some((Schema::Status, Event::Tick(Tick::Status(status)))) = through(&msg) else {
            panic!("a status frame is a status tick");
        };
        assert_eq!(
            status,
            Status {
                ts_recv_ns: 1_790_056_800_000_100_000,
                ts_event_ns: 1_790_056_800_000_000_000,
                publisher_id: 2,
                instrument_id: 38,
                action: 8,
                reason: 1,
                trading_event: 0,
                is_trading: "N".into(),
                is_quoting: "Y".into(),
                is_short_sell_restricted: "~".into(),
            }
        );
    }

    /// A consumer that went and one that comes back to the same
    /// `(schema, symbol)` before the session's prune share its one gateway
    /// subscription: a second would deliver every record twice.
    #[test]
    fn a_reattach_subscribes_the_gateway_once() {
        let stream = DatabentoStream::new(crate::tests::login(
            "test-databento-key-zero-0000000000",
            LOOPBACK,
        ));
        let (control, mut orders) = mpsc::unbounded_channel();
        locked(&stream.state).insert(
            "XNAS.ITCH".to_string(),
            Feed {
                control: Some(control),
                ..Feed::default()
            },
        );
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime");
        let first = runtime
            .block_on(stream.subscribe_records("XNAS.ITCH", "status", "AAPL", None))
            .expect("attached");
        drop(first);
        stream.detach("XNAS.ITCH", &(Schema::Status, "AAPL".to_string()));
        let _again = runtime
            .block_on(stream.subscribe_records("XNAS.ITCH", "status", "AAPL", None))
            .expect("re-attached");
        let mut adds = Vec::new();
        while let Ok(Control(sub)) = orders.try_recv() {
            adds.push(sub);
        }
        assert_eq!(adds, [(Schema::Status, "AAPL".to_string())]);
    }

    /// The `stream` row counts the distinct symbols the sessions carry: a
    /// detached one until the session's prune unsubscribes it, none once the
    /// gateway refused the key.
    #[test]
    fn the_stream_row_counts_the_distinct_symbols_its_sessions_carry() {
        let stream = DatabentoStream::new(crate::tests::login(
            "test-databento-key-zero-0000000000",
            LOOPBACK,
        ));
        let (control, _orders) = mpsc::unbounded_channel();
        locked(&stream.state).insert(
            "XNAS.ITCH".to_string(),
            Feed {
                control: Some(control),
                ..Feed::default()
            },
        );
        let row = stream.spend();
        assert_eq!(
            (row.name.as_str(), row.kind, row.used, row.quota),
            (
                "stream",
                taji_plugin::vendor::brokerage::queue::LimitKind::Symbols,
                0,
                None
            )
        );
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime");
        for (schema, symbol) in [("trades", "AAPL"), ("mbp-1", "AAPL"), ("trades", "MSFT")] {
            let _rx = runtime
                .block_on(stream.subscribe_records("XNAS.ITCH", schema, symbol, None))
                .expect("attached");
        }
        assert_eq!(stream.spend().used, 2);
        stream.detach("XNAS.ITCH", &(Schema::Trades, "MSFT".to_string()));
        assert_eq!(stream.spend().used, 2, "no prune has run");
        ended(&stream.state, "XNAS.ITCH", &stream.status, "test");
        assert_eq!(stream.spend().used, 0);
    }

    /// A login whose grant declared no reveal opens no session: the probe
    /// answers no plan, never `history`, refused before any connect.
    #[tokio::test]
    async fn a_refused_reveal_is_no_plan_answer() {
        let (_, login) = taji_plugin::vendor::brokerage::egress::harness::fixed(
            "databento",
            &["key"],
            &[("key", "test-databento-key-test-00000000")],
        );
        let answer = probe(&login).await;
        assert!(
            matches!(&answer, Err(BrokerageError::Provider(why)) if why.contains("not a declared reveal")),
            "{answer:?}"
        );
    }

    #[test]
    fn a_replay_starts_inside_the_last_day() {
        let now = 1_790_056_800;
        assert!(replay_start(now - REPLAY_SECS, now).is_ok());
        assert!(replay_start(now - 60, now).is_ok());
        assert!(replay_start(now - REPLAY_SECS - 1, now).is_err());
        assert!(replay_start(now + 1, now).is_err());
    }

    #[test]
    fn only_one_minute_streams() {
        let stream = DatabentoStream::new(crate::tests::login(
            "test-databento-key-zero-0000000000",
            LOOPBACK,
        ));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime");
        let refused =
            runtime.block_on(stream.subscribe_bars(&it("equity:AAPL"), Timeframe::Daily, None));
        assert!(
            matches!(refused, Err(BrokerageError::Provider(_))),
            "{refused:?}"
        );
    }

    /// The vendor's client refuses any key not 32 characters long.
    const KEY: &str = "test-databento-key-live-00000000";
    const OK: &str = "success=1|session_id=1";
    /// Longer than any wait the plane is meant to take; a test failing on it
    /// shows what never arrived.
    const PATIENCE: std::time::Duration = std::time::Duration::from_secs(60);

    /// Holds tokio's clock still, so no timer wakes a session: a running blocking
    /// task keeps a paused clock from jumping to the next timer. It runs until the
    /// sender drops, [`PATIENCE`] at most.
    fn hold_clock() -> std::sync::mpsc::Sender<()> {
        let (holding, held) = std::sync::mpsc::channel();
        tokio::time::pause();
        tokio::task::spawn_blocking(move || held.recv_timeout(PATIENCE));
        holding
    }

    /// A loopback live gateway: the vendor's CRAM handshake on each connection
    /// it accepts, then lines read and DBN written as a test drives it.
    struct Gateway(tokio::net::TcpListener);

    struct Conn {
        lines: tokio::io::Lines<tokio::io::BufReader<tokio::net::tcp::OwnedReadHalf>>,
        tx: tokio::net::tcp::OwnedWriteHalf,
    }

    impl Gateway {
        async fn bind() -> Self {
            Self(
                tokio::net::TcpListener::bind("127.0.0.1:0")
                    .await
                    .expect("bind"),
            )
        }

        fn addr(&self) -> String {
            self.0.local_addr().expect("an address").to_string()
        }

        /// The next connection, its auth answered with `answer`.
        async fn accept(&self, answer: &str) -> Conn {
            use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _};
            let (socket, _) = tokio::time::timeout(PATIENCE, self.0.accept())
                .await
                .expect("the plane dials")
                .expect("accept");
            let (rx, mut tx) = socket.into_split();
            tx.write_all(b"lsg-test\ncram=t7kNhwj4xqR0QYjzFKtBEG2ec2pXJ4FK\n")
                .await
                .expect("greet");
            let mut lines = tokio::io::BufReader::new(rx).lines();
            let auth = lines
                .next_line()
                .await
                .expect("read")
                .expect("an auth line");
            assert!(auth.contains("auth="), "{auth}");
            tx.write_all(format!("{answer}\n").as_bytes())
                .await
                .expect("answer");
            Conn { lines, tx }
        }
    }

    impl Conn {
        /// The next line the plane sends, `None` once it closed the session.
        async fn line(&mut self) -> Option<String> {
            tokio::time::timeout(PATIENCE, self.lines.next_line())
                .await
                .expect("a line or the close")
                .expect("read")
        }

        /// The subscribe lines up to `start_session`, which is answered with the
        /// session's metadata.
        async fn start(&mut self) -> Vec<String> {
            use tokio::io::AsyncWriteExt as _;
            let mut subscribed = Vec::new();
            loop {
                let line = self.line().await.expect("a start");
                if line == "start_session" {
                    break;
                }
                subscribed.push(line);
            }
            let metadata = databento::dbn::MetadataBuilder::new()
                .dataset("GLBX.MDP3".to_string())
                .start(0)
                .schema(None)
                .stype_in(None)
                .stype_out(SType::InstrumentId)
                .build();
            let mut frame = Vec::new();
            databento::dbn::encode::dbn::MetadataEncoder::new(&mut frame)
                .encode(&metadata)
                .expect("encode");
            self.tx.write_all(&frame).await.expect("metadata");
            subscribed
        }

        async fn send<R: databento::dbn::encode::DbnEncodable>(&mut self, record: &R) {
            use tokio::io::AsyncWriteExt as _;
            let mut frame = Vec::new();
            databento::dbn::encode::dbn::RecordEncoder::new(&mut frame)
                .encode_record(record)
                .expect("encode");
            self.tx.write_all(&frame).await.expect("a record");
        }

        /// `symbol` mapped to instrument 42, then one print of it.
        async fn print(&mut self, symbol: &str) {
            let mapping = databento::dbn::SymbolMappingMsg::new(
                42,
                0,
                SType::RawSymbol,
                symbol,
                SType::RawSymbol,
                symbol,
                0,
                u64::MAX,
            )
            .expect("a mapping");
            self.send(&mapping).await;
            self.send(&databento::dbn::TradeMsg {
                hd: RecordHeader::new::<databento::dbn::TradeMsg>(rtype::MBP_0, 1, 42, 1),
                price: 5_000_500_000_000,
                size: 1,
                action: b'T' as std::ffi::c_char,
                side: b'A' as std::ffi::c_char,
                ..Default::default()
            })
            .await;
        }
    }

    async fn heard(
        ticks: &mut broadcast::Receiver<Tick>,
    ) -> Result<Tick, broadcast::error::RecvError> {
        tokio::time::timeout(PATIENCE, ticks.recv())
            .await
            .expect("a tick or the close")
    }

    async fn trades(stream: &DatabentoStream, symbol: &str) -> broadcast::Receiver<Tick> {
        stream
            .subscribe_records("GLBX.MDP3", "trades", symbol, None)
            .await
            .expect("attached")
    }

    /// A dropped session is dialled again, past a redial that fails, on a
    /// fresh connection carrying every subscription: the consumer hears the
    /// next print on the receiver it already holds.
    #[tokio::test]
    async fn a_dropped_session_is_redialled_past_a_failed_attempt() {
        let gateway = Gateway::bind().await;
        let stream = DatabentoStream::at(crate::tests::login(KEY, LOOPBACK), &gateway.addr());
        let mut ticks = trades(&stream, "ESZ6").await;
        let mut conn = gateway.accept(OK).await;
        let subscribed = conn.start().await;
        assert!(
            matches!(&subscribed[..], [one] if one.contains("schema=trades") && one.contains("symbols=ESZ6")),
            "{subscribed:?}"
        );
        conn.print("ESZ6").await;
        assert!(matches!(heard(&mut ticks).await, Ok(Tick::Record(_))));

        drop(conn);
        // The first redial is closed at the door.
        drop(gateway.0.accept().await.expect("a redial"));
        let mut conn = gateway.accept(OK).await;
        let subscribed = conn.start().await;
        assert!(
            matches!(&subscribed[..], [one] if one.contains("schema=trades") && one.contains("symbols=ESZ6")),
            "{subscribed:?}"
        );
        conn.print("ESZ6").await;
        let after = heard(&mut ticks).await;
        assert!(matches!(after, Ok(Tick::Record(_))), "{after:?}");
    }

    /// A gateway gone silent with its socket open (a network drop, a NAT
    /// timeout, a sleep) is redialled once no record, heartbeats included,
    /// came in `SILENCE`, though prunes keep waking the session meanwhile.
    #[tokio::test]
    async fn a_silent_gateway_is_redialled() {
        let gateway = Gateway::bind().await;
        // Past one `PRUNE`, so a prune lands inside the silence.
        let silence = PRUNE + Duration::from_secs(1);
        let stream = DatabentoStream {
            silence,
            ..DatabentoStream::at(crate::tests::login(KEY, LOOPBACK), &gateway.addr())
        };
        let mut ticks = trades(&stream, "ESZ6").await;
        let mut conn = gateway.accept(OK).await;
        conn.start().await;
        conn.print("ESZ6").await;
        assert!(matches!(heard(&mut ticks).await, Ok(Tick::Record(_))));

        let redial = tokio::time::timeout(silence + PATIENCE, gateway.0.accept()).await;
        assert!(redial.is_ok(), "no redial after a silent gateway");
        drop(conn);
    }

    /// A subscription added while no record flows reaches the gateway at once,
    /// not on the next heartbeat.
    #[tokio::test]
    async fn a_subscribe_on_an_idle_session_reaches_the_gateway_at_once() {
        let gateway = Gateway::bind().await;
        let stream = DatabentoStream::at(crate::tests::login(KEY, LOOPBACK), &gateway.addr());
        let mut ticks = trades(&stream, "ESZ6").await;
        let mut conn = gateway.accept(OK).await;
        conn.start().await;
        // Heard, the print leaves the session waiting on the next record.
        conn.print("ESZ6").await;
        assert!(matches!(heard(&mut ticks).await, Ok(Tick::Record(_))));
        let _still = hold_clock();
        let asked = tokio::time::Instant::now();
        let _quotes = stream
            .subscribe_records("GLBX.MDP3", "mbp-1", "ESZ6", None)
            .await
            .expect("attached");
        let line = conn.line().await;
        assert_eq!(asked.elapsed(), Duration::ZERO, "no prune woke the session");
        assert!(
            line.as_deref()
                .is_some_and(|line| line.contains("schema=mbp-1")),
            "{line:?}"
        );
    }

    /// A subscription whose last consumer went is unsubscribed at the gateway,
    /// and subscribed again when a consumer comes back; once no consumer is
    /// left the session closes, and a later subscriber opens a fresh one.
    #[tokio::test]
    async fn the_last_consumer_going_unsubscribes_the_gateway() {
        let gateway = Gateway::bind().await;
        let stream = DatabentoStream::at(crate::tests::login(KEY, LOOPBACK), &gateway.addr());
        let prints = trades(&stream, "ESZ6").await;
        let mut conn = gateway.accept(OK).await;
        conn.start().await;
        let quotes = stream
            .subscribe_records("GLBX.MDP3", "mbp-1", "ESZ6", None)
            .await
            .expect("attached");
        // Each print here lets a loop that subscribes only between records
        // reach its orders, so what is measured is the unsubscribe alone.
        conn.print("ESZ6").await;
        let line = conn.line().await.expect("a subscribe");
        assert!(line.contains("schema=mbp-1"), "{line}");
        assert_eq!(stream.spend().used, 1);

        drop(quotes);
        let line = conn.line().await.expect("an unsubscribe");
        assert!(
            line.starts_with("unsubscribe|") && line.contains("schema=mbp-1"),
            "{line}"
        );
        let _quotes = stream
            .subscribe_records("GLBX.MDP3", "mbp-1", "ESZ6", None)
            .await
            .expect("re-attached");
        conn.print("ESZ6").await;
        let line = conn.line().await.expect("a subscribe");
        assert!(
            !line.starts_with("unsubscribe|") && line.contains("schema=mbp-1"),
            "{line}"
        );

        drop((prints, _quotes));
        assert_eq!(conn.line().await, None, "the session closes");
        assert_eq!(stream.spend().used, 0);
        let _again = trades(&stream, "ESZ6").await;
        let subscribed = gateway.accept(OK).await.start().await;
        assert!(
            matches!(&subscribed[..], [one] if one.contains("schema=trades")),
            "{subscribed:?}"
        );
    }

    /// A symbol the gateway cannot resolve closes its consumers rather than
    /// leave them waiting on a feed that never comes.
    #[tokio::test]
    async fn a_symbol_the_gateway_cannot_resolve_closes_its_consumers() {
        let gateway = Gateway::bind().await;
        let stream = DatabentoStream::at(crate::tests::login(KEY, LOOPBACK), &gateway.addr());
        let mut ticks = trades(&stream, "ESZ26").await;
        let mut conn = gateway.accept(OK).await;
        conn.start().await;
        conn.send(&databento::dbn::ErrorMsg::new(
            0,
            Some(databento::dbn::ErrorCode::SymbolResolutionFailed),
            "Failed to resolve symbol: ESZ26",
            true,
        ))
        .await;
        let after = heard(&mut ticks).await;
        assert!(
            matches!(after, Err(broadcast::error::RecvError::Closed)),
            "{after:?}"
        );
        assert_eq!(stream.spend().used, 0);
    }

    /// A by-order session on the loopback gateway: its book's receiver, and the
    /// task answering why it ended.
    fn book_of(gateway: &Gateway) -> (mpsc::Receiver<OrderEvent>, tokio::task::JoinHandle<String>) {
        let stream = DatabentoStream::at(crate::tests::login(KEY, LOOPBACK), &gateway.addr());
        let (tx, rx) = taji_plugin::vendor::tick_channel(16).0.with_orders(64);
        let task = tokio::spawn(async move { stream.orders("GLBX.MDP3", "ESZ6", &tx).await });
        (rx, task)
    }

    /// The next `n` events' actions, order ids and `last`.
    async fn took(rx: &mut mpsc::Receiver<OrderEvent>, n: usize) -> Vec<(OrderAction, u64, bool)> {
        let mut got = Vec::new();
        for _ in 0..n {
            let event = tokio::time::timeout(PATIENCE, rx.recv())
                .await
                .expect("an event")
                .expect("the session sends on");
            got.push((event.action, event.order_id, event.last));
        }
        got
    }

    use crate::mbo::tests::rec;
    use OrderAction::{Add, Clear, Gap, Modify};
    use databento::dbn::flags::{LAST, MAYBE_BAD_BOOK as BAD, SNAPSHOT as SNAP};

    /// The snapshot `R` and its one bid, closing the moment.
    async fn snapshot(conn: &mut Conn) {
        conn.send(&rec(1, b'R', b'N', 0, i64::MAX, 0, SNAP)).await;
        conn.send(&rec(2, b'A', b'B', 11, 100_250_000_000, 5, SNAP | LAST))
            .await;
    }

    /// `mbo` with the snapshot word is subscribed before `start`, and the
    /// snapshot then live records reach the book as their events, in order.
    #[tokio::test]
    async fn a_book_opens_on_the_gateway_snapshot() {
        let gateway = Gateway::bind().await;
        let (mut rx, _task) = book_of(&gateway);
        let mut conn = gateway.accept(OK).await;
        let subscribed = conn.start().await;
        assert!(
            matches!(&subscribed[..], [one] if one.contains("schema=mbo")
                && one.contains("snapshot=1")
                && one.contains("stype_in=raw_symbol")
                && one.contains("symbols=ESZ6")),
            "{subscribed:?}"
        );
        snapshot(&mut conn).await;
        conn.send(&rec(3, b'A', b'A', 12, 100_500_000_000, 7, LAST))
            .await;
        conn.send(&rec(4, b'M', b'A', 12, 100_750_000_000, 6, LAST))
            .await;
        assert_eq!(
            took(&mut rx, 4).await,
            [
                (Clear, 0, false),
                (Add, 11, true),
                (Add, 12, true),
                (Modify, 12, true)
            ]
        );
    }

    /// A dropped connection marks the book with a whole `Gap` at its newest
    /// stamp, then is dialled again onto a fresh snapshot.
    #[tokio::test]
    async fn a_dropped_book_gaps_and_redials_onto_a_fresh_snapshot() {
        let gateway = Gateway::bind().await;
        let (mut rx, _task) = book_of(&gateway);
        let mut conn = gateway.accept(OK).await;
        conn.start().await;
        snapshot(&mut conn).await;
        assert_eq!(took(&mut rx, 2).await, [(Clear, 0, false), (Add, 11, true)]);

        drop(conn);
        let gap = tokio::time::timeout(PATIENCE, rx.recv())
            .await
            .expect("a gap")
            .expect("the session sends on");
        assert_eq!((gap.action, gap.ts_event, gap.last), (Gap, 2, true));
        let mut conn = gateway.accept(OK).await;
        let subscribed = conn.start().await;
        assert!(
            matches!(&subscribed[..], [one] if one.contains("snapshot=1")),
            "{subscribed:?}"
        );
        snapshot(&mut conn).await;
        assert_eq!(took(&mut rx, 2).await, [(Clear, 0, false), (Add, 11, true)]);
    }

    /// A bad-book record redials once; while the bit stays set the session
    /// keeps reading, the redial's clean snapshot arming nothing, and a live
    /// record without it arms the redial again.
    #[tokio::test]
    async fn a_bad_book_redials_once_until_it_heals() {
        let gateway = Gateway::bind().await;
        let (mut rx, _task) = book_of(&gateway);
        let mut conn = gateway.accept(OK).await;
        conn.start().await;
        snapshot(&mut conn).await;
        conn.send(&rec(3, b'A', b'A', 12, 100_500_000_000, 7, LAST | BAD))
            .await;
        assert_eq!(
            took(&mut rx, 5).await,
            [
                (Clear, 0, false),
                (Add, 11, true),
                (Gap, 0, false),
                (Add, 12, true),
                (Gap, 0, true)
            ]
        );
        assert_eq!(conn.line().await, None, "the bad book closes the session");

        let mut conn = gateway.accept(OK).await;
        conn.start().await;
        snapshot(&mut conn).await;
        conn.send(&rec(3, b'A', b'A', 12, 100_500_000_000, 7, LAST | BAD))
            .await;
        conn.send(&rec(4, b'A', b'A', 13, 100_750_000_000, 1, LAST))
            .await;
        assert_eq!(
            took(&mut rx, 5).await,
            [
                (Clear, 0, false),
                (Add, 11, true),
                (Gap, 0, false),
                (Add, 12, true),
                (Add, 13, true)
            ],
            "a bit still set after the redial does not redial"
        );

        conn.send(&rec(5, b'A', b'A', 14, 100_750_000_000, 1, LAST | BAD))
            .await;
        assert_eq!(
            took(&mut rx, 3).await,
            [(Gap, 0, false), (Add, 14, true), (Gap, 0, true)]
        );
        assert_eq!(conn.line().await, None, "healed, the bit redials again");
        gateway.accept(OK).await.start().await;
    }

    /// The one end: the gateway refusing the key closes every consumer, and a
    /// later subscriber is refused.
    #[tokio::test]
    async fn a_refused_key_ends_the_dataset() {
        let gateway = Gateway::bind().await;
        let stream = DatabentoStream::at(crate::tests::login(KEY, LOOPBACK), &gateway.addr());
        let mut ticks = trades(&stream, "ESZ6").await;
        let _conn = gateway
            .accept("success=0|error=Authentication failed.")
            .await;
        let after = heard(&mut ticks).await;
        assert!(
            matches!(after, Err(broadcast::error::RecvError::Closed)),
            "{after:?}"
        );
        let refused = stream
            .subscribe_records("GLBX.MDP3", "trades", "ESZ6", None)
            .await;
        assert!(
            matches!(refused, Err(BrokerageError::Provider(_))),
            "{refused:?}"
        );
    }
}
