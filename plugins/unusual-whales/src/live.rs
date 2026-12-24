//! Unusual Whales' socket (`wss://api.unusualwhales.com/socket?token=…`): an
//! underlying's option prints as they happen, one `option_trades:<ROOT>`
//! channel a root. UW supports one machine a token, so one [`UwStream`] a
//! login holds every channel on one socket, opened by the first subscription
//! and closed once no channel is held. The token rides the URL as a marker
//! [`Login::dial_deflate`] swaps; UW refuses a handshake without
//! permessage-deflate from 2026-12-20. Nothing replays and no leave is
//! documented: a drop costs the prints until the redial (each held channel is
//! told [`RECONNECTING`]), and a channel no consumer holds is forgotten here
//! while the socket may still send it.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use futures_util::{Sink, SinkExt as _, Stream, StreamExt as _};
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::egress::{Login, LoginId, SendError};
use tokio::sync::{broadcast, mpsc};
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::http::{HeaderValue, header::USER_AGENT};

/// What every held channel is told at a drop.
pub const RECONNECTING: &str =
    "unusual-whales: reconnecting; prints until it resumes are not redelivered";

/// Frames one channel buffers per consumer.
const DEPTH: usize = 1024;

/// No frame in this long and the socket is pinged; nothing in [`PONG_WITHIN`]
/// more and it is redialled (UW's examples' figures).
const PING_AFTER: Duration = Duration::from_secs(30);
const PONG_WITHIN: Duration = Duration::from_secs(10);

/// A redial's first wait, doubling to [`MAX_BACKOFF`], each with up to 10%
/// jitter (UW's examples' figures).
const BASE_BACKOFF: Duration = Duration::from_secs(5);
const MAX_BACKOFF: Duration = Duration::from_secs(60);

/// How often a connected session lets go of the channels no consumer holds:
/// a consumer leaves by dropping its receiver.
const PRUNE: Duration = Duration::from_secs(5);

/// One socket, as [`Login::dial_deflate`] opens it or a test's channels.
pub trait Wire:
    Stream<Item = Result<Message, SendError>> + Sink<Message, Error = SendError> + Send
{
}

impl<T> Wire for T where
    T: Stream<Item = Result<Message, SendError>> + Sink<Message, Error = SendError> + Send
{
}

pub type Conn = Pin<Box<dyn Wire>>;

/// Opens one socket: the vendor's through the login, or a test's.
pub type Dial =
    Arc<dyn Fn() -> Pin<Box<dyn Future<Output = Result<Conn, SendError>> + Send>> + Send + Sync>;

/// What a channel's consumers hear.
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// One `option_trades` payload, as UW sent it.
    Print(Value),
    /// The socket dropped; the next print resumes.
    Shut(String),
    /// The token's plan refused the socket or the channel: terminal.
    Refused(String),
    /// The socket ended for another reason: terminal.
    Lapsed(String),
}

#[derive(Default)]
struct State {
    channels: HashMap<String, broadcast::Sender<Heard>>,
    /// The running session's joins; `None` while none runs.
    joins: Option<mpsc::UnboundedSender<String>>,
}

type Shared = Arc<Mutex<State>>;

fn locked(state: &Mutex<State>) -> std::sync::MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One login's socket and the channels it holds.
pub struct UwStream {
    state: Shared,
    dial: Dial,
    login: Option<LoginId>,
}

impl std::fmt::Debug for UwStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UwStream")
            .field("login", &self.login)
            .finish_non_exhaustive()
    }
}

