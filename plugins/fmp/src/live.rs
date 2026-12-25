//! Financial Modeling Prep's sockets ([`HOSTS`]): the quotes and trades of
//! stocks, coins and currency pairs as they happen. One [`FmpStream`] a host
//! holds a login's every symbol there on one socket, opened by the first
//! subscription and closed once no symbol is held; a frame's symbol is its
//! channel, its quotes and trades alike. The key rides the login frame as a
//! marker [`Socket::authenticate`] swaps, and nothing is subscribed until FMP
//! answers it. FMP refuses a key whose plan does not stream and a key it does
//! not know in the same words, and the key was accepted at link, so a 401 is
//! the plan's refusal; any other failure is a drop, redialled. Nothing
//! replays: a drop costs the frames until the redial, and each held symbol is
//! told [`RECONNECTING`].
//!
//! [`Socket::authenticate`]: taji_plugin::vendor::brokerage::egress::Socket::authenticate

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use futures_util::{Sink, SinkExt as _, Stream, StreamExt as _};
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::InstrumentClass;
use taji_plugin::vendor::brokerage::egress::{Frame, Login, LoginId, SendError};
use tokio::sync::{broadcast, mpsc};
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::{Error, Message};

/// The socket each class streams on.
pub const HOSTS: [(InstrumentClass, &str); 3] = [
    (
        InstrumentClass::Equity,
        "wss://websockets.financialmodelingprep.com",
    ),
    (
        InstrumentClass::Crypto,
        "wss://crypto.financialmodelingprep.com",
    ),
    (
        InstrumentClass::Forex,
        "wss://forex.financialmodelingprep.com",
    ),
];

/// What every held symbol is told at a drop.
pub const RECONNECTING: &str =
    "fmp: reconnecting; quotes and trades until it resumes are not redelivered";

/// What every held symbol is told at a refused login.
pub const NOT_STREAMED: &str = "FMP does not stream live prices on this key's plan";

/// Frames one symbol buffers per consumer.
const DEPTH: usize = 1024;

/// The bound of a dial, and then of the login's answer.
const HANDSHAKE: Duration = Duration::from_secs(15);

/// No frame in this long and the socket is pinged; nothing in [`PONG_WITHIN`]
/// more and it is redialled.
const PING_AFTER: Duration = Duration::from_secs(30);
const PONG_WITHIN: Duration = Duration::from_secs(10);

/// A redial's first wait, doubling to [`MAX_BACKOFF`], each with up to 10%
/// jitter.
const BASE_BACKOFF: Duration = Duration::from_secs(5);
const MAX_BACKOFF: Duration = Duration::from_secs(60);

/// How often a connected session lets go of the symbols no consumer holds:
/// a consumer leaves by dropping its receiver.
const PRUNE: Duration = Duration::from_secs(5);

/// One socket, as [`Login::dial`] opens it or a test's channels.
pub trait Wire:
    Stream<Item = Result<Message, Error>> + Sink<Message, Error = Error> + Send
{
}

impl<T> Wire for T where
    T: Stream<Item = Result<Message, Error>> + Sink<Message, Error = Error> + Send
{
}

pub type Conn = Pin<Box<dyn Wire>>;

/// Opens one socket, its login frame sent: FMP's through the login, or a
/// test's.
pub type Dial =
    Arc<dyn Fn() -> Pin<Box<dyn Future<Output = Result<Conn, SendError>> + Send>> + Send + Sync>;

/// What a symbol's consumers hear.
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// One quote or trade, as FMP sent it.
    Tick(Value),
    /// The socket dropped; the next tick resumes.
    Shut(String),
    /// The key's plan does not stream: terminal.
    Refused(String),
    /// The login was replaced: terminal.
    Lapsed(String),
}

#[derive(Default)]
struct State {
    /// By FMP's symbol in lower case, as a subscription names it.
    symbols: HashMap<String, broadcast::Sender<Heard>>,
    /// The running session's asks; `None` while none runs.
    asks: Option<mpsc::UnboundedSender<String>>,
    /// Trade breaks this connection sent, which no Taji event carries.
    breaks: u64,
    /// Why the login is gone: nothing dials on it again.
    ended: Option<String>,
}

type Shared = Arc<Mutex<State>>;

fn locked(state: &Mutex<State>) -> std::sync::MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One login's socket on one host and the symbols it holds.
pub struct FmpStream {
    state: Shared,
    dial: Dial,
    login: Option<LoginId>,
}

impl std::fmt::Debug for FmpStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FmpStream")
            .field("login", &self.login)
            .finish_non_exhaustive()
    }
}

impl FmpStream {
    /// `login`'s socket at `url`.
    #[must_use]
    pub fn new(login: Login, url: &str) -> Self {
        let (id, url) = (login.id().clone(), url.to_string());
        let dial: Dial = Arc::new(move || {
            let (login, url) = (login.clone(), url.clone());
            Box::pin(async move {
                let key = json!({"event": "login", "data": {"apiKey": login.secret(crate::KEY)}});
                let opened = async {
                    let mut socket = login.dial(url, None).await?;
                    socket.authenticate(Frame::Json(key.to_string())).await?;
                    Ok(Box::pin(socket.into_ws()) as Conn)
                };
                (tokio::time::timeout(HANDSHAKE, opened).await)
                    .unwrap_or_else(|_| Err(SendError::Stream("no handshake in time".into())))
            })
        });
        Self {
            login: Some(id),
            ..Self::over(dial)
        }
    }

    /// One dialling through `dial`. Tests only.
    #[must_use]
    pub fn over(dial: Dial) -> Self {
        Self {
            state: Shared::default(),
            dial,
            login: None,
        }
    }

    /// Whether this stream is `id`'s.
    #[must_use]
    pub fn same_login(&self, id: &LoginId) -> bool {
        self.login.as_ref() == Some(id)
    }

    /// `symbol`'s quotes and trades from now, subscribed on the one socket,
    /// which this opens where none runs. Call inside a runtime.
    pub fn subscribe(&self, symbol: &str) -> broadcast::Receiver<Heard> {
        let symbol = symbol.to_lowercase();
        let mut state = locked(&self.state);
        if let Some(why) = &state.ended {
            let (tx, rx) = broadcast::channel(1);
            let _ = tx.send(Heard::Lapsed(why.clone()));
            return rx;
        }
        let (rx, new) = match state.symbols.get(&symbol) {
            Some(tx) => (tx.subscribe(), false),
            None => {
                let (tx, rx) = broadcast::channel(DEPTH);
                state.symbols.insert(symbol.clone(), tx);
                (rx, true)
            }
        };
        match &state.asks {
            Some(asks) if new => {
                let _ = asks.send(symbol);
            }
            Some(_) => {}
            None => {
                let (asks, asked) = mpsc::unbounded_channel();
                state.asks = Some(asks);
                tokio::spawn(session(self.state.clone(), self.dial.clone(), asked));
            }
        }
        rx
    }

    /// Ends every symbol `Lapsed` with `why`, a later subscription's too: the
    /// login was replaced.
    pub fn end(&self, why: &str) {
        locked(&self.state).ended = Some(why.to_string());
        finish(&self.state, &Heard::Lapsed(why.to_string()));
    }
}

/// Every symbol told `heard` and let go; the session's asks closed.
fn finish(state: &Mutex<State>, heard: &Heard) {
    let mut state = locked(state);
    for (_, tx) in state.symbols.drain() {
        let _ = tx.send(heard.clone());
    }
    state.asks = None;
}

/// Every held symbol told `heard`.
fn tell(state: &Mutex<State>, heard: &Heard) {
    for tx in locked(state).symbols.values() {
        let _ = tx.send(heard.clone());
    }
}

/// The symbols a consumer still holds, then the rest, let go; none held ends
/// the session, so the next subscription opens another.
fn prune(state: &Mutex<State>) -> (Vec<String>, Vec<String>) {
    let mut state = locked(state);
    let left = (state.symbols.extract_if(|_, tx| tx.receiver_count() == 0))
        .map(|(symbol, _)| symbol)
        .collect();
    if state.symbols.is_empty() {
        state.asks = None;
    }
    let mut held: Vec<String> = state.symbols.keys().cloned().collect();
    held.sort_unstable();
    (held, left)
}

/// `event`, `subscribe` or `unsubscribe`, of `symbols`.
fn ask(event: &str, symbols: &[String]) -> Message {
    Message::text(json!({"event": event, "data": {"ticker": symbols}}).to_string())
}

/// A redial's wait after `attempt` failed ones.
fn backoff(attempt: u32) -> Duration {
    let wait = BASE_BACKOFF
        .saturating_mul(2u32.saturating_pow(attempt))
        .min(MAX_BACKOFF);
    // Jitter off the clock's sub-second digits.
    let nanos = taji_plugin::clock::now()
        .subsec_nanosecond()
        .rem_euclid(1_000);
    wait + wait.mul_f64(f64::from(nanos) / 10_000.0)
}

/// How a connected socket ended.
enum Over {
    /// No symbol is held.
    Unheld,
    /// FMP refused the login.
    Refused,
    /// It dropped; whether FMP had accepted the login.
    Dropped(bool),
}

/// One login's socket on one host, dialled and redialled while a symbol is
/// held.
async fn session(state: Shared, dial: Dial, mut asks: mpsc::UnboundedReceiver<String>) {
    let mut attempt = 0;
    loop {
        if prune(&state).0.is_empty() {
            return;
        }
        match dial().await {
            Ok(mut conn) => {
                let over = connected(&state, &mut conn, &mut asks).await;
                let breaks = std::mem::take(&mut locked(&state).breaks);
                if breaks > 0 {
                    log::info!("fmp: {breaks} trade break(s) not served");
                }
                match over {
                    Over::Dropped(true) => attempt = 0,
                    Over::Dropped(false) => {}
                    Over::Refused => {
                        finish(&state, &Heard::Refused(NOT_STREAMED.into()));
                        let _ = conn.close().await;
                        return;
                    }
                    Over::Unheld => {
                        let _ = conn.close().await;
                        return;
                    }
                }
            }
            Err(e) => log::warn!("fmp: the socket did not open: {e}"),
        }
        tell(&state, &Heard::Shut(RECONNECTING.to_string()));
        tokio::time::sleep(backoff(attempt)).await;
        attempt = attempt.saturating_add(1);
    }
}