impl UwStream {
    /// `login`'s socket at `base` (the REST base; its scheme turned `ws`).
    #[must_use]
    pub fn new(login: Login, base: &str) -> Self {
        let url = format!(
            "{}/socket?token={}",
            base.replacen("http", "ws", 1),
            login.secret(crate::KEY)
        );
        let id = login.id().clone();
        let dial: Dial = Arc::new(move || {
            let (login, url) = (login.clone(), url.clone());
            Box::pin(async move {
                let mut req = url.into_client_request().map_err(SendError::Socket)?;
                req.headers_mut().insert(
                    USER_AGENT,
                    HeaderValue::from_static(concat!("taji/", env!("CARGO_PKG_VERSION"))),
                );
                Ok(Box::pin(login.dial_deflate(req).await?) as Conn)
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

    /// `root`'s prints from now, joined on the one socket, which this opens
    /// where none runs. Call inside a runtime.
    pub fn subscribe(&self, root: &str) -> broadcast::Receiver<Heard> {
        let channel = format!("option_trades:{root}");
        let mut state = locked(&self.state);
        let (rx, new) = match state.channels.get(&channel) {
            Some(tx) => (tx.subscribe(), false),
            None => {
                let (tx, rx) = broadcast::channel(DEPTH);
                state.channels.insert(channel.clone(), tx);
                (rx, true)
            }
        };
        match &state.joins {
            Some(joins) if new => {
                let _ = joins.send(channel);
            }
            Some(_) => {}
            None => {
                let (joins, asked) = mpsc::unbounded_channel();
                state.joins = Some(joins);
                tokio::spawn(session(self.state.clone(), self.dial.clone(), asked));
            }
        }
        rx
    }

    /// Ends every channel `Lapsed` with `why`: the login was replaced.
    pub fn end(&self, why: &str) {
        finish(&self.state, &|_| Heard::Lapsed(why.to_string()));
    }
}

/// Every channel told `heard` and let go; the session's joins closed.
fn finish(state: &Mutex<State>, heard: &dyn Fn(&str) -> Heard) {
    let mut state = locked(state);
    for (channel, tx) in state.channels.drain() {
        let _ = tx.send(heard(&channel));
    }
    state.joins = None;
}

/// Every held channel told `heard`.
fn tell(state: &Mutex<State>, heard: &Heard) {
    for tx in locked(state).channels.values() {
        let _ = tx.send(heard.clone());
    }
}

/// The channels a consumer still holds, the rest let go; none left ends the
/// session, so the next subscription opens another.
fn held(state: &Mutex<State>) -> Vec<String> {
    let mut state = locked(state);
    state.channels.retain(|_, tx| tx.receiver_count() > 0);
    if state.channels.is_empty() {
        state.joins = None;
    }
    state.channels.keys().cloned().collect()
}

fn join(channel: &str) -> Message {
    Message::text(json!({ "channel": channel, "msg_type": "join" }).to_string())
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
    /// No channel is held: closed, the session done.
    Unheld,
    /// It dropped; whether it carried any frame first.
    Dropped(bool),
}

/// One login's socket, dialled and redialled while a channel is held.
async fn session(state: Shared, dial: Dial, mut joins: mpsc::UnboundedReceiver<String>) {
    let mut attempt = 0;
    loop {
        if held(&state).is_empty() {
            return;
        }
        match dial().await {
            Ok(mut conn) => {
                // Every held channel is joined at the open.
                while joins.try_recv().is_ok() {}
                match connected(&state, &mut conn, &mut joins).await {
                    Over::Unheld => return,
                    Over::Dropped(true) => attempt = 0,
                    Over::Dropped(false) => {}
                }
            }
            Err(SendError::Handshake(status @ (401 | 403))) => {
                let why = format!(
                    "unusual-whales: the socket refused this token ({status}); live data needs the Advanced plan"
                );
                return finish(&state, &|_| Heard::Refused(why.clone()));
            }
            Err(SendError::Handshake(status)) => {
                let why = format!("unusual-whales: the socket refused the handshake ({status})");
                return finish(&state, &|_| Heard::Lapsed(why.clone()));
            }
            Err(e) => log::warn!("unusual-whales: the socket did not open: {e}"),
        }
        tell(&state, &Heard::Shut(RECONNECTING.to_string()));
        tokio::time::sleep(backoff(attempt)).await;
        attempt = attempt.saturating_add(1);
    }
}

/// `conn` read until it drops or no channel is held: each held channel
/// joined, then each one subscribed since; a ping after [`PING_AFTER`] of
/// silence and a drop after [`PONG_WITHIN`] more.
async fn connected(
    state: &Mutex<State>,
    conn: &mut Conn,
    joins: &mut mpsc::UnboundedReceiver<String>,
) -> Over {
    for channel in held(state) {
        if conn.send(join(&channel)).await.is_err() {
            return Over::Dropped(false);
        }
    }
    let (mut heard, mut pinged) = (false, false);
    let mut quiet = Instant::now() + PING_AFTER;
    let mut prune = tokio::time::interval_at(Instant::now() + PRUNE, PRUNE);
    loop {
        tokio::select! {
            read = conn.next() => match read {
                Some(Ok(Message::Close(_)) | Err(_)) | None => return Over::Dropped(heard),
                Some(Ok(message)) => {
                    (heard, pinged) = (true, false);
                    quiet = Instant::now() + PING_AFTER;
                    if let Message::Text(text) = message {
                        route(state, &text);
                    }
                }
            },
            () = tokio::time::sleep_until(quiet) => {
                if pinged || conn.send(Message::Ping(Default::default())).await.is_err() {
                    return Over::Dropped(heard);
                }
                pinged = true;
                quiet = Instant::now() + PONG_WITHIN;
            }
            Some(channel) = joins.recv() => {
                if conn.send(join(&channel)).await.is_err() {
                    return Over::Dropped(heard);
                }
            }
            _ = prune.tick() => {
                if held(state).is_empty() {
                    let _ = conn.close().await;
                    return Over::Unheld;
                }
            }
        }
    }
}

/// One `[channel, payload]` frame to its channel's consumers: a print, or a
/// join's ack, whose `status` other than `ok` refuses that channel in UW's
/// words. A channel no one holds, or any other frame, is ignored.
fn route(state: &Mutex<State>, text: &str) {
    let Ok(Value::Array(frame)) = serde_json::from_str::<Value>(text) else {
        return;
    };
    let (Some(Value::String(channel)), Some(payload)) = (frame.first(), frame.get(1)) else {
        return;
    };
    let mut state = locked(state);
    let Some(tx) = state.channels.get(channel) else {
        return;
    };
    match payload.get("status") {
        None => {
            let _ = tx.send(Heard::Print(payload.clone()));
        }
        Some(status) if status == "ok" => {}
        Some(_) => {
            let words = match &payload["response"] {
                Value::String(words) => words.clone(),
                _ => payload.to_string(),
            };
            let _ = tx.send(Heard::Refused(format!(
                "unusual-whales: {channel} refused: {words}"
            )));
            state.channels.remove(channel);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::task::{Context, Poll};

    use super::*;

    /// A socket's client end over channels.
    struct Pipe {
        heard: mpsc::UnboundedReceiver<Message>,
        said: mpsc::UnboundedSender<Message>,
    }

    impl Stream for Pipe {
        type Item = Result<Message, SendError>;

        fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
            self.get_mut().heard.poll_recv(cx).map(|m| m.map(Ok))
        }
    }

    impl Sink<Message> for Pipe {
        type Error = SendError;

        fn poll_ready(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), SendError>> {
            Poll::Ready(Ok(()))
        }

        fn start_send(self: Pin<&mut Self>, item: Message) -> Result<(), SendError> {
            (self.said.send(item)).map_err(|_| SendError::Stream("the server left".into()))
        }

        fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), SendError>> {
            Poll::Ready(Ok(()))
        }

        fn poll_close(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), SendError>> {
            Poll::Ready(Ok(()))
        }
    }

    /// A socket's server end: what it sends, and what the client said.
    struct Server {
        says: mpsc::UnboundedSender<Message>,
        heard: mpsc::UnboundedReceiver<Message>,
    }

    impl Server {
        fn say(&self, frame: Value) {
            self.says
                .send(Message::text(frame.to_string()))
                .expect("a client");
        }

        async fn hears(&mut self) -> Message {
            self.heard.recv().await.expect("a frame")
        }
    }

    type Queue = Arc<Mutex<VecDeque<Result<Pipe, SendError>>>>;

    /// A stream whose dials take the queued answers in turn, then fail.
    fn queued() -> (UwStream, Queue) {
        let queue = Queue::default();
        let answers = queue.clone();
        let dial: Dial = Arc::new(move || {
            let next = answers.lock().expect("the queue").pop_front();
            Box::pin(async move {
                let pipe =
                    next.unwrap_or_else(|| Err(SendError::Stream("nothing listens".into())))?;
                Ok(Box::pin(pipe) as Conn)
            })
        });
        (UwStream::over(dial), queue)
    }

    fn listen(queue: &Queue) -> Server {
        let (says, heard_by_client) = mpsc::unbounded_channel();
        let (said, heard) = mpsc::unbounded_channel();
        queue.lock().expect("the queue").push_back(Ok(Pipe {
            heard: heard_by_client,
            said,
        }));
        Server { says, heard }
    }

    fn joined(root: &str) -> Message {
        join(&format!("option_trades:{root}"))
    }

    fn ack(root: &str, status: &str) -> Value {
        json!([format!("option_trades:{root}"), {"response": {}, "status": status}])
    }

    fn print(root: &str, id: &str) -> Value {
        json!([format!("option_trades:{root}"), {"id": id, "option_symbol": "XYZ261218C00100000"}])
    }

    #[tokio::test(start_paused = true)]
    async fn a_channel_is_joined_and_its_prints_heard_after_the_ack() {
        let (stream, queue) = queued();
        let mut server = listen(&queue);
        let mut spy = stream.subscribe("SPY");
        assert_eq!(server.hears().await, joined("SPY"));
        let mut qqq = stream.subscribe("QQQ");
        assert_eq!(server.hears().await, joined("QQQ"));
        server.say(ack("SPY", "ok"));
        server.say(print("SPY", "a"));
        server.say(print("QQQ", "b"));
        server.say(print("IWM", "c"));
        let Heard::Print(payload) = spy.recv().await.expect("a print") else {
            panic!("not a print");
        };
        assert_eq!(payload["id"], "a");
        assert!(matches!(qqq.recv().await, Ok(Heard::Print(p)) if p["id"] == "b"));
    }

    #[tokio::test(start_paused = true)]
    async fn a_refused_handshake_is_the_plans_refusal() {
        let (stream, queue) = queued();
        queue
            .lock()
            .expect("the queue")
            .push_back(Err(SendError::Handshake(403)));
        let mut spy = stream.subscribe("SPY");
        let Ok(Heard::Refused(why)) = spy.recv().await else {
            panic!("not refused");
        };
        assert!(
            why.contains("(403)") && why.contains("Advanced plan"),
            "{why}"
        );

        let (stream, queue) = queued();
        queue
            .lock()
            .expect("the queue")
            .push_back(Err(SendError::Handshake(400)));
        let mut spy = stream.subscribe("SPY");
        assert!(matches!(spy.recv().await, Ok(Heard::Lapsed(why)) if why.contains("(400)")));
    }

    #[tokio::test(start_paused = true)]
    async fn a_refused_join_ends_that_channel_alone() {
        let (stream, queue) = queued();
        let mut server = listen(&queue);
        let mut spy = stream.subscribe("SPY");
        let mut qqq = stream.subscribe("QQQ");
        server.hears().await;
        server.hears().await;
        server.say(json!(["option_trades:SPY", {"response": "not entitled", "status": "error"}]));
        server.say(print("QQQ", "b"));
        assert_eq!(
            spy.recv().await,
            Ok(Heard::Refused(
                "unusual-whales: option_trades:SPY refused: not entitled".into()
            ))
        );
        assert!(matches!(qqq.recv().await, Ok(Heard::Print(p)) if p["id"] == "b"));
    }

    /// Silence is a ping, then a drop once no pong answers it.
    #[tokio::test(start_paused = true)]
    async fn a_silent_or_dropped_socket_says_shut_and_the_redial_joins_again() {
        for (case, silent) in [("silent", true), ("dropped", false)] {
            let (stream, queue) = queued();
            let mut first = listen(&queue);
            let mut spy = stream.subscribe("SPY");
            assert_eq!(first.hears().await, joined("SPY"), "{case}");
            let start = Instant::now();
            if silent {
                assert!(matches!(first.hears().await, Message::Ping(_)));
                assert_eq!(start.elapsed(), PING_AFTER);
            }
            let mut second = listen(&queue);
            if !silent {
                drop(first);
            }
            assert_eq!(
                spy.recv().await,
                Ok(Heard::Shut(RECONNECTING.into())),
                "{case}"
            );
            if silent {
                assert_eq!(start.elapsed(), PING_AFTER + PONG_WITHIN);
            }
            assert_eq!(second.hears().await, joined("SPY"), "{case}");
            second.say(print("SPY", "a"));
            assert!(
                matches!(spy.recv().await, Ok(Heard::Print(p)) if p["id"] == "a"),
                "{case}"
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_socket_closes_once_no_channel_is_held() {
        let (stream, queue) = queued();
        let mut first = listen(&queue);
        let spy = stream.subscribe("SPY");
        assert_eq!(first.hears().await, joined("SPY"));
        drop(spy);
        assert!(first.heard.recv().await.is_none(), "the client let go");
        let mut second = listen(&queue);
        let _spy = stream.subscribe("SPY");
        assert_eq!(second.hears().await, joined("SPY"));
    }
}