/// `conn`, its login sent, read until it drops, the login is refused or no
/// symbol is held: once FMP accepts the login each held symbol is subscribed,
/// then each one asked since, and each one let go unsubscribed; a ping after
/// [`PING_AFTER`] of silence and a drop after [`PONG_WITHIN`] more.
async fn connected(
    state: &Mutex<State>,
    conn: &mut Conn,
    asks: &mut mpsc::UnboundedReceiver<String>,
) -> Over {
    let (mut accepted, mut pinged) = (false, false);
    let answered_by = Instant::now() + HANDSHAKE;
    let mut quiet = Instant::now() + PING_AFTER;
    let mut pruned = tokio::time::interval_at(Instant::now() + PRUNE, PRUNE);
    loop {
        let say = tokio::select! {
            read = conn.next() => {
                let text = match read {
                    Some(Ok(Message::Close(_)) | Err(_)) | None => return Over::Dropped(accepted),
                    Some(Ok(Message::Text(text))) => Some(text),
                    Some(Ok(_)) => None,
                };
                pinged = false;
                quiet = Instant::now() + PING_AFTER;
                match text.and_then(|text| route(state, &text)) {
                    Some(Answer::Accepted) if !accepted => {
                        accepted = true;
                        // Every held symbol is subscribed here.
                        while asks.try_recv().is_ok() {}
                        let (held, _) = prune(state);
                        if held.is_empty() {
                            return Over::Unheld;
                        }
                        ask("subscribe", &held)
                    }
                    Some(Answer::Refused) => return Over::Refused,
                    Some(Answer::Failed(why)) => {
                        log::warn!("fmp: the socket did not take the login: {why}");
                        return Over::Dropped(accepted);
                    }
                    Some(Answer::Accepted) | None => continue,
                }
            },
            () = tokio::time::sleep_until(answered_by), if !accepted => {
                log::warn!("fmp: the socket did not answer the login");
                return Over::Dropped(false);
            }
            () = tokio::time::sleep_until(quiet) => {
                if pinged {
                    return Over::Dropped(accepted);
                }
                pinged = true;
                quiet = Instant::now() + PONG_WITHIN;
                Message::Ping(Default::default())
            }
            Some(symbol) = asks.recv(), if accepted => {
                if !locked(state).symbols.contains_key(&symbol) {
                    continue;
                }
                ask("subscribe", &[symbol])
            }
            _ = pruned.tick() => match prune(state) {
                (held, _) if held.is_empty() => return Over::Unheld,
                (_, left) if left.is_empty() || !accepted => continue,
                (_, left) => ask("unsubscribe", &left),
            }
        };
        if conn.send(say).await.is_err() {
            return Over::Dropped(accepted);
        }
    }
}

/// What FMP answered the login.
#[derive(Debug, PartialEq)]
enum Answer {
    Accepted,
    Refused,
    /// Any other status, in FMP's words.
    Failed(String),
}

/// One frame to its symbol's consumers, a trade break counted instead; the
/// answer where it is the login's. A symbol no one holds, or any other frame,
/// is ignored.
fn route(state: &Mutex<State>, text: &str) -> Option<Answer> {
    let frame = serde_json::from_str::<Value>(text).ok()?;
    if let Some(event) = frame["event"].as_str() {
        return answer(event, &frame);
    }
    let symbol = frame["s"].as_str()?.to_lowercase();
    let mut state = locked(state);
    if frame["type"] == "B" {
        state.breaks += 1;
    } else if let Some(tx) = state.symbols.get(&symbol) {
        let _ = tx.send(Heard::Tick(frame));
    }
    None
}

/// `frame`'s answer to the login; a refusal of any other `event` is a log
/// line, for FMP documents none.
fn answer(event: &str, frame: &Value) -> Option<Answer> {
    let status = frame["status"].as_u64();
    let said = || {
        let status = status.map_or_else(|| "no status".into(), |status| status.to_string());
        let message = frame["message"].as_str().unwrap_or_default();
        format!("{status} {}", crate::cut(message))
    };
    match (event, status) {
        ("login", Some(200)) => Some(Answer::Accepted),
        ("login", Some(401)) => Some(Answer::Refused),
        ("login", _) => Some(Answer::Failed(said())),
        (_, None | Some(200)) => None,
        _ => {
            log::warn!("fmp: the socket refused to {event}: {}", said());
            None
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
