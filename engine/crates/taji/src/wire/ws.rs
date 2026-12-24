//! The kernel's WebSockets, `/ws/live` (changes), `/ws/agent` (chats) and
//! `/ws/market` (market data), upgraded off the std connection thread and
//! served on the kernel's runtime; `/ws/voice` is `voice.rs`'s. Every frame the
//! kernel sends is binary, [`frame`]'s layout; a client sends text, but for
//! `/ws/voice`'s `audio`, binary in the same layout ([`unframe`]). Past its
//! auth, a `/ws/live`, `/ws/agent` or `/ws/market` socket pings its client
//! every 15 s (`/ws/market`, every second) and closes 4408 `timeout` one
//! unheard for 45 s; a frame RFC 6455 refuses closes 1002.

use crate::wire::Code;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::io::Write;
use std::net::TcpStream;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use base64::Engine;
use futures_util::future::BoxFuture;
use futures_util::task::AtomicWaker;
use futures_util::{SinkExt, StreamExt};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use taji_brokerage::read;
use taji_brokerage::{
    DataProduct, EquitySession, InstrumentClass, Policy, ProviderId, ReadError, StreamAsk, Subject,
    Update,
};
use taji_plugin::{Refusal, Scope};
use taji_trading::ModelEvent;
use taji_trading::hub::history::{HistoryAsk, HistoryError, HistoryPart};
use taji_trading::hub::store::knowable;
use taji_trading::hub::{Feed, HistoryPlane, conflates, products};
use taji_types::OHLCV;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::runtime::Handle;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{Notify, broadcast, mpsc};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, Role, WebSocketConfig};
use tokio_tungstenite::tungstenite::{self, Message};

use super::data::{Days, DepthFold, Quoted, Steps, read_refusal};
use super::plugin_feed::refused as refusal_of;
use super::{Door, Reply, Request, Tokens};
use crate::agent::Agent;
use crate::data::chart_types::{Brick, Change, ChartType, Fold, TooMany};
use crate::data::{DataMessage, Sink, Subscriber, SubscriptionHandle, SubscriptionKey};
use crate::indicators::{Pushed, Slice};
use crate::tree::{Provenance, Source, liveness_word};
use crate::views;

pub(super) type Socket = WebSocketStream<Tcp>;

/// The phone's door's hold on a connection's socket: once ended, the socket's
/// reads end as at its client's EOF, and its loop closes it. Shutting the TCP
/// read side instead wakes no read on Windows, and resets the connection once
/// the client sends more, losing the close frame on its way.
#[derive(Default)]
pub(super) struct Ending {
    upgraded: AtomicBool,
    ended: AtomicBool,
    reader: AtomicWaker,
}

impl Ending {
    /// The socket's reads ended; `false` while its connection is not upgraded.
    pub(super) fn end(&self) -> bool {
        self.ended.store(true, Ordering::SeqCst);
        self.reader.wake();
        self.upgraded.load(Ordering::SeqCst)
    }
}

/// A socket's TCP stream, whose reads its [`Ending`], where it has one, ends.
pub(super) struct Tcp {
    tcp: tokio::net::TcpStream,
    ending: Option<Arc<Ending>>,
}

impl Tcp {
    /// What the client sends until it closes: read past a close frame, so the
    /// connection is not reset under the frame ([`CLOSE_WAIT`]).
    async fn drained(&mut self) {
        let mut sink = [0u8; 1024];
        while matches!(self.tcp.read(&mut sink).await, Ok(n) if n > 0) {}
    }
}

impl AsyncRead for Tcp {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        if let Some(ending) = &this.ending {
            ending.reader.register(cx.waker());
            if ending.ended.load(Ordering::SeqCst) {
                return Poll::Ready(Ok(()));
            }
        }
        Pin::new(&mut this.tcp).poll_read(cx, buf)
    }
}

impl AsyncWrite for Tcp {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.get_mut().tcp).poll_write(cx, buf)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().tcp).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().tcp).poll_shutdown(cx)
    }
}

/// The largest message a client may send; every one is a few hundred bytes of JSON.
const CLIENT_MAX: usize = 64 << 10;
/// How long a socket has to send its first message, the [`Auth`].
pub(super) const AUTH_WITHIN: Duration = Duration::from_secs(5);
/// How often a `/ws/live` socket compares the `rate_limits` rows.
const LIMITS_TICK: Duration = Duration::from_secs(1);
/// How often a `/ws/live` socket sends a `beat` frame so a silent socket is caught.
const BEAT_TICK: Duration = Duration::from_secs(10);
/// How often a socket pings its client. One that has heard nothing from its
/// client, a pong or a message, for [`UNHEARD`] is closed 4408 `timeout`: a
/// client gone without a close (a phone asleep, a network dropped) holds no socket.
const PING: Duration = Duration::from_secs(15);
const UNHEARD: Duration = Duration::from_secs(45);
/// A `/ws/market` socket's [`PING`], and how long a ping may go unanswered
/// before the socket stops draining: a pong comes only after the client has
/// read every byte sent ahead of the ping, which the kernel's own writes into
/// a slow link's buffers do not show.
const MARKET_PING: Duration = Duration::from_millis(if cfg!(test) { 250 } else { 1000 });
/// How long a close is given to go out; a peer not reading by then is dropped.
const CLOSE_WAIT: Duration = Duration::from_secs(1);
/// A `/ws/market` socket's `get`s read at once; past them a `get` waits its turn.
const GETS: usize = 16;
/// A tick stream's updates held per symbol while its writer is behind, the
/// newest kept: the hub's own upstream depth, so a socket behind is a consumer
/// behind as the `/ws/market` row says.
const TICK_DEPTH: usize = 128;

/// The token check, in time that does not depend on where `given` first differs.
pub(super) fn token_ok(given: &str, token: &str) -> bool {
    given.len() == token.len()
        && given
            .bytes()
            .zip(token.bytes())
            .fold(0u8, |differs, (a, b)| differs | (a ^ b))
            == 0
}

/// A GET at `path` as the HTTP routes see it, for the reads.
fn asked(path: String, token: Option<String>, scope: Scope) -> Request {
    Request {
        method: "GET".into(),
        path,
        body: Vec::new(),
        token,
        scope,
        hand: false,
        nonce: None,
        origin: None,
        upgrade: None,
        ws_key: None,
        accept_encoding: None,
        chat: None,
        client: None,
        by: None,
        asked: None,
        pane: None,
    }
}

/// No `Origin` (a script), or this port's own page under either loopback name.
pub(super) fn origin_ok(origin: Option<&str>, port: u16) -> bool {
    origin.is_none_or(|origin| {
        origin == format!("http://127.0.0.1:{port}") || origin == format!("http://localhost:{port}")
    })
}

pub(super) fn accept(key: &str) -> String {
    let mut sha = Sha1::new();
    sha.update(key.as_bytes());
    sha.update(b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
    base64::engine::general_purpose::STANDARD.encode(sha.finalize())
}

/// The 101, then `socket` on `runtime`, its reads ended by `ending` where
/// given; the calling thread returns.
pub(super) fn upgrade(
    mut stream: TcpStream,
    key: &str,
    runtime: &Handle,
    ending: Option<Arc<Ending>>,
    socket: impl FnOnce(Socket) -> BoxFuture<'static, ()> + Send + 'static,
) {
    if let Some(ending) = &ending {
        ending.upgraded.store(true, Ordering::SeqCst);
    }
    let head = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\nx-taji-version: {}\r\nx-taji-api: {}\r\n\r\n",
        accept(key),
        crate::VERSION,
        super::routes::API,
    );
    if stream
        .write_all(head.as_bytes())
        .and_then(|()| stream.flush())
        .and_then(|()| stream.set_nonblocking(true))
        .and_then(|()| stream.set_nodelay(true))
        .is_err()
    {
        return;
    }
    runtime.spawn(async move {
        let Ok(tcp) = tokio::net::TcpStream::from_std(stream) else {
            return;
        };
        let stream = Tcp { tcp, ending };
        let config = WebSocketConfig::default()
            .max_message_size(Some(CLIENT_MAX))
            .max_frame_size(Some(CLIENT_MAX));
        socket(WebSocketStream::from_raw_socket(stream, Role::Server, Some(config)).await).await;
    });
}

/// u32 LE header length, the header's JSON, then the Arrow IPC bytes if any.
pub(super) fn frame(header: &impl Serialize, arrow: Option<&[u8]>) -> Vec<u8> {
    let header = serde_json::to_string(header).expect("a header serializes");
    let arrow = arrow.unwrap_or_default();
    let mut out = Vec::with_capacity(4 + header.len() + arrow.len());
    out.extend_from_slice(
        &u32::try_from(header.len())
            .expect("a header under 4 GiB")
            .to_le_bytes(),
    );
    out.extend_from_slice(header.as_bytes());
    out.extend_from_slice(arrow);
    out
}

/// [`frame`]'s header's JSON and the bytes after it; `None` for bytes off its layout.
pub(super) fn unframe(bytes: &[u8]) -> Option<(Value, &[u8])> {
    let length = usize::try_from(u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?)).ok()?;
    let end = length.checked_add(4)?;
    Some((
        serde_json::from_slice(bytes.get(4..end)?).ok()?,
        &bytes[end..],
    ))
}

/// How long a send waits on a peer that is not reading before the socket ends.
const SEND_TIMEOUT: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 30 });

pub(super) async fn close(ws: &mut Socket, code: u16, reason: &str) {
    if code == 4409 {
        let peer = ws.get_ref().tcp.peer_addr().map(|peer| peer.to_string());
        log::warn!(
            "ws closed 4409 {reason}: {}",
            peer.as_deref().unwrap_or("peer gone")
        );
    }
    let frame = CloseFrame {
        code: CloseCode::from(code),
        reason: reason.into(),
    };
    // RFC 6455 §7.1.1: the client's close, or its EOF, before TCP closes.
    let closing = async {
        if ws.close(Some(frame)).await.is_ok() {
            while let Some(Ok(_)) = ws.next().await {}
        }
    };
    let _ = tokio::time::timeout(CLOSE_WAIT, closing).await;
}

/// Writes a 4401 close frame straight to `ws`'s TCP stream once its
/// [`Ending`] has ended its reads and left `tungstenite` terminated.
async fn close_revoked(ws: &mut Socket) {
    let mut bytes = Vec::with_capacity(16);
    let frame = tungstenite::protocol::frame::Frame::close(Some(CloseFrame {
        code: CloseCode::from(4401),
        reason: "unauthorized".into(),
    }));
    if frame.format(&mut bytes).is_err() {
        return;
    }
    let stream = ws.get_mut();
    let _ = tokio::time::timeout(SEND_TIMEOUT, async {
        let _ = stream.write_all(&bytes).await;
        let _ = stream.flush().await;
        let _ = stream.shutdown().await;
    })
    .await;
    let _ = tokio::time::timeout(CLOSE_WAIT, stream.drained()).await;
}

/// `bytes` as one binary message; `false` when it failed, or went unread for
/// [`SEND_TIMEOUT`] and the socket is closed 4409.
pub(super) async fn send(ws: &mut Socket, bytes: Vec<u8>) -> bool {
    sent(ws, Message::Binary(bytes.into())).await
}

/// [`send`] of any message.
async fn sent(ws: &mut Socket, message: Message) -> bool {
    match tokio::time::timeout(SEND_TIMEOUT, ws.send(message)).await {
        Ok(sent) => sent.is_ok(),
        Err(_) => {
            close(ws, 4409, "overflow").await;
            false
        }
    }
}

/// A client's first message on every socket.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Auth {
    /// `auth`.
    #[serde(rename = "type")]
    #[schemars(extend("const" = "auth"))]
    kind: String,
    /// One of this run's tokens.
    #[expect(dead_code, reason = "`authed` reads it before the rest")]
    token: super::answers::Secret,
    /// The wire's version the client speaks (`info.version`, `x-taji-api`): any but this kernel's closes 4400, saying both.
    #[serde(default)]
    api: Option<String>,
    /// `/ws/live`'s only: the last `seq` a reconnecting client heard, answered by `hello`'s `paths` or `resync`.
    #[serde(default)]
    since: Option<u64>,
    /// `/ws/live`'s only: `true` on the never-shown capture page, whose socket hears capture asks but is no window.
    #[serde(default)]
    hidden: Option<bool>,
}

impl Auth {
    /// # Errors
    /// Serde's words for a member off the schema, or what `type` or `api` is not.
    fn read(said: Value) -> Result<Self, String> {
        let auth = serde_json::from_value::<Self>(said).map_err(|e| e.to_string())?;
        if auth.kind != "auth" {
            return Err(format!(
                "a socket's first message is `auth`, not `{}`",
                auth.kind
            ));
        }
        match &auth.api {
            Some(api) if api != super::routes::API => Err(format!(
                "`api` is {api}; this kernel speaks {}",
                super::routes::API
            )),
            _ => Ok(auth),
        }
    }
}

/// The most bytes a close frame's reason holds (RFC 6455 §5.5, less its code).
const REASON_MAX: usize = 123;

/// The first message, within `within` ([`AUTH_WITHIN`]), is an [`Auth`] holding a token `door`
/// hears; the token's scope and the message, or `None` when the socket is
/// closed: 4401 without such a token, whatever else it says, else 4400 naming
/// what [`Auth::read`] refuses, or for a message over [`CLIENT_MAX`].
pub(super) async fn authed(
    ws: &mut Socket,
    tokens: &Tokens,
    door: &Door,
    within: Duration,
) -> Option<(Scope, Auth)> {
    let first = tokio::time::timeout(within, ws.next()).await;
    if let Ok(Some(Err(tungstenite::Error::Capacity(_)))) = first {
        close(ws, 4400, "unparseable").await;
        return None;
    }
    let admitted = match &first {
        Ok(Some(Ok(Message::Text(text)))) => {
            serde_json::from_str::<Value>(text).ok().and_then(|said| {
                let (scope, _) = door.scope(tokens, said["token"].as_str()?)?;
                Some((scope, said))
            })
        }
        _ => None,
    };
    let Some((scope, said)) = admitted else {
        if door.revoked() {
            close_revoked(ws).await;
        } else {
            close(ws, 4401, "unauthorized").await;
        }
        return None;
    };
    match Auth::read(said) {
        Ok(auth) => Some((scope, auth)),
        Err(why) => {
            close(ws, 4400, &why[..why.floor_char_boundary(REASON_MAX)]).await;
            None
        }
    }
}

/// What a client's message is to a socket's loop.
enum Heard {
    Ask(Value),
    Nothing,
    /// The socket is done: closed, broken, or closed 4400 for a message not
    /// text, over [`CLIENT_MAX`], or without an `id`.
    Gone,
}

/// A socket's check on its client: a ping every `every`, one at a time, and
/// when it last heard anything.
struct Peer {
    ping: tokio::time::Interval,
    heard: tokio::time::Instant,
    /// When the ping the client has not yet answered went out.
    unanswered: Option<tokio::time::Instant>,
}

impl Peer {
    fn new(every: Duration) -> Self {
        let now = tokio::time::Instant::now();
        let mut ping = tokio::time::interval_at(now + every, every);
        ping.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        Self {
            ping,
            heard: now,
            unanswered: None,
        }
    }

    /// At a ping's tick: the ping sent, unless one is still out, or `false`
    /// once the client has been unheard for [`UNHEARD`] and is closed 4408, or
    /// the ping failed.
    async fn pinged(&mut self, ws: &mut Socket) -> bool {
        if self.heard.elapsed() >= UNHEARD {
            close(ws, 4408, "timeout").await;
            return false;
        }
        if self.unanswered.is_some() {
            return true;
        }
        self.unanswered = Some(tokio::time::Instant::now());
        sent(ws, Message::Ping(Default::default())).await
    }

    /// How long the client has left its ping unanswered.
    fn waiting(&self) -> Duration {
        self.unanswered
            .map_or(Duration::ZERO, |sent| sent.elapsed())
    }
}

async fn heard(
    ws: &mut Socket,
    message: Option<Result<Message, tungstenite::Error>>,
    door: &Door,
    peer: &mut Peer,
) -> Heard {
    peer.heard = tokio::time::Instant::now();
    let text = match message {
        Some(Ok(Message::Text(text))) => text,
        Some(Ok(Message::Ping(_))) => return Heard::Nothing,
        Some(Ok(Message::Pong(_))) => {
            peer.unanswered = None;
            return Heard::Nothing;
        }
        Some(Ok(Message::Close(_))) => {
            // Sends the answer `tungstenite` queued: the close echoed, or 1002 for a code no frame may carry.
            let _ = tokio::time::timeout(CLOSE_WAIT, ws.flush()).await;
            return Heard::Gone;
        }
        Some(Ok(_) | Err(tungstenite::Error::Capacity(_))) => {
            close(ws, 4400, "unparseable").await;
            return Heard::Gone;
        }
        None | Some(Err(_)) if door.revoked() => {
            close_revoked(ws).await;
            return Heard::Gone;
        }
        Some(Err(tungstenite::Error::Protocol(_))) => {
            close(ws, 1002, "protocol").await;
            return Heard::Gone;
        }
        None | Some(Err(_)) => return Heard::Gone,
    };
    let ask = serde_json::from_str::<Value>(&text).unwrap_or(Value::Null);
    if ask["id"].is_string() {
        Heard::Ask(ask)
    } else {
        close(ws, 4400, "unparseable").await;
        Heard::Gone
    }
}

/// One kept or live agent frame, `event: <name>\ndata: <json>\n\n`, as a [`ChatEvent`].
fn agent_header(id: &str, sse: &str) -> Spoken {
    let mut lines = sse.lines();
    let event = lines
        .next()
        .and_then(|line| line.strip_prefix("event: "))
        .unwrap_or_default();
    let data = lines
        .next()
        .and_then(|line| line.strip_prefix("data: "))
        .and_then(|data| serde_json::from_str(data).ok())
        .unwrap_or(Value::Null);
    Spoken::Event(ChatEvent {
        kind: "agent",
        id: id.into(),
        event: event.into(),
        data: ChatData(data),
        seq: 0,
    })
}

/// Each `recv` of `source` mapped and sent to the writer, until the writer
/// goes or the source closes; a lag is the writer's `overflow`.
async fn forward<T: Clone, O>(
    mut source: broadcast::Receiver<T>,
    out: mpsc::Sender<O>,
    map: impl Fn(T) -> O,
    overflow: O,
) {
    loop {
        let got = tokio::select! {
            () = out.closed() => return,
            got = source.recv() => got,
        };
        let sent = match got {
            Ok(item) => out.send(map(item)).await,
            Err(RecvError::Lagged(_)) => {
                let _ = out.send(overflow).await;
                return;
            }
            Err(RecvError::Closed) => return,
        };
        if sent.is_err() {
            return;
        }
    }
}

/// How many stamped changes the ring keeps for a reconnect's `since`, the
/// change channel's own depth.
const RING: usize = 4096;

/// A frame carries a node's value only under this size, serialized; past it
/// the path alone (`link` is 4,574 bytes on 9 rows, `ui` 49).
const CARRY_MAX: usize = 8 << 10;

/// The small nodes a `/ws/live` frame carries whole, as the loop last framed
/// them; empty, each frame is its path alone.
#[derive(Default)]
pub struct Small {
    /// The `link` node and the [`Small::generation`] it was composed at.
    pub link: Option<(u64, Value)>,
    /// The `ui` node (`display_tz`, `stage`); no generation guards it, so an
    /// off-loop writer of either field must add one.
    pub ui: Option<Value>,
    /// Bumped by a writer off the loop (a settings switch): a `link` composed
    /// before it is stale, so its frames go path-only until the loop stores anew.
    pub generation: u64,
}

/// The cell the loop fills and every `/ws/live` drain reads.
pub type Carried = Arc<Mutex<Small>>;

/// Stores `compose`'s `link` under the generation read BEFORE it, so a
/// settings switch written while it composes leaves it stale.
pub(crate) fn carry_link(small: &Carried, compose: impl FnOnce() -> Value) {
    let generation = small.lock().expect("never poisoned").generation;
    let link = compose();
    small.lock().expect("never poisoned").link = Some((generation, link));
}

/// One change and the `seq` the kernel's one counter gave it.
#[derive(Clone, Debug)]
pub struct Stamped(pub u64, pub ModelEvent);

/// The newest `seq` and the paths stamped behind it, for a `since`.
struct Ring {
    seq: u64,
    kept: VecDeque<(u64, String)>,
    /// The newest `seq` whose path is lost to a `since`: evicted, or the boot.
    lost: u64,
}

impl Ring {
    /// Counted from the boot's Unix microsecond, past any `seq` a previous
    /// run reached (under one change a microsecond), so its `since` is a resync.
    fn booted() -> Self {
        // A clock set back between runs can land a previous run's `since` inside.
        Self::at(
            taji_types::clock::system_now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_micros() as u64),
        )
    }

    /// Counted from `boot`.
    fn at(boot: u64) -> Self {
        Self {
            seq: boot,
            kept: VecDeque::new(),
            lost: boot,
        }
    }

    fn stamp(&mut self, path: String) -> u64 {
        self.seq += 1;
        if self.kept.len() == RING
            && let Some((evicted, _)) = self.kept.pop_front()
        {
            self.lost = evicted;
        }
        self.kept.push_back((self.seq, path));
        self.seq
    }

    /// Each distinct path stamped after `since`, by its newest stamp; `None`
    /// when the ring cannot tell (lost, or a `since` from another run).
    fn since(&self, since: u64) -> Option<Vec<String>> {
        if since < self.lost || since > self.seq {
            return None;
        }
        let mut seen = std::collections::HashSet::new();
        let mut paths: Vec<String> = (self.kept.iter().rev())
            .take_while(|(seq, _)| *seq > since)
            .filter(|(_, path)| seen.insert(path.as_str()))
            .map(|(_, path)| path.clone())
            .collect();
        paths.reverse();
        Some(paths)
    }
}

/// The kernel's one change counter, its ring and the channel every change
/// goes out on: each sender, on the loop or off it, holds a clone, so no
/// change is ever sent unstamped.
#[derive(Clone)]
pub struct Stamper {
    ring: Arc<Mutex<Ring>>,
    stamped: broadcast::Sender<Stamped>,
}

impl Stamper {
    /// The first `seq` one past [`Ring::booted`]'s, the channel [`RING`] deep.
    pub fn booted() -> Self {
        Self::deep(RING)
    }

    fn deep(depth: usize) -> Self {
        Self {
            ring: Arc::new(Mutex::new(Ring::booted())),
            stamped: broadcast::channel(depth).0,
        }
    }

    /// [`Stamper::booted`] at the Unix microsecond `boot`.
    #[cfg(test)]
    fn booted_at(boot: u64) -> Self {
        Self {
            ring: Arc::new(Mutex::new(Ring::at(boot))),
            ..Self::booted()
        }
    }

    /// `event` stamped, kept for a `since` and sent; the `seq` it carries.
    pub fn send(&self, event: ModelEvent) -> u64 {
        let mut ring = self.ring.lock().expect("never poisoned");
        let seq = ring.stamp(path_of(&event).to_string());
        // Sent under the lock: two senders' changes go out in stamp order.
        // With no receiver it is an `Err` nobody reads; the ring keeps it.
        let _ = self.stamped.send(Stamped(seq, event));
        seq
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Stamped> {
        self.stamped.subscribe()
    }

    /// The path `seq` stamped, while the ring keeps it.
    pub fn path(&self, seq: u64) -> Option<String> {
        let ring = self.ring.lock().expect("never poisoned");
        let first = ring.kept.front()?.0;
        let at = usize::try_from(seq.checked_sub(first)?).ok()?;
        ring.kept.get(at).map(|(_, path)| path.clone())
    }

    /// Whether the ring keeps `seq` and no later kept `seq` stamps its path.
    pub fn newest(&self, seq: u64) -> bool {
        let ring = self.ring.lock().expect("never poisoned");
        let mut from = ring.kept.iter().skip_while(|(kept, _)| *kept < seq);
        match from.next() {
            Some((kept, path)) if *kept == seq => from.all(|(_, later)| later != path),
            _ => false,
        }
    }

    /// The newest `seq` stamped.
    fn seq(&self) -> u64 {
        self.ring.lock().expect("never poisoned").seq
    }
}

/// What every `/ws/live` socket shares: the stamped changes, the carried
/// nodes, and the captures a page socket is asked for.
#[derive(Clone)]
pub(crate) struct Live {
    stamper: Stamper,
    small: Carried,
    /// The plane whose hub the `rate_limits` frame reads; none, no frame.
    limits: Option<Arc<dyn HistoryPlane>>,
    pub(super) capture: Arc<super::capture::Capture>,
    /// How many sockets the page's token holds open, a `hidden` one not
    /// counted.
    pages: Arc<AtomicUsize>,
}

impl Live {
    pub(crate) fn new(stamper: Stamper, small: Carried) -> Self {
        Self {
            stamper,
            small,
            limits: None,
            capture: Arc::new(super::capture::Capture::new(super::capture::WAIT)),
            pages: Arc::default(),
        }
    }

    /// Whether a page holds a socket open: a window to show an approval in.
    pub(crate) fn window(&self) -> bool {
        self.pages.load(Ordering::Relaxed) > 0
    }

    /// These sockets also hear `rate_limits` off `plane`'s hub.
    pub(crate) fn limits(self, plane: Arc<dyn HistoryPlane>) -> Self {
        Self {
            limits: Some(plane),
            ..self
        }
    }
}

fn path_of(event: &ModelEvent) -> &str {
    match event {
        ModelEvent::Changed { path } | ModelEvent::Failed { path, .. } => path,
        ModelEvent::Link { .. } => "link",
    }
}

/// `/ws/live`'s first frame: this connection and the kernel's change number.
#[derive(Serialize, JsonSchema)]
pub struct Hello {
    /// `hello`.
    #[serde(rename = "type")]
    #[schemars(extend("const" = "hello"))]
    kind: &'static str,
    /// This connection's name, which the window's indicator previews carry (its close is `ui/gone` on it).
    client: String,
    /// This run's current change number, one counter for every `/ws/live` socket from the boot's Unix microsecond.
    seq: u64,
    /// With the auth's `since`, each distinct path changed after it, by its newest change; absent without `since` or with `resync`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Vec<String>")]
    paths: Option<Vec<String>>,
    /// `true` when the kernel cannot tell what changed since the auth's `since` (older than the changes it keeps, or another run's): the client rereads everything. Absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "bool")]
    resync: Option<bool>,
}

/// A `changed` frame: the changes since the last frame, a link ceremony's verdict, or a page's capture ask.
#[derive(Serialize, JsonSchema)]
#[serde(untagged)]
pub enum Changes {
    Envelope(Envelope),
    Linked(Linked),
    Capture(super::capture::CaptureAsk),
}

/// The changes since the last frame, each distinct path once, at its newest place.
#[derive(Serialize, JsonSchema)]
pub struct Envelope {
    /// `changed`.
    #[serde(rename = "type")]
    #[schemars(extend("const" = "changed"))]
    kind: &'static str,
    /// The newest change this frame covers.
    seq: u64,
    /// Each path changed since the last frame, once.
    paths: Vec<PathChange>,
}

/// One changed path, with its node's body where the kernel holds it current and it is under 8 KB.
#[derive(Serialize, JsonSchema)]
pub struct PathChange {
    /// The changed node's path.
    path: String,
    /// `link` or `ui`, the node `value` is the body of: carried on `link`, `ui/display_tz` and `ui/stage`; else absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    node: Option<&'static str>,
    /// The `node`'s body as its read answers it; absent with `node`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "super::Node")]
    value: Option<super::Node>,
}

/// A link ceremony's success on `link`, a frame of its own.
#[derive(Serialize, JsonSchema)]
pub struct Linked {
    /// `changed`.
    #[serde(rename = "type")]
    #[schemars(extend("const" = "changed"))]
    kind: &'static str,
    /// The change this frame is.
    seq: u64,
    /// `link`.
    #[schemars(extend("const" = "link"))]
    path: &'static str,
    /// The record the ceremony sealed, so links in flight together never answer each other's wait.
    record: String,
}

/// A change that failed, a frame of its own: a framed `failed` is never heard again by a client away when it came.
#[derive(Serialize, JsonSchema)]
pub struct Failure {
    /// `failed`.
    #[serde(rename = "type")]
    #[schemars(extend("const" = "failed"))]
    kind: &'static str,
    /// The change this frame is.
    seq: u64,
    /// The node that failed to change; `link` for a link ceremony's.
    path: String,
    /// Why.
    err: String,
    /// A link ceremony's: the record it was sealing; else absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    record: Option<String>,
}

/// The change source outran the socket, which lost what is unknown: the client rereads everything.
#[derive(Serialize, JsonSchema)]
pub struct Lagged {
    /// `lagged`.
    #[serde(rename = "type")]
    #[schemars(extend("const" = "lagged"))]
    kind: &'static str,
    /// The kernel's change number when the loss was found.
    seq: u64,
}

/// `/ws/live`'s heartbeat, sent every 10 s so a client hearing nothing for 25 s may count the socket dead; no change, so no `seq`.
#[derive(Serialize, JsonSchema)]
pub struct Beat {
    /// `beat`.
    #[serde(rename = "type")]
    #[schemars(extend("const" = "beat"))]
    pub kind: &'static str,
}

/// One `changed` path of an envelope, with its node's value where `small`
/// holds it current and under [`CARRY_MAX`].
fn change(path: String, small: &Small) -> PathChange {
    let carried = match path.as_str() {
        "link" => small
            .link
            .as_ref()
            .filter(|(generation, _)| *generation == small.generation)
            .map(|(_, value)| ("link", value)),
        "ui/display_tz" | "ui/stage" => small.ui.as_ref().map(|value| ("ui", value)),
        _ => None,
    };
    let carried =
        carried.filter(|(_, value)| serde_json::to_vec(value).is_ok_and(|v| v.len() <= CARRY_MAX));
    PathChange {
        path,
        node: carried.map(|(node, _)| node),
        value: carried.map(|(_, value)| super::Node(value.clone())),
    }
}

/// A live socket's frames not yet sent, in arrival order.
#[derive(Default)]
struct Unsent {
    entries: Vec<Due>,
    /// Each pending `changed` path's newest `seq`: an older entry for it is skipped.
    newest: HashMap<String, u64>,
}

/// A frame due, by the `seq` it covers; all but `Changed` a frame of its own, never merged.
enum Due {
    Changed(u64, String),
    Failed(u64, String, String),
    /// A link ceremony's verdict: its record, and why it failed.
    Link(u64, String, Option<String>),
    Lagged(u64),
}

impl Unsent {
    fn hear(&mut self, Stamped(seq, event): Stamped) {
        self.entries.push(match event {
            ModelEvent::Changed { path } => {
                self.newest.insert(path.clone(), seq);
                Due::Changed(seq, path)
            }
            ModelEvent::Failed { path, err } => Due::Failed(seq, path, err),
            ModelEvent::Link { record, err } => Due::Link(seq, record, err),
        });
    }

    /// Back to back, one `lagged` stands for both: the client rereads once.
    fn lagged(&mut self, seq: u64) {
        if let Some(Due::Lagged(last)) = self.entries.last_mut() {
            *last = seq;
            return;
        }
        self.entries.push(Due::Lagged(seq));
    }

    /// Every frame due, each with the newest `seq` it covers: each run of
    /// `changed` one envelope, each path in it once at its newest place,
    /// ahead of the whole frame that ends the run.
    fn drain(&mut self, small: &Small) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        let mut paths: Vec<PathChange> = Vec::new();
        let mut covered = 0;
        let flush = |out: &mut Vec<Vec<u8>>, paths: &mut Vec<PathChange>, covered: u64| {
            if !paths.is_empty() {
                let envelope = Envelope {
                    kind: "changed",
                    seq: covered,
                    paths: std::mem::take(paths),
                };
                out.push(frame(&Changes::Envelope(envelope), None));
            }
        };
        for entry in std::mem::take(&mut self.entries) {
            let failure = |seq, path, err, record| Failure {
                kind: "failed",
                seq,
                path,
                err,
                record,
            };
            let whole = match entry {
                Due::Changed(seq, path) => {
                    if self.newest.get(&path) == Some(&seq) {
                        paths.push(change(path, small));
                        covered = seq;
                    }
                    continue;
                }
                Due::Failed(seq, path, err) => frame(&failure(seq, path, err, None), None),
                Due::Link(seq, record, None) => {
                    let linked = Linked {
                        kind: "changed",
                        seq,
                        path: "link",
                        record,
                    };
                    frame(&Changes::Linked(linked), None)
                }
                Due::Link(seq, record, Some(err)) => {
                    frame(&failure(seq, "link".into(), err, Some(record)), None)
                }
                Due::Lagged(seq) => frame(
                    &Lagged {
                        kind: "lagged",
                        seq,
                    },
                    None,
                ),
            };
            flush(&mut out, &mut paths, covered);
            out.push(whole);
        }
        flush(&mut out, &mut paths, covered);
        self.newest.clear();
        out
    }
}

/// What a closed `/ws/live` tells the app: the scope it authed as and the
/// `client` its `hello` named.
pub(super) type Gone = Arc<dyn Fn(Scope, String) + Send + Sync>;

/// After auth, `hello` naming this connection (`client`, what the window's
/// indicator previews carry) and the kernel's current `seq`, with `paths`
/// since the auth's `since` or `resync`; then the changes, at most once a
/// [`FRAME`]. A client sends nothing here; anything it sends closes the
/// socket 4400. However it ends after the `hello`, `gone` hears the client.
/// A page socket whose auth carries `"hidden":true` hears capture asks but is
/// no window.
pub(super) async fn live(mut ws: Socket, tokens: Arc<Tokens>, door: Door, live: Live, gone: Gone) {
    let Some((scope, auth)) = authed(&mut ws, &tokens, &door, AUTH_WITHIN).await else {
        return;
    };
    let client = taji_types::ids::mint("client").to_string();
    let page = scope == Scope::Page;
    let asks = page.then(|| live.capture.page());
    let window = page && auth.hidden != Some(true);
    if window {
        live.pages.fetch_add(1, Ordering::Relaxed);
    }
    serve_live(&mut ws, &client, auth.since, &live, asks, &door, BEAT_TICK).await;
    if window {
        live.pages.fetch_sub(1, Ordering::Relaxed);
    }
    gone(scope, client);
}

/// A live socket's stamped changes, its `hello` and the `floor` at or under
/// which a received change is already counted in that `hello`.
fn opened(
    live: &Live,
    client: &str,
    since: Option<u64>,
) -> (broadcast::Receiver<Stamped>, Hello, u64) {
    // Subscribed before the counter is read: a change stamped between is
    // received and dropped by `floor`, never lost.
    let changes = live.stamper.subscribe();
    let ring = live.stamper.ring.lock().expect("never poisoned");
    let since = since.map(|since| ring.since(since));
    let hello = Hello {
        kind: "hello",
        client: client.to_string(),
        seq: ring.seq,
        resync: matches!(since, Some(None)).then_some(true),
        paths: since.flatten(),
    };
    (changes, hello, ring.seq)
}

/// A `/ws/live` subscriber's stamped changes as its socket frames them,
/// drained at its [`Pace`], so a burst is one envelope.
pub(crate) struct Frames {
    changes: broadcast::Receiver<Stamped>,
    /// At or under it, a received change is already counted in the `hello`.
    floor: u64,
    unsent: Unsent,
    open: bool,
    pace: Pace,
    live: Live,
}

impl Frames {
    /// The subscription and the `hello` that opens it.
    fn opened(live: &Live, client: &str, since: Option<u64>) -> (Self, Hello) {
        let (changes, hello, floor) = opened(live, client, since);
        let frames = Self {
            changes,
            floor,
            unsent: Unsent::default(),
            open: true,
            pace: Pace::new(tokio::time::Instant::now()),
            live: live.clone(),
        };
        (frames, hello)
    }

    /// The next drained frames. Cancel-safe: what was heard stays unsent.
    async fn next(&mut self) -> Vec<Vec<u8>> {
        loop {
            tokio::select! {
                got = self.changes.recv(), if self.open => {
                    match got {
                        Ok(Stamped(seq, _)) if seq <= self.floor => continue,
                        Ok(stamped) => self.unsent.hear(stamped),
                        // Resumed at the oldest kept: what comes is at or under the counter now.
                        // The counter at the floor, every change lost is one a `lagged` already stood for.
                        Err(RecvError::Lagged(_)) => {
                            let seq = self.live.stamper.seq();
                            if seq == self.floor {
                                continue;
                            }
                            self.floor = seq;
                            self.unsent.lagged(seq);
                        }
                        Err(RecvError::Closed) => {
                            self.open = false;
                            continue;
                        }
                    }
                    self.pace.heard();
                }
                () = tokio::time::sleep_until(self.pace.due.unwrap_or(self.pace.drained)), if self.pace.due.is_some() => {
                    self.pace.drained(tokio::time::Instant::now());
                    // The guard is a temporary: never held across the sends.
                    return self.unsent.drain(&self.live.small.lock().expect("never poisoned"));
                }
                else => std::future::pending::<()>().await,
            }
        }
    }
}

/// A page's socket also hears `asks`, each capture's `changed ui/capture`,
/// with no `seq`: it changes no node a `since` would reread. A silent socket
/// hears a `beat` every `beat` ([`BEAT_TICK`]).
async fn serve_live(
    ws: &mut Socket,
    client: &str,
    since: Option<u64>,
    live: &Live,
    mut asks: Option<broadcast::Receiver<super::capture::CaptureAsk>>,
    door: &Door,
    beat: Duration,
) {
    let (mut frames, hello) = Frames::opened(live, client, since);
    if !send(ws, frame(&hello, None)).await {
        return;
    }
    // A sliding window drains with no event, so the rows are compared on a
    // tick rather than on a charge.
    let mut limits_tick = tokio::time::interval(LIMITS_TICK);
    limits_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut limits_sent = super::limits::Sent::default();
    let mut beat_tick = tokio::time::interval_at(tokio::time::Instant::now() + beat, beat);
    beat_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut peer = Peer::new(PING);
    loop {
        tokio::select! {
            _ = peer.ping.tick() => {
                if !peer.pinged(ws).await {
                    return;
                }
            }
            _ = beat_tick.tick() => {
                // No `seq`: changes no node, so it stays outside the numbered run and `since`.
                if !send(ws, frame(&Beat { kind: "beat" }, None)).await {
                    return;
                }
            }
            _ = limits_tick.tick(), if live.limits.is_some() => {
                let hub = live.limits.as_ref().and_then(|plane| plane.hub());
                let logins = limits_sent.fresh(super::limits::rows(hub.as_deref()));
                if logins.is_empty() {
                    continue;
                }
                // No `seq`: the counter stands above changes not yet framed, and a client's `since` would pass them.
                let moved = super::limits::RateLimitsChanged { kind: "rate_limits", logins };
                if !send(ws, frame(&moved, None)).await {
                    return;
                }
            }
            out = frames.next() => {
                for framed in out {
                    if !send(ws, framed).await {
                        return;
                    }
                }
            }
            Some(ask) = async { asks.as_mut()?.recv().await.ok() }, if asks.is_some() => {
                if !send(ws, frame(&Changes::Capture(ask), None)).await {
                    return;
                }
            }
            message = ws.next() => match heard(ws, message, door, &mut peer).await {
                Heard::Nothing => {}
                Heard::Gone => return,
                Heard::Ask(_) => {
                    close(ws, 4400, "unparseable").await;
                    return;
                }
            },
        }
    }
}

/// What `/ws/live` would send a socket opened now, frame by frame, with no
/// socket: a test's door onto the stream ([`crate::fake::Rig::live`]).
#[cfg(any(test, feature = "test-support"))]
pub struct LiveFrames {
    frames: Frames,
    sent: VecDeque<Vec<u8>>,
    runtime: tokio::runtime::Runtime,
}

#[cfg(any(test, feature = "test-support"))]
impl LiveFrames {
    pub(crate) fn opened(stamper: Stamper, small: Carried) -> Self {
        let (frames, hello) = Frames::opened(&Live::new(stamper, small), "test", None);
        Self {
            frames,
            sent: VecDeque::from([frame(&hello, None)]),
            runtime: tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("a runtime"),
        }
    }

    /// The next frame's header, `hello` first; `None` when none comes `within`.
    pub fn next(&mut self, within: Duration) -> Option<Value> {
        if self.sent.is_empty() {
            let frames = &mut self.frames;
            let out = self
                .runtime
                .block_on(async { tokio::time::timeout(within, frames.next()).await })
                .ok()?;
            self.sent.extend(out);
        }
        let bytes = self.sent.pop_front()?;
        let length = u32::from_le_bytes(bytes[..4].try_into().expect("a length")) as usize;
        Some(serde_json::from_slice(&bytes[4..4 + length]).expect("a JSON header"))
    }
}

/// What a chat subscription hands the writer, tagged with the subscription
/// it came from and the client's id for it.
enum Chat {
    Header(u64, Spoken),
    Overflow(u64, String),
}

/// One frame of a subscribed chat, kept ones first and then live.
#[derive(Serialize, JsonSchema)]
pub struct ChatEvent {
    /// `agent`.
    #[serde(rename = "type")]
    #[schemars(extend("const" = "agent"))]
    kind: &'static str,
    /// The client's own id for the subscription this frame belongs to.
    id: String,
    /// The chat's event name as the agent frames it (`prompt`, `update`, `question`, `done`, `turn`, `closed`, ...), whose payload `data` is.
    event: String,
    /// The event's payload as the agent gave it; `null` when it was not JSON.
    data: ChatData,
    /// This frame's number on the socket, counting from 1.
    seq: u64,
}

/// A chat event's payload, shaped by the event named beside it.
#[derive(Serialize, JsonSchema)]
pub struct ChatData(Value);

/// A `subscribe` the kernel refused, said on an open socket.
#[derive(Serialize, JsonSchema)]
pub struct ChatError {
    /// `error`.
    #[serde(rename = "type")]
    #[schemars(extend("const" = "error"))]
    kind: &'static str,
    /// The client's id for the refused `subscribe`.
    id: String,
    /// `404`: no such session.
    status: u16,
    /// `session`.
    error: &'static str,
    /// This frame's number on the socket, counting from 1.
    seq: u64,
}

/// A frame the writer numbers and sends.
#[derive(Serialize)]
#[serde(untagged)]
enum Spoken {
    Event(ChatEvent),
    Missing(ChatError),
}

impl Spoken {
    fn id(&self) -> &str {
        match self {
            Self::Event(event) => &event.id,
            Self::Missing(error) => &error.id,
        }
    }

    fn number(&mut self, number: u64) {
        match self {
            Self::Event(event) => event.seq = number,
            Self::Missing(error) => error.seq = number,
        }
    }
}

/// A chat client's `subscribe`: the chat of an Agent session, framed under the client's `id`; one `id` holds one subscription, which a second `subscribe` of it replaces.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChatSubscribe {
    /// `subscribe`.
    #[serde(rename = "type")]
    #[schemars(extend("const" = "subscribe"))]
    kind: String,
    /// The client's own name for this subscription, on every frame of it.
    id: String,
    /// The Agent session whose chat to follow; an unknown one is answered with an `error` frame.
    agent: String,
}

/// A chat client's `unsubscribe`: the chat under `id` is no longer sent; no answer.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChatUnsubscribe {
    /// `unsubscribe`.
    #[serde(rename = "type")]
    #[schemars(extend("const" = "unsubscribe"))]
    kind: String,
    /// The `id` the chat was subscribed under.
    id: String,
}

/// The two things a `/ws/agent` client says, told apart by their members.
#[derive(Deserialize)]
#[serde(untagged)]
enum ChatAsk {
    Subscribe(ChatSubscribe),
    Unsubscribe(ChatUnsubscribe),
}

impl ChatAsk {
    fn id(&self) -> &str {
        match self {
            Self::Subscribe(ask) => &ask.id,
            Self::Unsubscribe(ask) => &ask.id,
        }
    }
}

/// After auth, `hello`, then every subscribed chat's frames, kept then live,
/// each numbered by `seq`, through one writer; a chat that lags closes the
/// socket 4409. A frame queued for a subscription since replaced or ended is
/// never sent, its lag included.
pub(super) async fn agent(mut ws: Socket, tokens: Arc<Tokens>, door: Door, agent: Arc<Agent>) {
    match authed(&mut ws, &tokens, &door, AUTH_WITHIN).await {
        Some((scope, _)) if super::routes::get_scopes("ws/agent").contains(&scope) => {}
        Some(_) => return close(&mut ws, 4403, "scope").await,
        None => return,
    }
    let (out, mut writer) = mpsc::channel::<Chat>(4096);
    let mut seq = 0u64;
    let hello = Numbered {
        frame: Greeting { kind: "hello" },
        seq,
    };
    if !send(&mut ws, frame(&hello, None)).await {
        return;
    }
    // By the client's id: its current subscription's number and task.
    let mut chats: HashMap<String, (u64, tokio::task::JoinHandle<()>)> = HashMap::new();
    let mut subscriptions = 0u64;
    let mut peer = Peer::new(PING);
    'socket: loop {
        let mut said = tokio::select! {
            _ = peer.ping.tick() => {
                if !peer.pinged(&mut ws).await {
                    break 'socket;
                }
                continue 'socket;
            }
            sent = writer.recv() => {
                let current = |id: &str, of: u64| chats.get(id).is_some_and(|(current, _)| *current == of);
                match sent {
                    Some(Chat::Header(of, said)) => {
                        if !current(said.id(), of) {
                            continue 'socket;
                        }
                        said
                    }
                    Some(Chat::Overflow(of, id)) if !current(&id, of) => continue 'socket,
                    Some(Chat::Overflow(..)) | None => {
                        close(&mut ws, 4409, "overflow").await;
                        break 'socket;
                    }
                }
            }
            message = ws.next() => 'heard: {
                let ask = match heard(&mut ws, message, &door, &mut peer).await {
                    Heard::Ask(ask) => ask,
                    Heard::Nothing => continue 'socket,
                    Heard::Gone => break 'socket,
                };
                let asked = serde_json::from_value::<ChatAsk>(ask);
                if let Some((_, was)) = asked.as_ref().ok().and_then(|asked| chats.remove(asked.id())) {
                    was.abort();
                }
                match asked {
                    Ok(ChatAsk::Subscribe(ChatSubscribe { kind, id, agent: session })) if kind == "subscribe" => {
                        let Some((kept, frames)) = agent.frames(&session) else {
                            // An unknown session is said, never a reason to close.
                            break 'heard Spoken::Missing(ChatError {
                                kind: "error",
                                id,
                                status: 404,
                                error: "session",
                                seq: 0,
                            });
                        };
                        subscriptions += 1;
                        let (of, out, to) = (subscriptions, out.clone(), id.clone());
                        chats.insert(id, (of, tokio::spawn(async move {
                            for sse in &kept {
                                if out.send(Chat::Header(of, agent_header(&to, sse))).await.is_err() {
                                    return;
                                }
                            }
                            forward(frames, out, {
                                let to = to.clone();
                                move |sse: String| Chat::Header(of, agent_header(&to, &sse))
                            }, Chat::Overflow(of, to)).await;
                        })));
                        continue 'socket;
                    }
                    Ok(ChatAsk::Unsubscribe(ChatUnsubscribe { kind, .. })) if kind == "unsubscribe" => continue 'socket,
                    _ => {
                        close(&mut ws, 4400, "unparseable").await;
                        break 'socket;
                    }
                }
            }
        };
        seq += 1;
        said.number(seq);
        if !send(&mut ws, frame(&said, None)).await {
            break 'socket;
        }
    }
    for (_, chat) in chats.into_values() {
        chat.abort();
    }
}

/// A refused request, as an `error` frame: the HTTP answer's status and body.
fn refusal(id: &str, refused: &Reply) -> Market {
    let error = serde_json::from_slice::<Value>(&refused.body).unwrap_or(Value::Null);
    Market::Refused(Refused {
        kind: "error",
        id: id.to_string(),
        status: refused.status,
        error,
    })
}

/// `error`, refusing subscription or `get` `id` with `status`, as an `error` frame.
fn refused(id: &str, status: u16, error: &impl Serialize) -> Market {
    Market::Refused(Refused {
        kind: "error",
        id: id.to_string(),
        status,
        error: serde_json::to_value(error).expect("a refusal serializes"),
    })
}

// No `///`: a flattened frame's description is its own kind's, which this
// type's would replace.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "Numbered{T}")]
pub struct Numbered<T> {
    #[serde(flatten)]
    pub(super) frame: T,
    /// This socket's count of the frames it sent before this one: `hello` 0, then one more a frame.
    pub(super) seq: u64,
}

/// `/ws/market`'s, `/ws/agent`'s and `/ws/voice`'s first frame, once the token is let in, `seq` 0.
#[derive(Serialize, JsonSchema)]
pub struct Greeting {
    /// `hello`.
    #[serde(rename = "type")]
    #[schemars(extend("const" = "hello"))]
    pub(super) kind: &'static str,
}

/// A `/ws/market` frame after `hello`, before it is numbered.
#[derive(Serialize)]
#[serde(untagged)]
enum Market {
    Rows(Rows),
    Status(Status),
    Refused(Refused),
    Answered(Answered),
    Dropped(Dropped),
}

/// A subscription's or a `get`'s rows, as Arrow IPC after the header; a view's in `rows`, with none.
#[derive(Serialize, JsonSchema)]
pub struct Rows {
    /// `rows`.
    #[serde(rename = "type")]
    #[schemars(extend("const" = "rows"))]
    kind: &'static str,
    /// The client's id for the subscription or `get`.
    id: String,
    /// A view stream's view, `positions`; else absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    view: Option<&'static str>,
    /// A view stream's rows: first every row, then only those a mark or an account change touched, the latest per row id. Else absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Vec<ViewRow>")]
    rows: Option<Vec<ViewRow>>,
    /// A bars or tick stream's: `true` history, oldest first in frames of at most 4,096 rows, merged by bucket (a styled stream's the whole series, in place of the client's rows); `false` live rows. Else absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "bool")]
    history: Option<bool>,
    /// `true` on a load's first frame, whether its first or one afresh (a relink, a reload, a joiner's greet): it replaces whatever rows the client held. Else absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "bool")]
    load: Option<bool>,
    /// An indicators stream's: the binding's object id; the frame's rows replace every row held for it at or after their first `start_dt`. Else absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    binding: Option<String>,
    /// A styled stream's live rows: the row they replace from, at which the client truncates, then appends them (none: truncate only). Else absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "u64")]
    from: Option<u64>,
    /// A `get`'s: the Arrow page's `cursor` metadata, `null` where it has none; absent on a stream's.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    cursor: Option<Option<String>>,
    /// A depth stream's live rows: what the book covers, `get/depth`'s `scope` metadata, where every symbol in the frame states one and they agree. Else absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "BookScope")]
    scope: Option<BookScope>,
}

/// What a depth book covers, each `null` where the source does not say.
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct BookScope {
    /// The levels a side holds.
    levels: Option<u32>,
    /// The venues the book joins, by MIC.
    venues: Option<Vec<String>>,
}

impl Rows {
    /// `id`'s rows, every other member absent.
    fn of(id: &str) -> Self {
        Self {
            kind: "rows",
            id: id.to_string(),
            view: None,
            rows: None,
            history: None,
            load: None,
            binding: None,
            from: None,
            cursor: None,
            scope: None,
        }
    }
}

/// One row of a view stream.
#[derive(Serialize, JsonSchema)]
pub struct ViewRow {
    /// `<account>/<symbol>`, or `<account>/*` the account's totals.
    id: String,
    /// The row as `…/account`'s `positions` row (the totals `{unrealized, day}`), the view's own figures; `null` a row closed.
    body: Option<Value>,
}

/// A subscription's source and liveness as they stand: a bars stream's whenever one of them changes, a tick stream's per symbol.
#[derive(Serialize, JsonSchema)]
pub struct Status {
    /// `status`.
    #[serde(rename = "type")]
    #[schemars(extend("const" = "status"))]
    kind: &'static str,
    /// The client's id for the subscription.
    id: String,
    /// The item it is of, `kind:text`.
    symbol: String,
    #[serde(flatten)]
    said: Box<Sourcing>,
}

/// Where a subscription's rows come from and how live they are.
#[derive(Clone, Serialize, JsonSchema)]
pub struct Sourcing {
    /// The provider of the newest rows (a bars history's load until a live upstream delivers, then that upstream's), `store` off the store, `failed` where refused, a row could not be carried or the pipeline died; `null` until a load says.
    provider: Option<&'static str>,
    /// `live`, `delayed`, `stale`, `disconnected` (a lapsed upstream, a source shut for its hours, a dead pipeline), `historical` or `not_connected`.
    liveness: String,
    /// How many seconds late a `delayed` feed's rows arrive; `null` unless `delayed`.
    delay_s: Option<i64>,
    /// When the last load or live bar arrived, a UTC second; `null` before one.
    last_tick_utc: Option<i64>,
    /// The session word the loaded bars cover, from what the load did; `null` until a load stamps it.
    session: Option<&'static str>,
    /// `true` off a venue fetch; `null` off the store, which does not say, and until a load stamps it.
    adjusted: Option<bool>,
    /// The close of the trading day before the newest bar's (a tick stream's: its symbol's `get/quotes` `prev_close`) exactly as the vendor serves it; `null` on D, W and M bars, until read and where none is served.
    prev_close: Option<rust_decimal::Decimal>,
    /// A refused load's, a refused symbol's or a lapsed upstream's reason, the hub's words; `null` while none.
    error: Option<String>,
    /// The refusal's `ReadError` tag (`not_served`, `not_listed`, `fetch_first`, …); `null` while none.
    code: Option<&'static str>,
    /// The `[from_utc, to_utc)` spans inside the history no source vouches for, each asked to fill; absent when none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    gaps: Vec<(i64, i64)>,
    /// Which provider answers each stretch of a composed history, as `get/bars`' `segments`; absent when one series answers.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    segments: Vec<taji_brokerage::Segment>,
    /// A bars stream's: the finer interval its history is built from (`1s`, `1m`, `5m`, `30m`, `1h`, `4h`, `D`); absent where the bars asked are the provider's own, and on a tick stream's.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    built_from: Option<&'static str>,
    /// `none` once a read before the first row found nothing (a client stops asking), `refused` once one was refused; absent while older bars may exist.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    older: Option<&'static str>,
    /// The hub's words for the refused older read; absent but with `older` `refused`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    older_error: Option<String>,
    /// `true` while a daily equity bar's forming day carries no vendor day bar (its volume the regular-session minutes summed); absent otherwise.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    partial: bool,
    /// A bars stream's: the rate limits the series spends, every login's of each provider that answered it; absent on a tick stream's.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Vec<super::limits::Draw>")]
    draws: Option<Vec<super::limits::Draw>>,
    /// A bars stream's: every provider reading the class's bars, those serving the item first in the hub's order, then the rest; absent on a tick stream's.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Vec<ProviderCandidate>")]
    providers: Option<Vec<ProviderCandidate>>,
    /// A bars stream's: the ask's `provider` pin, `null` with none; absent on a tick stream's.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pin: Option<Option<&'static str>>,
    /// Each linked provider whose feed is down that would serve the item, in the hub's order: a bars stream's, those reading the class's bars, an option's only where it alone serves the class's bars; a tick stream's, those streaming the product, an option's likewise, absent while none.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Vec<DownProvider>")]
    down: Option<Vec<DownProvider>>,
    /// A spread's tick status: whether its provider streams it as one instrument; else absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "bool")]
    native: Option<bool>,
}

/// One provider that reads an item's class of bars, as a bars `status` names it.
#[derive(Clone, Serialize, JsonSchema)]
pub struct ProviderCandidate {
    /// The provider's word.
    provider: &'static str,
    /// Whether it serves the item, timeframe and adjustment asked.
    serves: bool,
    /// Its plan's access to the class's bars: `realtime`, `delayed`, `history`, `refused` or `unknown`.
    tier: &'static str,
    /// The adjustment it answers on, a `get/bars` word.
    basis: &'static str,
    /// Where it does not serve: the hub's word (`not_linked`, `vault_locked`, the basis it lacks, `delayed`, `not_served`); else absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    reason: Option<&'static str>,
}

/// A provider whose feed is down, as a bars `status` names it.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct DownProvider {
    /// The provider's word.
    provider: &'static str,
    /// Who acts: `starting` (nobody yet), `sign_in` (the person signs in), `retrying` (the provider, on its own) or `stopped` (the person reopens).
    #[schemars(extend("enum" = ["starting", "sign_in", "retrying", "stopped"]))]
    state: &'static str,
    /// Why it is down, the provider's words.
    reason: String,
    /// Whether `POST /verb/link/data/reopen` `{provider}` starts it again.
    reopen: bool,
}

/// A refusal: of a subscription, which ends, or of a `get`.
#[derive(Serialize, JsonSchema)]
pub struct Refused {
    /// `error`.
    #[serde(rename = "type")]
    #[schemars(extend("const" = "error"))]
    kind: &'static str,
    /// The client's id for the subscription or `get`.
    id: String,
    /// The HTTP status the read answers it with.
    status: u16,
    /// The refusal's body, as the HTTP read answers it.
    #[schemars(with = "super::answers::Refusal")]
    error: Value,
}

/// A `get`'s answer from a product that answers JSON.
#[derive(Serialize, JsonSchema)]
pub struct Answered {
    /// `json`.
    #[serde(rename = "type")]
    #[schemars(extend("const" = "json"))]
    kind: &'static str,
    /// The client's id for the `get`.
    id: String,
    /// The read's body, as `GET /get/<product>` answers it.
    body: Value,
}

/// An indicators stream's binding gone, or about to be resent whole: no row held for it stays.
#[derive(Serialize, JsonSchema)]
pub struct Dropped {
    /// `dropped`.
    #[serde(rename = "type")]
    #[schemars(extend("const" = "dropped"))]
    kind: &'static str,
    /// The client's id for the stream.
    id: String,
    /// The binding's object id.
    binding: String,
}

/// A client's subscription under its own `id`; a `stream` under an open id replaces it.
#[derive(Deserialize, JsonSchema)]
pub struct Stream {
    /// `stream`.
    #[serde(rename = "type")]
    #[schemars(extend("const" = "stream"))]
    #[expect(dead_code, reason = "the socket dispatched on it before the parse")]
    kind: String,
    /// The client's own id for the subscription.
    id: String,
    /// `bars`, `indicators`, `positions`, `quotes`, `depth`, `trades`, `option_flow`, `status`, `imbalance`, `statistics`, `chains` or a plugin's product, `<id>.<name>`.
    product: String,
    /// Each item `kind:text` as a read's, once: one subscription per item under the `id`. Every product's but `indicators`' and `positions`'.
    #[serde(default)]
    symbols: Option<Vec<String>>,
    /// A `positions` stream's account handles, each once.
    #[serde(default)]
    accounts: Option<Vec<String>>,
    /// An `indicators` stream's chart, `desk/<id>/chart[/<pane>]`.
    #[serde(default)]
    chart: Option<String>,
    /// A bars stream's timeframe word, as `get/bars` takes it; on a feature product with a shape, an intraday one folds its rows onto that chart's bars instead of `every`, as `get/<product>`'s `timeframe`.
    #[serde(default)]
    timeframe: Option<String>,
    /// A bars stream's basis, one of `get/bars`' four; absent the provider's own.
    #[serde(default)]
    adjustment: Option<String>,
    /// `regular`, `extended`, `24h`, `pre` or `post`: required of an equity's bars, `quotes`, `trades` and `depth`; a `timeframe` fold's bars' session, absent the item's bars default.
    #[serde(default)]
    session: Option<String>,
    /// A pin as a read's: a provider word or an account handle, linked and on; absent none.
    #[serde(default)]
    provider: Option<String>,
    /// A bars stream's reach: the first load goes back to this UTC second.
    #[serde(default)]
    from: Option<i64>,
    /// A `depth` stream's rows of this many ticks, 1 to 1000, as `get/depth` takes it.
    #[serde(default)]
    ticks: Option<i64>,
    /// A `depth` stream's best rows a side, 1 to 1000, as `get/depth` takes it.
    #[serde(default)]
    levels: Option<i64>,
    /// A styled bars stream's style, as `get/bars` takes it.
    #[serde(default)]
    style: Option<StyleWord>,
    /// The style's box size, as `get/bars` takes it.
    #[serde(default, rename = "box")]
    size: Option<StyleWord>,
    /// Point & figure's reversal count, as `get/bars` takes it.
    #[serde(default)]
    reversal: Option<StyleWord>,
    /// Line break's line count, as `get/bars` takes it.
    #[serde(default)]
    lines: Option<StyleWord>,
    /// Point & figure's one-step-back, as `get/bars` takes it.
    #[serde(default)]
    one_step_back: Option<StyleWord>,
    /// A feature product's fold step in seconds, 0.1 to 3600, as `get/<product>`'s `every`: a `cells` product's columns, a `values` or `profile` product's last row a slice (the newest `forming`), a `marks` product's sizes summed by price and side a slice (each sent once, closed). A `figures` product's figure words ride as its own words, the fold's alone.
    #[serde(default)]
    every: Option<StyleWord>,
    /// A feature product's fold on slices of uneven length, as `get/<product>`'s `grid`, in place of `every` and `timeframe`: `session`, one slice a chart session under `session`; `range` is a read's alone (400).
    #[serde(default)]
    grid: Option<super::data::GridWord>,
    /// A `chains` stream's expiry, `YYYY-MM-DD`, as the live `get/chains` takes it.
    #[serde(default)]
    expiry: Option<String>,
    /// A `chains` stream's `call` or `put`; absent both.
    #[serde(default)]
    right: Option<String>,
    /// A `chains` stream's lowest strike, decimal text.
    #[serde(default)]
    strike_min: Option<String>,
    /// A `chains` stream's highest strike, decimal text.
    #[serde(default)]
    strike_max: Option<String>,
    /// A plugin product's own words, each a string; any other member is 400 `bad_ask`.
    #[serde(flatten)]
    words: BTreeMap<String, String>,
}

/// A style word's value, read as its text.
#[derive(Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum StyleWord {
    Text(String),
    Number(serde_json::Number),
    Flag(bool),
}

impl StyleWord {
    fn text(&self) -> String {
        match self {
            StyleWord::Text(text) => text.clone(),
            StyleWord::Number(n) => n.to_string(),
            StyleWord::Flag(b) => b.to_string(),
        }
    }
}

/// A client's one-shot read of `GET /get/<product>?<query>`, `get/calc` included, answered once under its `id`.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Get {
    /// `get`.
    #[serde(rename = "type")]
    #[schemars(extend("const" = "get"))]
    #[expect(dead_code, reason = "the socket dispatched on it before the parse")]
    kind: String,
    /// The client's own id for the read.
    id: String,
    /// Any `GET /get/<product>` product.
    product: String,
    /// That product's query string, `cursor=<id>` included.
    #[serde(default)]
    query: Option<String>,
    /// The plugin whose pane asks, said by the window that frames it, as `x-taji-pane` is (403 `scope` on any other's token, and for no seated plugin with a `[ui]`): a get of a product its panes were not granted, itself or under a sum (`calc`), is 403 `scope`, and so is one with `refresh`. Absent, the socket's own token alone bounds it.
    #[serde(default)]
    pane: Option<String>,
}

/// A client's end of its subscription `id`.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Unsubscribe {
    /// `unsubscribe`.
    #[serde(rename = "type")]
    #[schemars(extend("const" = "unsubscribe"))]
    #[expect(dead_code, reason = "the socket dispatched on it before the parse")]
    kind: String,
    /// The client's id for the subscription.
    id: String,
}

/// A client's message as `T`; else `bad_ask` in serde's words.
fn parsed<T: serde::de::DeserializeOwned>(ask: Value) -> Result<T, ReadError> {
    serde_json::from_value(ask).map_err(|e| bad(e.to_string()))
}

impl Stream {
    /// Style word `word` ([`ChartType::of_words`]) as its text; an empty string is none.
    fn style_word(&self, word: &str) -> Option<String> {
        let value = match word {
            "style" => &self.style,
            "box" => &self.size,
            "reversal" => &self.reversal,
            "lines" => &self.lines,
            "one_step_back" => &self.one_step_back,
            _ => return None,
        };
        Some(value.as_ref()?.text()).filter(|text| !text.is_empty())
    }

    /// `every`, `grid` or `timeframe`, and `session`, as its product's fold ([`super::data::step_of`]:
    /// the read's words and refusals); `None` where they fold nothing.
    fn steps(&self) -> Result<Option<Steps>, Reply> {
        let every = self.every.as_ref().map(StyleWord::text);
        let word = |word: &str| match word {
            "every" => every.as_deref(),
            "grid" => self.grid.map(super::data::GridWord::wire),
            "timeframe" => self.timeframe.as_deref(),
            "session" => self.session.as_deref(),
            own => self.words.get(own).map(String::as_str),
        };
        super::data::step_of(&self.product, &word, true)
    }

    /// `bad_ask` for a member no field declares but the product's own words and a `figures`
    /// product's figure words ([`taji_plugin::Figures::takes`], its fold's): `class` as a read's,
    /// any other as serde's.
    fn takes_its_words(&self) -> Result<(), ReadError> {
        let own = (DataProduct::of_wire(&self.product).and_then(DataProduct::own))
            .map_or(&[][..], |own| own.words);
        let figures = crate::plugin::fold_of(&self.product).and_then(|(.., figures)| figures);
        let takes = |word: &str| own.contains(&word) || figures.is_some_and(|f| f.takes(word));
        match self.words.keys().find(|word| !takes(word)) {
            Some(word) if word == "class" => Err(bad(
                "class: each item names its kind (equity:AAPL); a stream takes no class",
            )),
            Some(word) => Err(bad(format!("unknown field `{word}`"))),
            None => Ok(()),
        }
    }
}

/// `rows` of `key` as one IPC stream of [`read::bars_stream_schema`]; the
/// reason one row cannot be carried exactly.
fn bars_ipc(key: &SubscriptionKey, rows: &[Row]) -> Result<Vec<u8>, String> {
    bars_batch(key, rows).map(|batch| read::encode_ipc(&batch))
}

/// [`bars_ipc`]'s batch.
fn bars_batch(key: &SubscriptionKey, rows: &[Row]) -> Result<arrow::array::RecordBatch, String> {
    let symbol = key.symbol();
    let adjustment = key
        .adjustment
        .unwrap_or_else(|| products::basis(rows.iter().find_map(|row| row.provider)));
    let meta = read::BarsMeta {
        symbol: symbol.to_string(),
        provider: None,
        timeframe: key.timeframe,
        adjustment: Some(taji_brokerage::adjustment_word(adjustment).to_string()),
        dataset_id: None,
    };
    let mut knowable = knowables(key);
    let rows: Vec<_> = rows
        .iter()
        .map(|row| (row.bar, knowable(row.bar.time), row.closed, row.provider))
        .collect();
    read::bars_stream_batch(&meta, &rows)
}

/// Each of `key`'s bars' knowable second ([`knowable::bar`]), an intraday
/// bar's session held across the bars inside it: read per bar, a month of
/// minutes held the socket's every frame, live quotes too, for seconds.
fn knowables(key: &SubscriptionKey) -> impl FnMut(i64) -> i64 + '_ {
    let mut held: Option<(i64, i64)> = None;
    move |time| {
        // A series has no session: each bar is known at its end.
        if !key.timeframe.is_intraday() {
            return match key.symbol().class() {
                Some(class) => {
                    knowable::bar(key.timeframe, &key.symbol().key(), class, key.session, time)
                }
                None => knowable::intraday(key.timeframe, time, None),
            };
        }
        if !held.is_some_and(|(open, close)| (open..close).contains(&time)) {
            held = crate::data::session_at(key.symbol(), key.session, time);
        }
        knowable::intraday(key.timeframe, time, held)
    }
}

/// A styled read's rows: `n` the row's index from the series' first, `start_dt` the start of the bar that
/// last changed it, `back` Point & figure's one-step-back level.
pub(super) fn bricks_schema() -> arrow::datatypes::SchemaRef {
    use arrow::datatypes::{DataType, Field, Schema, TimeUnit};
    let mut fields = vec![
        Field::new("symbol", DataType::Utf8, false),
        Field::new("n", DataType::UInt64, false),
        Field::new(
            "start_dt",
            DataType::Timestamp(TimeUnit::Microsecond, Some("UTC".into())),
            false,
        ),
    ];
    for name in ["open", "high", "low", "close", "volume"] {
        fields.push(Field::new(name, read::DEC, false));
    }
    fields.push(Field::new("closed", DataType::Boolean, false));
    fields.push(Field::new("up", DataType::Boolean, false));
    fields.push(Field::new("back", read::DEC, true));
    Arc::new(Schema::new(fields))
}

/// `rows` of `symbol` as one [`bricks_schema`] batch carrying `metadata`; the reason a price does not fit.
pub(super) fn bricks_batch(
    symbol: &str,
    rows: &[Brick],
    metadata: arrow::datatypes::Metadata,
) -> Result<arrow::array::RecordBatch, String> {
    use arrow::array::{
        ArrayRef, BooleanArray, StringArray, TimestampMicrosecondArray, UInt64Array,
    };
    let column = |f: fn(&Brick) -> Option<rust_decimal::Decimal>| -> ArrayRef {
        Arc::new(read::dec_array(rows.iter().map(f)))
    };
    let columns: Vec<ArrayRef> = vec![
        Arc::new(StringArray::from(vec![symbol; rows.len()])),
        Arc::new(UInt64Array::from_iter_values(rows.iter().map(|r| r.n))),
        Arc::new(
            TimestampMicrosecondArray::from_iter_values(rows.iter().map(|r| r.time * 1_000_000))
                .with_timezone("UTC"),
        ),
        column(|r| Some(r.open)),
        column(|r| Some(r.high)),
        column(|r| Some(r.low)),
        column(|r| Some(r.close)),
        column(|r| Some(r.volume)),
        Arc::new(BooleanArray::from_iter(rows.iter().map(|r| Some(r.closed)))),
        Arc::new(BooleanArray::from_iter(rows.iter().map(|r| Some(r.up)))),
        column(|r| r.back),
    ];
    let schema = bricks_schema().as_ref().clone().with_metadata(metadata);
    arrow::array::RecordBatch::try_new(Arc::new(schema), columns)
        .map_err(|e| format!("{symbol}: a row no price column carries: {e}"))
}

/// A styled subscription's rows as one IPC stream: Heikin Ashi as [`bars_ipc`], a brick style as
/// [`bricks_batch`] with the bars' metadata.
fn styled_ipc(
    key: &SubscriptionKey,
    kind: ChartType,
    rows: &[Brick],
    provider: Option<ProviderId>,
) -> Result<Vec<u8>, String> {
    if kind == ChartType::Heikin {
        let bars: Vec<Row> = rows
            .iter()
            .map(|r| Row {
                bar: OHLCV {
                    time: r.time,
                    open: r.open,
                    high: r.high,
                    low: r.low,
                    close: r.close,
                    volume: r.volume,
                    vwap: None,
                    ..OHLCV::default()
                },
                closed: r.closed,
                provider,
            })
            .collect();
        return bars_ipc(key, &bars);
    }
    let metadata = bars_batch(key, &[])?.schema().metadata().clone();
    bricks_batch(&key.symbol().to_string(), rows, metadata).map(|batch| read::encode_ipc(&batch))
}

/// A styled subscription's drained rows through its fold: `None` the whole series (`history`), else the
/// row it replaces from, with the provider of the bar that made it.
type Styled = Vec<(Option<u64>, Vec<Brick>, Option<ProviderId>)>;

/// `history` (whole, sorted, its closed flags set) then `live` in start order through `fold`: a history
/// chunk or an out-of-order closed bar rebuilds the series, an in-order closed bar and a forming one
/// answer the rows from the first they could change.
fn styled(fold: &mut Fold, history: &[Row], live: &[Row]) -> Result<Styled, TooMany> {
    let mut out = Styled::new();
    if let Some(last) = history.last() {
        let closed: Vec<OHLCV> = history.iter().filter(|r| r.closed).map(|r| r.bar).collect();
        let mut rows = fold.absorb(&closed)?;
        if let Some(forming) = history.iter().rfind(|r| !r.closed) {
            let (n, tail) = fold.form(&forming.bar)?;
            rows.truncate(usize::try_from(n).unwrap_or(usize::MAX));
            rows.extend(tail);
        }
        out.push((None, rows, last.provider));
    }
    for row in live {
        out.push(if row.closed {
            match fold.close(&row.bar)? {
                Change::From(n, rows) => (Some(n), rows, row.provider),
                Change::All(rows) => (None, rows, row.provider),
            }
        } else {
            let (n, rows) = fold.form(&row.bar)?;
            (Some(n), rows, row.provider)
        });
    }
    Ok(out)
}

/// A stream's style words ([`ChartType::of_words`]).
fn chart_of(stream: &Stream) -> Result<Option<ChartType>, ReadError> {
    ChartType::of_words(|word| stream.style_word(word)).map_err(bad)
}

/// A bar of a subscription, whether it has closed, and the provider that served it.
#[derive(Clone, Copy)]
struct Row {
    bar: OHLCV,
    closed: bool,
    provider: Option<ProviderId>,
}

/// A history frame carries at most this many rows: 4,096 rows of a long
/// symbol and provider stay under 1 MiB, the default limit of a Python
/// `websockets` client.
const HISTORY_ROWS: usize = 4096;

/// One subscription's frames not yet sent, under the client's `id` for it.
enum Pending {
    Bars {
        id: String,
        key: SubscriptionKey,
        history: Vec<Row>,
        /// `history` opens a load afresh (an `AtomicLoad`, not a reach or a
        /// fill): its first frame says `load`, which a client replaces on.
        load: bool,
        /// Live rows by bar start: a later one for a start replaces the earlier.
        rows: BTreeMap<i64, Row>,
        status: Option<Box<Sourcing>>,
        /// A styled stream's fold, one a sink; [`drain`] folds outside the
        /// socket's lock.
        chart: Option<Arc<Mutex<Fold>>>,
    },
    /// A view's rows by row id, the latest winning.
    View {
        id: String,
        view: &'static str,
        rows: BTreeMap<String, Option<Value>>,
    },
    /// A tick product's frames by symbol, each symbol's provider and latest
    /// status, and the symbols whose source is shut, whose next row says them
    /// live.
    Ticks {
        id: String,
        product: DataProduct,
        providers: BTreeMap<Subject, ProviderId>,
        frames: BTreeMap<Subject, Vec<arrow::array::RecordBatch>>,
        statuses: Said,
        quiet: BTreeSet<Subject>,
        fold: Option<DepthFold>,
        /// A folded stream's steps and each item's open slice.
        folded: Option<(Box<Steps>, BTreeMap<Subject, taji_trading::fold::Slice>)>,
        /// The refusal that ends the stream, where a book or a column could not be folded.
        failed: Option<Reply>,
    },
    /// A chart's indicator rows by binding, each conflated from its earliest
    /// row ([`Slice::merge`]) behind a `dropped` where it was resent whole or
    /// went; and the chart's refusal.
    Indicators {
        id: String,
        held: Vec<(taji_chart_objects::ObjectId, Bound)>,
        refused: Option<String>,
    },
}

/// A tick stream's statuses by symbol: those not yet sent, each symbol's
/// newest, and its day's previous close, which every one carries, as each
/// carries the hub's down providers that would stream its product, while any is.
#[derive(Default)]
struct Said {
    due: BTreeMap<Subject, Sourcing>,
    newest: BTreeMap<Subject, Sourcing>,
    prev: BTreeMap<Subject, Option<rust_decimal::Decimal>>,
    downs: Option<(Arc<taji_trading::hub::Hub>, DataProduct)>,
}

impl Said {
    fn say(&mut self, symbol: Subject, mut status: Sourcing) {
        status.prev_close = self.prev.get(&symbol).copied().flatten();
        if let (Some((hub, product)), Some(class)) = (&self.downs, symbol.class()) {
            let down: Vec<_> = (hub.down_streaming(class, *product).iter())
                .map(down)
                .collect();
            status.down = (!down.is_empty()).then_some(down);
        }
        self.newest.insert(symbol.clone(), status.clone());
        self.due.insert(symbol, status);
    }

    /// `symbol`'s previous close, its newest status said again where it moved;
    /// whether it did.
    fn prev_closed(&mut self, symbol: &Subject, close: Option<rust_decimal::Decimal>) -> bool {
        if self.prev.get(symbol).copied().flatten() == close {
            return false;
        }
        self.prev.insert(symbol.clone(), close);
        let Some(status) = self.newest.get(symbol).cloned() else {
            return false;
        };
        self.say(symbol.clone(), status);
        true
    }
}

/// One binding's frames not yet sent: `dropped` first, then its rows.
#[derive(Default)]
struct Bound {
    dropped: bool,
    rows: Option<Slice>,
}

impl Pending {
    fn new(id: String, key: SubscriptionKey, chart: Option<ChartType>) -> Self {
        Self::Bars {
            id,
            key,
            history: Vec::new(),
            load: false,
            rows: BTreeMap::new(),
            status: None,
            chart: chart.map(|kind| Arc::new(Mutex::new(Fold::new(kind)))),
        }
    }
}

/// A socket drains its pending frames at most this often.
const FRAME: Duration = Duration::from_millis(16);

/// When a socket drains: a [`FRAME`] after its last drain, once something is
/// heard, so what is heard inside that window drains as one frame and the
/// first change after a quiet frame goes at once.
#[derive(Debug, Clone, Copy)]
struct Pace {
    /// `None` while nothing is heard since the last drain.
    due: Option<tokio::time::Instant>,
    drained: tokio::time::Instant,
}

impl Pace {
    /// A socket opened at `now`, as quiet as one last drained a frame ago.
    fn new(now: tokio::time::Instant) -> Self {
        Self {
            due: None,
            drained: now - FRAME,
        }
    }

    /// Something heard: the drain it waits for.
    fn heard(&mut self) -> tokio::time::Instant {
        *self.due.get_or_insert(self.drained + FRAME)
    }

    fn drained(&mut self, now: tokio::time::Instant) {
        self.due = None;
        self.drained = now;
    }
}

/// By the subscription's `request_id`, never the client's id, which a
/// re-`stream` reuses while the old subscription's messages may be in flight.
type Conflated = Arc<Mutex<BTreeMap<u64, Pending>>>;

pub(crate) fn status(record: &Provenance) -> Sourcing {
    Sourcing {
        provider: record.source.map(Source::word),
        liveness: liveness_word(record.liveness),
        delay_s: record.delay_s,
        last_tick_utc: record.last_tick_utc,
        session: record.session,
        adjusted: record.adjusted,
        prev_close: record.prev_close,
        error: (record.error.as_ref())
            .map(taji_trading::hub::reason)
            .map(str::to_string),
        code: record.error.as_ref().map(ReadError::code),
        gaps: record.gaps.clone(),
        segments: record.segments.clone(),
        built_from: None,
        older: record.older,
        older_error: record.older_error.clone(),
        partial: record.partial,
        draws: None,
        providers: None,
        pin: None,
        down: None,
        native: None,
    }
}

/// A bars subscription's key and the hub its status names its sources off.
pub(super) struct Sourced {
    pub key: SubscriptionKey,
    pub hub: Option<Arc<taji_trading::hub::Hub>>,
}

impl Sourced {
    /// [`status`] with `draws` (the scopes each provider that answered
    /// spends, as `link/rate_limits` names them), `providers` (the hub's
    /// candidates for the key), `down` (the hub's down providers that would serve
    /// the key's interval and session) and `pin`.
    fn status(&self, record: &Provenance) -> Sourcing {
        let hub = self.hub.as_deref();
        let class = self.key.symbol.class();
        let said = sourced(
            status(record),
            super::limits::draws(hub, &record.spent, "bars", class),
            hub.map(|hub| candidates(hub, &self.key))
                .unwrap_or_default(),
            hub.zip(class)
                .map(|(hub, class)| {
                    let g = taji_brokerage::Get {
                        timeframe: Some(self.key.timeframe),
                        session: Some(self.key.session),
                        ..taji_brokerage::Get::new(
                            DataProduct::Bars,
                            vec![self.key.symbol.clone()],
                            crate::data::now_secs(),
                        )
                    };
                    hub.down_serving(&g, class).iter().map(down).collect()
                })
                .unwrap_or_default(),
            self.key.provider,
        );
        Sourcing {
            built_from: built_from(&self.key),
            ..said
        }
    }
}

/// The finer interval `key`'s history is built from, as the store holds it; `None` where that is the interval asked.
pub(super) fn built_from(key: &SubscriptionKey) -> Option<&'static str> {
    let held = taji_brokerage::Interval::of_item(key.timeframe, &key.symbol);
    (held.timeframe() != key.timeframe).then(|| held.wire())
}

/// A bars `status` with its `draws`, `providers`, `down` and `pin`.
pub(super) fn sourced(
    status: Sourcing,
    draws: Vec<super::limits::Draw>,
    providers: Vec<ProviderCandidate>,
    down: Vec<DownProvider>,
    pin: Option<ProviderId>,
) -> Sourcing {
    Sourcing {
        draws: Some(draws),
        providers: Some(providers),
        pin: Some(pin.map(ProviderId::wire)),
        down: Some(down),
        ..status
    }
}

/// `one` as a status names it.
pub(crate) fn down(one: &taji_trading::hub::source::Down) -> DownProvider {
    DownProvider {
        provider: one.provider.wire(),
        state: one.state.wire(),
        reason: one.reason.clone(),
        reopen: one.reopen,
    }
}

/// The hub's candidates for `key`'s bars ([`candidate`]).
fn candidates(hub: &taji_trading::hub::Hub, key: &SubscriptionKey) -> Vec<ProviderCandidate> {
    let Some(class) = key.symbol.class() else {
        return Vec::new();
    };
    let now = crate::data::now_secs();
    let g = taji_brokerage::Get {
        timeframe: Some(key.timeframe),
        adjustment: key.adjustment,
        session: Some(key.session),
        from: Some(now - 86_400),
        ..taji_brokerage::Get::new(DataProduct::Bars, vec![key.symbol.clone()], now)
    };
    hub.candidates(&g, class).iter().map(candidate).collect()
}

/// `one` as a status names it: `tier` `unknown` unmeasured.
pub(super) fn candidate(one: &taji_trading::hub::source::Candidate) -> ProviderCandidate {
    ProviderCandidate {
        provider: one.provider.wire(),
        serves: one.serves,
        tier: one
            .tier
            .map_or("unknown", taji_brokerage::data_request::Access::wire),
        basis: taji_brokerage::adjustment_word(one.basis),
        reason: one.reason,
    }
}

/// Subscription `request_id`'s pipeline messages into its [`Pending`], until
/// the pipeline drops its sink, which it does while the socket holds the
/// subscription only when it died ([`unsubscribe`] aborts this first): that
/// is a failed status, never the last one standing. A bars subscription's
/// status names its sources ([`Sourced`]); each message is heard at `now`.
async fn heed(
    request_id: u64,
    mut messages: mpsc::UnboundedReceiver<DataMessage>,
    (pending, ready): (Conflated, Arc<Notify>),
    sourced: Option<Sourced>,
    now: impl Fn() -> i64,
) {
    let said = |record: &Provenance| match &sourced {
        Some(sourced) => sourced.status(record),
        None => status(record),
    };
    let mut record = Provenance::default();
    while let Some(message) = messages.recv().await {
        let noted = record.note(&message, now());
        if conflate(&pending, request_id, message, noted.then(|| said(&record))) {
            ready.notify_one();
        }
    }
    record.source = Some(Source::Failed);
    record.liveness = taji_types::LivenessState::Disconnected;
    record.error.get_or_insert_with(|| ReadError::BadAsk {
        reason: "the data pipeline stopped".into(),
    });
    if let Some(Pending::Bars { status: sub, .. }) =
        pending.lock().expect("never poisoned").get_mut(&request_id)
    {
        *sub = Some(Box::new(said(&record)));
        ready.notify_one();
    }
}

/// `message` into `request_id`'s pending frames, and `status` when the record
/// changed; whether there is anything to send.
fn conflate(
    pending: &Conflated,
    request_id: u64,
    message: DataMessage,
    status: Option<Sourcing>,
) -> bool {
    let mut pending = pending.lock().expect("never poisoned");
    match (pending.get_mut(&request_id), message) {
        (None, _) => false,
        (Some(Pending::View { rows, .. }), DataMessage::Rows { rows: fired, .. }) => {
            for row in fired {
                rows.insert(row.id, row.body);
            }
            !rows.is_empty()
        }
        (Some(Pending::View { rows, .. }), _) => !rows.is_empty(),
        (Some(Pending::Ticks { .. } | Pending::Indicators { .. }), _) => false,
        (
            Some(Pending::Bars {
                history,
                load,
                rows,
                status: held,
                ..
            }),
            message,
        ) => {
            // A load afresh supersedes whatever history and live rows are still pending.
            if matches!(message, DataMessage::AtomicLoad { .. }) {
                history.clear();
                rows.clear();
                *load = true;
            }
            match message {
                DataMessage::AtomicLoad { bars, source, .. }
                | DataMessage::DeepHistory { bars, source, .. } => {
                    let provider = source.provider();
                    history.extend(bars.into_iter().map(|bar| Row {
                        bar,
                        closed: true,
                        provider,
                    }));
                }
                // A gap's fill: history merged by bucket, never a load.
                DataMessage::HistoricalExtension { bars, .. } => {
                    history.extend(bars.into_iter().map(|bar| Row {
                        bar,
                        closed: true,
                        provider: None,
                    }));
                }
                DataMessage::BarUpdate {
                    snapshots,
                    provider,
                    ..
                } => {
                    for snapshot in snapshots {
                        rows.insert(
                            snapshot.bar.time,
                            Row {
                                bar: snapshot.bar,
                                closed: snapshot.is_closed,
                                provider: Some(provider),
                            },
                        );
                    }
                }
                _ => {}
            }
            *held = status.map(Box::new).or(held.take());
            !history.is_empty() || !rows.is_empty() || held.is_some()
        }
    }
}

/// One subscription's frames as [`drain`] takes them out of its [`Pending`]
/// under the socket's lock, encoded only once it is released: a heed or a
/// pump never waits on another subscription's encode.
enum Taken {
    /// A view's rows, or a refusal: nothing to encode.
    Framed((Market, Option<Vec<u8>>)),
    Ticks {
        id: String,
        frames: Vec<arrow::array::RecordBatch>,
        scope: Option<BookScope>,
        statuses: BTreeMap<Subject, Sourcing>,
    },
    Indicators {
        id: String,
        held: Vec<(taji_chart_objects::ObjectId, Bound)>,
    },
    Bars(BarsTaken),
}

/// A bars subscription's [`Taken`].
struct BarsTaken {
    request_id: u64,
    id: String,
    key: SubscriptionKey,
    history: Vec<Row>,
    load: bool,
    live: Vec<Row>,
    status: Option<Box<Sourcing>>,
    chart: Option<Arc<Mutex<Fold>>>,
}

/// Every subscription's pending frames, each emptied: history, then live
/// rows, then status; a view's rows as one frame. A history row is closed
/// unless its bucket still runs at `now`, as a load's tail can. A styled
/// subscription's rows go through its fold ([`styled`]): `history:true` the
/// whole series in [`HISTORY_ROWS`] frames, `from:n` the rows from `n`; past
/// its cap it is a 422 and is dropped.
fn drain(pending: &Conflated, now: i64) -> Vec<(Market, Option<Vec<u8>>)> {
    let (taken, mut dropped) = take(&mut pending.lock().expect("never poisoned"));
    let mut out = Vec::new();
    for one in taken {
        if let Some(request_id) = framed(one, now, &mut out) {
            dropped.push(request_id);
        }
    }
    if !dropped.is_empty() {
        let mut pending = pending.lock().expect("never poisoned");
        for request_id in dropped {
            pending.remove(&request_id);
        }
    }
    out
}

/// [`drain`]'s part under the lock: each subscription's pending frames taken
/// out, and the subscriptions an indicators refusal ends.
fn take(pending: &mut BTreeMap<u64, Pending>) -> (Vec<Taken>, Vec<u64>) {
    let mut taken = Vec::new();
    let mut dropped = Vec::new();
    for (request_id, sub) in pending.iter_mut() {
        match sub {
            Pending::View { id, view, rows } => {
                if !rows.is_empty() {
                    let rows = std::mem::take(rows)
                        .into_iter()
                        .map(|(id, body)| ViewRow { id, body })
                        .collect();
                    let rows = Rows {
                        view: Some(*view),
                        rows: Some(rows),
                        ..Rows::of(id)
                    };
                    taken.push(Taken::Framed((Market::Rows(rows), None)));
                }
            }
            Pending::Ticks {
                id,
                product,
                providers,
                frames,
                statuses,
                failed,
                ..
            } => {
                if let Some(why) = failed.take() {
                    taken.push(Taken::Framed((refusal(id, &why), None)));
                    dropped.push(*request_id);
                    continue;
                }
                let symbols: Vec<Subject> = (frames.iter())
                    .filter(|(_, held)| !held.is_empty())
                    .map(|(symbol, _)| symbol.clone())
                    .collect();
                let frames: Vec<_> = std::mem::take(frames).into_values().flatten().collect();
                let scope = (*product == DataProduct::Depth)
                    .then(|| {
                        super::data::agreed_scope(&symbols, |s| providers.get(s).copied(), &frames)
                    })
                    .flatten()
                    .and_then(|scope| serde_json::from_str(&scope).ok());
                taken.push(Taken::Ticks {
                    id: id.clone(),
                    frames,
                    scope,
                    statuses: std::mem::take(&mut statuses.due),
                });
            }
            Pending::Indicators { id, held, refused } => {
                if let Some(chart) = refused.take() {
                    let error = super::answers::Refusal {
                        error: super::Code::NotListed,
                        reason: format!("no chart {chart}"),
                    };
                    taken.push(Taken::Framed((self::refused(id, 404, &error), None)));
                    dropped.push(*request_id);
                    continue;
                }
                taken.push(Taken::Indicators {
                    id: id.clone(),
                    held: std::mem::take(held),
                });
            }
            Pending::Bars {
                id,
                key,
                history,
                load,
                rows,
                status,
                chart,
            } => taken.push(Taken::Bars(BarsTaken {
                request_id: *request_id,
                id: id.clone(),
                key: key.clone(),
                history: std::mem::take(history),
                load: std::mem::take(load),
                live: std::mem::take(rows).into_values().collect(),
                status: status.take(),
                chart: chart.clone(),
            })),
        }
    }
    (taken, dropped)
}

/// `taken`'s frames onto `out`, encoded; the subscription's request id where
/// its style passed its cap, which ends it.
fn framed(taken: Taken, now: i64, out: &mut Vec<(Market, Option<Vec<u8>>)>) -> Option<u64> {
    match taken {
        Taken::Framed(frame) => out.push(frame),
        Taken::Ticks {
            id,
            frames,
            scope,
            statuses,
        } => {
            if let Some(first) = frames.first() {
                match arrow::compute::concat_batches(&first.schema(), &frames) {
                    Ok(rows) => out.push((
                        Market::Rows(Rows {
                            history: Some(false),
                            scope,
                            ..Rows::of(&id)
                        }),
                        Some(read::encode_ipc(&rows)),
                    )),
                    Err(why) => log::warn!("/ws/market {id}: frames unjoined: {why}"),
                }
            }
            for (symbol, status) in statuses {
                out.push((
                    Market::Status(addressed(status, &id, symbol.to_string())),
                    None,
                ));
            }
        }
        Taken::Indicators { id, held } => {
            for (binding, bound) in held {
                let binding = binding.0.to_string();
                if bound.dropped {
                    let dropped = Dropped {
                        kind: "dropped",
                        id: id.clone(),
                        binding: binding.clone(),
                    };
                    out.push((Market::Dropped(dropped), None));
                }
                let Some(slice) = bound.rows else {
                    continue;
                };
                let len = slice.times.len();
                // An empty slice still says the binding and its outputs.
                for start in (0..len.max(1)).step_by(HISTORY_ROWS) {
                    let rows = Rows {
                        binding: Some(binding.clone()),
                        ..Rows::of(&id)
                    };
                    out.push((
                        Market::Rows(rows),
                        Some(slice.ipc(start..len.min(start + HISTORY_ROWS))),
                    ));
                }
            }
        }
        Taken::Bars(bars) => return bars_framed(bars, now, out),
    }
    None
}

/// [`framed`] of a bars subscription.
fn bars_framed(
    taken: BarsTaken,
    now: i64,
    out: &mut Vec<(Market, Option<Vec<u8>>)>,
) -> Option<u64> {
    let BarsTaken {
        request_id,
        id,
        key,
        mut history,
        load,
        live,
        mut status,
        chart,
    } = taken;
    let (id, key) = (id.as_str(), &key);
    let mut failed = None;
    // A bucket re-folded before this drain sends its last fold: the dedup keeps the first.
    history.reverse();
    history.sort_by_key(|row| row.bar.time);
    history.dedup_by_key(|row| row.bar.time);
    let mut knowable = knowables(key);
    for row in &mut history {
        row.closed = if key.timeframe.is_intraday() {
            knowable(row.bar.time) <= now
        } else {
            !crate::data::forming(key.symbol(), key.timeframe, key.session, row.bar.time, now)
        };
    }
    if let Some(fold) = &chart {
        // Only the socket's writer drains, so its fold is never contended.
        let mut fold = fold.lock().expect("never poisoned");
        // A load afresh is folded alone: the last load's bars never stay in the series.
        if load {
            *fold = Fold::new(fold.kind());
        }
        match styled(&mut fold, &history, &live) {
            Err(TooMany) => {
                let error = TooMany::refusal();
                out.push((refused(id, error.status(), &error), None));
                return Some(request_id);
            }
            Ok(changes) => {
                for (from, rows, provider) in changes {
                    let header = || match from {
                        None => Rows {
                            history: Some(true),
                            ..Rows::of(id)
                        },
                        Some(n) => Rows {
                            from: Some(n),
                            ..Rows::of(id)
                        },
                    };
                    let chunks: Vec<&[Brick]> = if from.is_none() && !rows.is_empty() {
                        rows.chunks(HISTORY_ROWS).collect()
                    } else {
                        vec![&rows]
                    };
                    for chunk in chunks {
                        match styled_ipc(key, fold.kind(), chunk, provider) {
                            Ok(arrow) => out.push((Market::Rows(header()), Some(arrow))),
                            Err(why) => failed = Some(why),
                        }
                    }
                }
            }
        }
    }
    if chart.is_none() && !history.is_empty() {
        for (at, chunk) in history.chunks(HISTORY_ROWS).enumerate() {
            // A load's first frame replaces what the client holds; its
            // next frames and a reach's merge by bucket.
            let header = Rows {
                history: Some(true),
                load: (load && at == 0).then_some(true),
                ..Rows::of(id)
            };
            match bars_ipc(key, chunk) {
                Ok(arrow) => out.push((Market::Rows(header), Some(arrow))),
                Err(why) => failed = Some(why),
            }
        }
    }
    if chart.is_none() && !live.is_empty() {
        match bars_ipc(key, &live) {
            Ok(arrow) => out.push((
                Market::Rows(Rows {
                    history: Some(false),
                    ..Rows::of(id)
                }),
                Some(arrow),
            )),
            Err(why) => failed = Some(why),
        }
    }
    if let Some(why) = failed {
        status = Some(Box::new(self::status(&Provenance {
            source: Some(Source::Failed),
            error: Some(ReadError::BadAsk { reason: why }),
            ..Provenance::default()
        })));
    }
    if let Some(status) = status {
        let status = addressed(*status, id, key.symbol().to_string());
        out.push((Market::Status(status), None));
    }
    None
}

/// `said` as subscription `id` hears it of `symbol`.
pub(super) fn addressed(said: Sourcing, id: &str, symbol: String) -> Status {
    Status {
        kind: "status",
        id: id.to_string(),
        symbol,
        said: Box::new(said),
    }
}

/// A `bad_ask` naming `why`.
fn bad(why: impl Into<String>) -> ReadError {
    ReadError::BadAsk { reason: why.into() }
}

/// A view's refusal (`views::Views::watch`): 404 an account it has no row
/// for, else a bad word.
fn view_refusal((status, why): (u16, String)) -> ReadError {
    if status == 404 {
        ReadError::NotListed {
            tried: Vec::new(),
            symbol: why.trim_start_matches("no account ").to_string(),
            reason: why,
        }
    } else {
        bad(why)
    }
}

/// A view stream's keys off `field` (`positions`' accounts, `quotes`'
/// symbols), each once; else `bad_ask`.
fn view_keys(asked: Option<&[String]>, field: &str) -> Result<Vec<String>, ReadError> {
    let mut keys: Vec<String> = Vec::new();
    let what = if field == "accounts" {
        "account handles"
    } else {
        "symbols"
    };
    let refused = || bad(format!("{field}: a non-empty list of {what}"));
    for key in asked.filter(|keys| !keys.is_empty()).ok_or_else(refused)? {
        if key.is_empty() {
            return Err(refused());
        }
        if !keys.contains(key) {
            keys.push(key.to_string());
        }
    }
    Ok(keys)
}

/// What a `stream` names as its `product`, each word.
/// Why the agent's token hears no `indicators` stream.
const AGENT_INDICATORS: &str =
    "the agent reads an indicator's rows at GET /get/indicators, not on this socket";

/// Why the agent's token reads no written plugin's `product` here: the HTTP
/// read is where its next order names it ([`crate::plugin::Registry::written`]).
fn agent_written(product: &str) -> Reply {
    Reply::refusal(
        Code::Scope,
        format!(
            "the agent reads a written plugin's rows at GET /get/{product}, not on this socket"
        ),
    )
}

/// Why the pane of plugin `pane` may not make a get of `product` on a token of
/// `scope`, which makes `reads`.
fn ungranted(
    plugins: &crate::plugin::Registry,
    (pane, scope): (&str, Scope),
    product: &str,
    reads: &[super::sums::Asked],
) -> Option<Reply> {
    let refused = |why: String| Some(Reply::refusal(Code::Scope, why));
    if scope != Scope::Page {
        return refused("a get's pane is the window's to name".into());
    }
    let Some(granted) = plugins.pane_reads(pane) else {
        return refused(format!("no seated plugin {pane} has a [ui] table"));
    };
    let mut products =
        std::iter::once(product).chain(reads.iter().map(super::sums::Asked::product));
    if let Some(other) = products.find(|read| !granted.iter().any(|granted| granted == read)) {
        return refused(format!("the pane may not read {other}"));
    }
    (reads.iter().find(|read| read.word("refresh").is_some()))
        .and_then(|read| refused(format!("the pane may not refresh {}", read.product())))
}

const STREAMS: &str = "bars, indicators, positions, quotes, depth, trades, option_flow, status, imbalance, statistics, chains or a plugin's product";

/// The core products a `stream` reads as typed frames off the hub
/// ([`tick_ask`]), as it reads a plugin's own.
const TICKS: [DataProduct; 8] = [
    DataProduct::Quotes,
    DataProduct::Depth,
    DataProduct::Trades,
    DataProduct::OptionFlow,
    DataProduct::Status,
    DataProduct::Imbalance,
    DataProduct::Statistics,
    DataProduct::Chains,
];

/// A `stream`'s `symbols` as a read's ([`taji_brokerage::parse_symbols`]),
/// each one `product` takes ([`taji_brokerage::read::takes`]).
fn stream_items(stream: &Stream, product: DataProduct) -> Result<Vec<Subject>, ReadError> {
    let items =
        taji_brokerage::parse_symbols(&view_keys(stream.symbols.as_deref(), "symbols")?.join(","))
            .map_err(bad)?;
    for item in &items {
        taji_brokerage::read::takes(product, item).map_err(bad)?;
    }
    Ok(items)
}

/// A bars `stream`'s keys, one an item's, each once, on its `provider` pin.
/// Else `bad_ask`, or [`pin_of`]'s refusal.
fn market_keys(hub: &dyn HistoryPlane, stream: &Stream) -> Result<Vec<SubscriptionKey>, ReadError> {
    if stream.product != "bars" {
        return Err(bad(format!("product: {STREAMS}")));
    }
    let symbols = stream_items(stream, DataProduct::Bars)?;
    let word = stream.timeframe.as_deref().unwrap_or_default();
    let timeframe = taji_types::Timeframe::from_word(word)
        .ok_or_else(|| bad(format!("timeframe {word}: {}", products::TIMEFRAME_WORDS)))?;
    let adjustment = match stream.adjustment.as_deref() {
        None => None,
        Some(word) => Some(taji_brokerage::adjustment_of_word(word).ok_or_else(|| {
            bad(format!(
                "adjustment {word}: one of {}",
                super::data::ADJUSTMENTS
                    .map(taji_brokerage::adjustment_word)
                    .join(" ")
            ))
        })?),
    };
    let session = stream_session(stream.session.as_deref(), DataProduct::Bars, &symbols, None)?;
    if let Some(session) = session
        && let Some(reason) = symbols.iter().find_map(|s| {
            s.class()
                .and_then(|class| products::item_session_refusal(session, s, class, timeframe))
        })
    {
        return Err(bad(reason));
    }
    let pin = pin_of(hub, stream.provider.as_deref())?;
    let mut keys: Vec<SubscriptionKey> = Vec::new();
    for symbol in symbols {
        let key = (SubscriptionKey::new(symbol, timeframe))
            .adjustment(adjustment)
            .pin(pin);
        let key = match session {
            Some(session) => key.session(session),
            None => key,
        };
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    Ok(keys)
}

/// A stream ask's `session`, a stream's and the HTTP live read's alike:
/// required where an equity's bars, quotes, prints or book are asked, else
/// `bad_ask`. Absent elsewhere is `None`, each item's default; which items'
/// bars take it is [`products::item_session_refusal`]'s. `unnamed`: what an
/// equity's bars, quotes, prints or book read where the ask names no session;
/// `None` refuses it (a client's view names its own).
pub(crate) fn stream_session(
    session: Option<&str>,
    product: DataProduct,
    symbols: &[Subject],
    unnamed: Option<EquitySession>,
) -> Result<Option<EquitySession>, ReadError> {
    let words = products::SESSION_WORDS.join(" ");
    let tape = matches!(
        product,
        DataProduct::Bars | DataProduct::Quotes | DataProduct::Trades | DataProduct::Depth
    );
    let session = match session {
        Some(word) => EquitySession::of_wire(word)
            .ok_or_else(|| bad(format!("session {word}: one of {words}")))?,
        None if tape
            && symbols
                .iter()
                .any(|s| s.class() == Some(InstrumentClass::Equity)) =>
        {
            unnamed.ok_or_else(|| bad(format!("session: required, one of {words}")))?
        }
        None => return Ok(None),
    };
    Ok(Some(session))
}

/// A tick product's `stream` as the hub's ask: its items ([`stream_items`]),
/// a plugin product's own words and a live chain's as asked, `provider` a pin
/// as a read's, `session` the hub's word unless `step` consumes it ([`Steps::consumes`]);
/// every live read admits a delayed feed. Else `bad_ask`, or `not_linked` for a pin; the hub
/// refuses a chain's word on another product, or one it cannot type.
fn tick_ask(
    hub: &dyn HistoryPlane,
    product: DataProduct,
    stream: &Stream,
    step: Option<&Steps>,
) -> Result<(StreamAsk, Policy), ReadError> {
    let symbols = stream_items(stream, product)?;
    let provider = pin_of(hub, stream.provider.as_deref())?;
    let chain = [
        ("expiry", &stream.expiry),
        ("right", &stream.right),
        ("strike_min", &stream.strike_min),
        ("strike_max", &stream.strike_max),
    ];
    let words = (product.own().map_or(&[][..], |own| own.words).iter())
        .filter_map(|word| Some((word.to_string(), stream.words.get(*word)?.clone())))
        .chain(
            chain
                .into_iter()
                .filter_map(|(word, said)| Some((word.to_string(), said.clone()?))),
        )
        .collect();
    let session = stream
        .session
        .as_deref()
        .filter(|_| !step.is_some_and(|s| s.consumes("session")));
    let ask = StreamAsk {
        product,
        session: stream_session(session, product, &symbols, None)?,
        symbols,
        timeframe: None,
        since_utc: None,
        words,
    };
    let policy = Policy {
        provider,
        lagged: true,
        ..Policy::default()
    };
    Ok((ask, policy))
}

/// A `stream`'s `ticks` and `levels` as the fold each depth frame takes, `None` where neither is
/// named. Else `bad_ask`, also for either on another product.
fn stream_fold(product: DataProduct, stream: &Stream) -> Result<Option<DepthFold>, ReadError> {
    let raw = |n: Option<i64>| n.map(|n| n.to_string());
    let (ticks, levels) = (raw(stream.ticks), raw(stream.levels));
    if product != DataProduct::Depth {
        let word = [("ticks", &ticks), ("levels", &levels)]
            .into_iter()
            .find_map(|(word, said)| said.as_ref().map(|_| word));
        return word.map_or(Ok(None), |word| {
            Err(bad(format!("{word}: only a depth stream takes it")))
        });
    }
    DepthFold::of(ticks.as_deref(), levels.as_deref()).map_err(bad)
}

/// An ask's `provider` pin, as a read's: a provider word or an account
/// handle [`super::data::pin`] takes; `null` or absent none. Else `bad_ask`,
/// or its refusal.
pub(super) fn pin_of(
    hub: &dyn HistoryPlane,
    word: Option<&str>,
) -> Result<Option<ProviderId>, ReadError> {
    let Some(word) = word else {
        return Ok(None);
    };
    let pin = taji_trading::hub::provider_of_word(&taji_persist::state_dir(), word)
        .ok_or_else(|| bad(format!("provider {word}: a provider or an account handle")))?;
    super::data::pin(hub, pin)?;
    Ok(Some(pin))
}

/// Apart from the pipeline's request ids (from 0) and the views' (from 1 << 63).
static NEXT_TICKS: AtomicU64 = AtomicU64::new(1 << 62);

/// A live status off `provider`, as a bar stream's on its first bar; a
/// spread's says whether `provider` streams it as one instrument (`native`).
pub(super) fn live_status(
    provider: ProviderId,
    delay_s: Option<i64>,
    native: Option<bool>,
) -> Sourcing {
    let said = status(&Provenance {
        source: Some(Source::Provider(provider)),
        liveness: if delay_s.is_some() {
            taji_types::LivenessState::Delayed
        } else {
            taji_types::LivenessState::Live
        },
        delay_s,
        ..Provenance::default()
    });
    Sourcing { native, ..said }
}

/// A symbol's [`Feed::delay_of`] and [`Feed::native`].
type SymbolOf<'a> = dyn Fn(&Subject) -> (Option<i64>, Option<bool>) + 'a;

/// `update` into tick stream `request_id`'s [`Pending`]: a frame (a book's
/// replacing its symbol's held one, any other past [`TICK_DEPTH`] dropping
/// the symbol's oldest; a folded stream's, the slices it closed then the open
/// one, but a `marks` stream's closed alone), a status when a symbol's provider
/// changes, its upstream lapses or is shut (then live again on its next row; a
/// folded stream's open slice stays open, as the read's does) or it is refused, or a lag's count; whether there
/// is anything to send. `of` is the feed's [`SymbolOf`].
fn tick(
    pending: &Conflated,
    request_id: u64,
    update: Update,
    spelled: &Spelled,
    of: &SymbolOf<'_>,
) -> bool {
    let mut pending = pending.lock().expect("never poisoned");
    let Some(Pending::Ticks {
        product,
        providers,
        frames,
        statuses,
        quiet,
        fold,
        folded,
        failed,
        ..
    }) = pending.get_mut(&request_id)
    else {
        return false;
    };
    let disconnected = |provider, reason| {
        status(&Provenance {
            source: Some(Source::Provider(provider)),
            liveness: taji_types::LivenessState::Disconnected,
            error: Some(ReadError::Vendor {
                tried: Vec::new(),
                provider,
                reason,
            }),
            ..Provenance::default()
        })
    };
    let (symbol, provider, batch) = match update {
        Update::Batch {
            symbol,
            provider,
            batch,
            ..
        } => (symbol, provider, batch),
        Update::Trade(trade) => {
            let Some(item) = spelled.get(&trade.symbol) else {
                return false;
            };
            (
                item.clone(),
                trade.provider,
                read::trades_batch(std::slice::from_ref(&trade)),
            )
        }
        Update::Lapsed { symbol, reason, .. } => {
            let provider = providers
                .get(&symbol)
                .or_else(|| providers.values().next())
                .copied()
                .expect("a symbol was asked");
            statuses.say(symbol, disconnected(provider, reason));
            return true;
        }
        Update::Shut {
            symbol,
            provider,
            reason,
            ..
        } => {
            statuses.say(symbol.clone(), disconnected(provider, reason));
            quiet.insert(symbol);
            return true;
        }
        Update::Refused(missing) => {
            let refused = status(&Provenance {
                source: Some(Source::Failed),
                error: Some(missing.error),
                ..Provenance::default()
            });
            statuses.say(missing.symbol, refused);
            return true;
        }
        _ => return false,
    };
    let resumed = quiet.remove(&symbol);
    let (delay_s, native) = of(&symbol);
    if providers.insert(symbol.clone(), provider) != Some(provider) || resumed {
        statuses.say(symbol.clone(), live_status(provider, delay_s, native));
    }
    // A delayed row says how late, as its status does.
    let batch = read::with_delay(batch, delay_s);
    if let Some((steps, slices)) = folded {
        let slice = (slices.entry(symbol.clone()))
            .or_insert_with(|| taji_trading::fold::Slice::new(steps.of(&symbol)));
        match super::data::take_folded(slice, product.wire(), steps.span_ms(), &batch) {
            Ok(closed) => {
                let held = frames.entry(symbol).or_default();
                held.extend(closed);
                held.extend(slice.open());
            }
            Err(refusal) => *failed = Some(refusal),
        }
        return true;
    }
    let batch = match fold {
        Some(fold) => match fold.books(std::slice::from_ref(&symbol), &batch) {
            Ok(folded) => folded,
            Err(refusal) => {
                log::error!(
                    "/ws/market {symbol}: depth unfolded: {}",
                    String::from_utf8_lossy(&refusal.body)
                );
                *failed = Some(refusal);
                return true;
            }
        },
        None => batch,
    };
    let held = frames.entry(symbol).or_default();
    if conflates(*product) {
        held.clear();
    } else if held.len() == TICK_DEPTH {
        held.remove(0);
    }
    held.push(batch);
    true
}

/// Tick stream `request_id`'s feed into its [`Pending`] until every upstream
/// ended; [`unsubscribe`] aborts it, which drops the feed and so the hold. A
/// `quotes` tick is its symbol's [`Quoted`] row with its day figures off
/// `plane`, one [`read::quotes_schema`] frame; a quotes stream's held ticks are
/// folded first and only then is the writer woken. Every status carries its
/// symbol's day's previous close ([`Days::day`], `get/quotes`' `prev_close`),
/// said again where it moved: a quotes row's own, any other product's read beside its ticks
/// ([`prev_closes`]), never holding one back. What else arrived goes with
/// each update ([`Feed::drain`]): a burst is one wait on the feed's holds,
/// not one an update. A folded stream's feed waits for its [`seed`], a row of a
/// slice before an item's open one frames that slice final ([`late`], but for a
/// `marks` stream), and its end frames each open slice final ([`ended`]); a
/// `marks` stream's slices are also framed once their end has passed, looked for
/// each second.
async fn pump(
    request_id: u64,
    (product, items, spelled, seeded): (DataProduct, Vec<Subject>, Spelled, Option<Seed>),
    (mut feed, plane): (Feed, Arc<dyn HistoryPlane>),
    pending: Conflated,
    ready: Arc<Notify>,
) {
    if product != DataProduct::Quotes {
        let tape = async {
            if let Some(asked) = &seeded {
                seed(request_id, asked, plane.clone(), &pending).await;
                ready.notify_one();
            }
            let sums = seeded
                .as_ref()
                .is_some_and(|(steps, ..)| steps.fold == taji_trading::fold::Fold::Sum);
            let mut sweep = tokio::time::interval(std::time::Duration::from_secs(1));
            loop {
                let update = tokio::select! {
                    update = feed.recv() => match update {
                        Some(update) => update,
                        None => break,
                    },
                    _ = sweep.tick(), if sums => {
                        if ended(&pending, request_id) {
                            ready.notify_one();
                        }
                        continue;
                    }
                };
                let mut moved = false;
                for update in std::iter::once(update).chain(feed.drain()) {
                    if let Some(asked) = &seeded {
                        late(request_id, &update, asked, plane.clone(), &pending).await;
                    }
                    moved |= tick(&pending, request_id, update, &spelled, &|s| {
                        (feed.delay_of(s), feed.native(s))
                    });
                }
                if moved {
                    ready.notify_one();
                }
            }
            if ended(&pending, request_id) {
                ready.notify_one();
            }
        };
        tokio::select! {
            () = tape => {}
            () = prev_closes(&items, &*plane, (&pending, request_id), &ready) => {}
        }
        return;
    }
    let (mut quoted, mut days) = (Quoted::default(), Days::default());
    let provider = feed.provider();
    let row_prev = |update: &Update| match update {
        Update::Batch { symbol, batch, .. } => {
            let close = read::QuoteRow::of(batch, 0).and_then(|row| row.prev_close);
            said(&pending, request_id, symbol, close)
        }
        _ => false,
    };
    let mut held = false;
    for update in feed.drain() {
        let update = quote_of(
            update,
            &spelled,
            (&mut quoted, &mut days),
            &*plane,
            provider,
        )
        .await;
        held |= row_prev(&update);
        held |= tick(&pending, request_id, update, &spelled, &|s| {
            (feed.delay_of(s), feed.native(s))
        });
    }
    if held {
        ready.notify_one();
    }
    while let Some(update) = feed.recv().await {
        let mut moved = false;
        for update in std::iter::once(update).chain(feed.drain()) {
            let update = quote_of(
                update,
                &spelled,
                (&mut quoted, &mut days),
                &*plane,
                provider,
            )
            .await;
            moved |= row_prev(&update);
            moved |= tick(&pending, request_id, update, &spelled, &|s| {
                (feed.delay_of(s), feed.native(s))
            });
        }
        if moved {
            ready.notify_one();
        }
    }
}

/// A folded stream's steps and its store read: its items, words and pin, and the policy.
type Seed = (Steps, taji_brokerage::Get, Policy);

/// Folded stream `request_id`'s open slices seeded off the store once its hold is attached: per
/// item, a slice opened at the start of the clock's slice taking its rows from there to now
/// ([`super::data::take_stored`], off the loop), then its open column framed; an item whose
/// grid counts the clock in no slice (its bars' session closed) is seeded with none. A refused
/// read ends the stream.
async fn seed(
    request_id: u64,
    (steps, g, policy): &Seed,
    plane: Arc<dyn HistoryPlane>,
    pending: &Conflated,
) {
    let (steps, g, policy) = (steps.clone(), g.clone(), *policy);
    let every = steps.span_ms();
    let seeded = off_loop(move || {
        let now = taji_types::clock::now();
        (g.symbols.iter())
            .map(|item| {
                let step = steps.of(item);
                let start = step.grid.start(now.as_millisecond());
                let mut slice = taji_trading::fold::Slice::new(step);
                let Some(start) = start else {
                    return Ok((item.clone(), slice));
                };
                slice.open_from(start);
                let one = taji_brokerage::Get {
                    symbols: vec![item.clone()],
                    ..g.clone()
                };
                let span = (start.div_euclid(1000), now.as_second() + 1);
                super::data::take_stored(
                    (&mut slice, every),
                    &one,
                    span,
                    (&policy, &*plane, now.as_second()),
                )?;
                Ok((item.clone(), slice))
            })
            .collect::<Result<Vec<_>, Reply>>()
    })
    .await
    .flatten();
    let mut pending = pending.lock().expect("never poisoned");
    let Some(Pending::Ticks {
        frames,
        folded: Some((_, slices)),
        failed,
        ..
    }) = pending.get_mut(&request_id)
    else {
        return;
    };
    match seeded {
        Ok(seeded) => {
            for (item, slice) in seeded {
                frames.entry(item.clone()).or_default().extend(slice.open());
                slices.insert(item, slice);
            }
        }
        Err(refusal) => *failed = Some(refusal),
    }
}

/// The UTC seconds `grid`'s slice opening at `start` ms spans, its end's part-second whole.
fn slice_seconds(grid: &taji_trading::fold::Grid, start: i64) -> (i64, i64) {
    (
        start.div_euclid(1000),
        (grid.end(start) + 999).div_euclid(1000),
    )
}

/// Folded stream `request_id`'s slices before its item's open one that `update`'s rows hold,
/// each framed final off the store ([`super::data::take_stored`], off the loop): a pushed row is
/// stored before it is framed, so each equals the read's. A refused read ends the stream. A
/// `marks` slice is served once, closed: a row after that is the next read's.
async fn late(
    request_id: u64,
    update: &Update,
    (steps, g, policy): &Seed,
    plane: Arc<dyn HistoryPlane>,
    pending: &Conflated,
) {
    let Update::Batch { symbol, batch, .. } = update else {
        return;
    };
    if steps.fold == taji_trading::fold::Fold::Sum {
        return;
    }
    let starts = {
        let pending = pending.lock().expect("never poisoned");
        let Some(Pending::Ticks {
            folded: Some((_, slices)),
            ..
        }) = pending.get(&request_id)
        else {
            return;
        };
        // A row the fold cannot read is refused by the take that follows.
        match slices.get(symbol).map(|slice| slice.late(batch)) {
            Some(Ok(starts)) if !starts.is_empty() => starts,
            _ => return,
        }
    };
    let (step, policy) = (steps.of(symbol), *policy);
    let every = step.grid.span_ms();
    let g = taji_brokerage::Get {
        symbols: vec![symbol.clone()],
        ..g.clone()
    };
    let framed = off_loop(move || {
        let now = taji_types::clock::now().as_second();
        (starts.into_iter())
            .map(|start| {
                let span = slice_seconds(&step.grid, start);
                let mut slice = taji_trading::fold::Slice::new(step.clone());
                slice.open_from(start);
                let (closed, _) = super::data::take_stored(
                    (&mut slice, every),
                    &g,
                    span,
                    (&policy, &*plane, now),
                )?;
                Ok(closed
                    .first()
                    .map(|c| c.slice(0, 1))
                    .or_else(|| slice.close()))
            })
            .collect::<Result<Vec<_>, Reply>>()
    })
    .await
    .flatten();
    let mut pending = pending.lock().expect("never poisoned");
    let Some(Pending::Ticks { frames, failed, .. }) = pending.get_mut(&request_id) else {
        return;
    };
    match framed {
        Ok(framed) => {
            (frames.entry(symbol.clone()).or_default()).extend(framed.into_iter().flatten())
        }
        Err(refusal) => *failed = Some(refusal),
    }
}

/// Folded stream `request_id`'s open slices framed final, its feed ended; whether there were
/// any. A `marks` slice is framed only once its end has passed, as the read's is: before that
/// it is partial, and served closed or not at all.
fn ended(pending: &Conflated, request_id: u64) -> bool {
    let mut pending = pending.lock().expect("never poisoned");
    let Some(Pending::Ticks {
        frames,
        folded: Some((steps, slices)),
        ..
    }) = pending.get_mut(&request_id)
    else {
        return false;
    };
    let now = taji_types::clock::now().as_millisecond();
    let mut any = false;
    for (item, slice) in slices {
        let partial =
            steps.fold == taji_trading::fold::Fold::Sum && slice.end().is_none_or(|end| end > now);
        if partial {
            continue;
        }
        if let Some(column) = slice.close() {
            frames.entry(item.clone()).or_default().push(column);
            any = true;
        }
    }
    any
}

/// Each of `items`' day's previous close into tick stream `request_id`'s
/// statuses, each said as its read lands: at the open, then again once its
/// day is due ([`Days::due`]), looked for at least every minute, as tokio's
/// clock stops while the Mac sleeps.
async fn prev_closes(
    items: &[Subject],
    plane: &dyn HistoryPlane,
    (pending, request_id): (&Conflated, u64),
    ready: &Notify,
) {
    let mut days = Days::default();
    loop {
        for item in items {
            let close = (days.day(item, plane, taji_types::clock::now()).await)
                .and_then(|day| day.prev_close);
            if said(pending, request_id, item, close) {
                ready.notify_one();
            }
        }
        let now = taji_types::clock::now().as_second();
        let wait = days.due().map_or(60, |at| (at - now).clamp(1, 60));
        tokio::time::sleep(std::time::Duration::from_secs(wait.unsigned_abs())).await;
    }
}

/// `item`'s previous close `close` into tick stream `request_id`'s statuses;
/// whether it moved.
fn said(
    pending: &Conflated,
    request_id: u64,
    item: &Subject,
    close: Option<rust_decimal::Decimal>,
) -> bool {
    match pending.lock().expect("never poisoned").get_mut(&request_id) {
        Some(Pending::Ticks { statuses, .. }) => statuses.prev_closed(item, close),
        _ => false,
    }
}

/// A tick stream's asked items by their spellings as the hub's sources stamp
/// a tick ([`Subject::key`]), never a kind read off it: spelled once a stream,
/// each tick's item one lookup.
type Spelled = HashMap<String, Subject>;

fn spelled(items: &[Subject]) -> Spelled {
    items
        .iter()
        .map(|item| (item.key(), item.clone()))
        .collect()
}

/// `update` as its symbol's quotes row with its day figures, or itself for an
/// update no tick (a lapse, a refusal).
async fn quote_of(
    update: Update,
    spelled: &Spelled,
    (quoted, days): (&mut Quoted, &mut Days),
    plane: &dyn HistoryPlane,
    provider: ProviderId,
) -> Update {
    let Some(mut row) = quoted.fold(&update) else {
        return update;
    };
    let Some(item) = spelled.get(&row.symbol) else {
        return update;
    };
    days.figure(&mut row, item, plane, taji_types::clock::now())
        .await;
    Update::Batch {
        product: DataProduct::Quotes,
        symbol: item.clone(),
        provider: row.provider.unwrap_or(provider),
        batch: read::quotes_batch(&[row]),
    }
}

/// A `get` of a pair a snapshot recorded, as `get/bars` words it, answered
/// off the recording: a span (with `at` and no `to`, ending at `at`) or the
/// newest `limit` before `to`, no bar closing after `at`, as a read's page with
/// no cursor. A word the recording cannot honour is a 400 naming it. `None`
/// for a subscription the recording does not hold.
fn recorded(pipeline: &Subscriber, id: &str, query: &str) -> Option<(Market, Option<Vec<u8>>)> {
    let words = super::data::Words::new(query);
    let timeframe = taji_types::Timeframe::from_word(words.field("timeframe")?)?;
    let symbols = taji_brokerage::parse_symbols(words.field("symbols")?).ok()?;
    let [symbol] = symbols.as_slice() else {
        return None;
    };
    // The pane's own key: `adjustment` and `session` select among a pair's
    // recordings as a `stream`'s do; one not recorded is the wire's get.
    let adjustment = match words.field("adjustment") {
        None => None,
        Some(word) => Some(taji_brokerage::adjustment_of_word(word)?),
    };
    let mut key = SubscriptionKey::new(symbol.clone(), timeframe).adjustment(adjustment);
    if let Some(word) = words.field("session") {
        key = key.session(EquitySession::of_wire(word)?);
    }
    let recording = pipeline.recording(&key)?;
    let refused = |reply: Reply| Some((refusal(id, &reply), None));
    let bad = |why: String| refused(super::data::bad_ask(why));
    if words.field(super::sums::CALC).is_some() {
        return bad("calc: a snapshot's recording is its pane's bars alone".into());
    }
    let at = match words.seconds("at") {
        Ok(at) => at,
        Err(reply) => return refused(reply),
    };
    let now = taji_types::clock::now().as_second();
    let (asked, policy) = match super::data::parse_list(
        DataProduct::Bars,
        query,
        at.filter(|_| words.field("to").is_none()).unwrap_or(now),
        &taji_persist::state_dir(),
    ) {
        Ok(parsed) => parsed,
        Err(reply) => return refused(reply),
    };
    if let Some((word, value)) = asked.words.iter().next() {
        return bad(format!(
            "{word} {value}: a snapshot's recording is its pane's bars alone"
        ));
    }
    if let Some(provider) = policy.provider {
        return bad(format!(
            "provider {}: a snapshot reads its recording",
            provider.wire()
        ));
    }
    if policy.refresh {
        return bad("refresh: a snapshot fetches nothing".into());
    }
    let limit = asked.limit.unwrap_or(usize::MAX);
    let closed = |bar: &&OHLCV| at.is_none_or(|at| bar.time + timeframe.seconds() <= at);
    let rows: Vec<&OHLCV> = match asked.from {
        Some(from_utc) => {
            let to = asked.to;
            if let Some(at) = at.filter(|at| to > taji_brokerage::read::open_end(*at)) {
                return bad(format!("at {at}: to {to} is past it"));
            }
            let rows: Vec<_> = recording
                .iter()
                .filter(|bar| (from_utc..to).contains(&bar.time))
                .filter(closed)
                .collect();
            if rows.len() > limit {
                return bad(format!("limit {limit}: the span holds {} bars", rows.len()));
            }
            rows
        }
        None => {
            if at.is_some() {
                return bad("get/bars with at needs a from".into());
            }
            let to = words.field("to").is_some().then_some(asked.to);
            let rows: Vec<_> = recording
                .iter()
                .filter(|bar| to.is_none_or(|to| bar.time < to))
                .collect();
            rows[rows.len().saturating_sub(limit)..].to_vec()
        }
    };
    let rows: Vec<_> = rows
        .into_iter()
        .map(|bar| Row {
            bar: *bar,
            closed: true,
            provider: None,
        })
        .collect();
    match bars_ipc(&key, &rows) {
        Ok(arrow) => Some((
            Market::Rows(Rows {
                cursor: Some(None),
                ..Rows::of(id)
            }),
            Some(arrow),
        )),
        Err(why) => bad(why),
    }
}

/// `GET /get/<word>?<query>` as `token`, of `scope`, asks it, through the wire's own answer, settled.
pub(crate) async fn get_reply(
    word: &str,
    query: &str,
    (token, scope): (&str, Scope),
    answer: &Arc<dyn Fn(Request) -> Reply + Send + Sync>,
) -> Reply {
    let request = asked(
        format!("/get/{word}?{query}"),
        Some(token.to_string()),
        scope,
    );
    let answer = answer.clone();
    off_loop(move || answer(request).settled())
        .await
        .unwrap_or_else(|refused| refused)
}

/// `work`'s answer, on a plain thread, NOT `spawn_blocking`: the runtime's drop at `ui/quit`
/// waits for every blocking task, so a vendor page still in flight would hold the process, and
/// the wire's port, open for the drop's whole bound. 503 where it answered nothing.
async fn off_loop<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Reply> {
    let (sent, answered) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let _ = sent.send(work());
    });
    answered
        .await
        .map_err(|_| Reply::refusal(Code::NoAnswer, "the work answered nothing"))
}

/// A process plugin's asks once `wire` holds the wire: a `get` answered by
/// [`get_reply`] as the local scope once every store write queued before it
/// has landed, a `stream` on the wire's hub ([`super::plugin_feed`]), a
/// `scan` its hub's history ([`scan`]), a `held` its hub's store
/// ([`held`]), a `buy` `POST /fetch` on its call's desk ([`buy`]); before
/// then, `503 starting`. A `document` reads `desks` ([`documented`]), the
/// wire served or not. `desks` is the desks root the kernel booted with,
/// `None` on a snapshot or stateless boot, where a `document` and a `buy` are
/// `404 desk` and its hello says no records are kept. Its hello lists
/// `listed`, the kernel's desk list ([`crate::plugin::Registry::listed`]).
/// Every order ask is `403 orders` here; the kernel's process plugins'
/// are its lanes' ([`crate::strategies::lane::Lanes::asks`]).
pub(crate) fn process_asks(
    wire: Wired,
    desks: Option<std::path::PathBuf>,
    listed: taji_host::Desks,
) -> taji_host::Asks {
    let stream = super::plugin_feed::stream(wire.clone());
    let scan = scan(wire.clone());
    let held = held(wire.clone());
    let buy = buy(wire.clone(), desks.clone());
    let get: taji_host::Get = Arc::new(move |word, query| {
        let wire = wire.clone();
        Box::pin(async move {
            let reply = match wire.get() {
                Some((token, answer, plane)) => {
                    let hub = plane.hub();
                    let landed = off_loop(move || hub.map_or(Ok(()), |hub| hub.settled()))
                        .await
                        .and_then(|settled| {
                            settled.map_err(|why| Reply::refusal(Code::Store, why))
                        });
                    match landed {
                        Ok(()) => super::plugin_feed::sampled_get(
                            &word,
                            get_reply(&word, &query, (token, Scope::Local), answer).await,
                        ),
                        Err(refused) => refused,
                    }
                }
                None => Reply::refusal(Code::NotReady, "Taji's wire is not answering reads yet"),
            };
            (reply.status, reply.content_type.to_string(), reply.body)
        })
    });
    taji_host::Asks {
        get,
        stream,
        scan,
        held,
        buy,
        records: desks.is_some(),
        document: document(desks),
        desks: listed,
        orders: Arc::new(|_, _, _| Box::pin(async { Err(no_strategy()) })),
        order_feeds: Arc::new(|_, _, _| Err(no_strategy())),
    }
}

/// An order ask where no lane answers it.
fn no_strategy() -> Refusal {
    Refusal::new(403, "orders", "this Taji runs no strategy yet")
}

/// A desk document a process plugin reads at most.
const DOCUMENT_BYTES: u64 = 1 << 20;

/// A process's `document`: [`documented`] under `desks`, off the loop.
fn document(desks: Option<std::path::PathBuf>) -> taji_host::Get {
    Arc::new(move |desk, name| {
        let desks = desks.clone();
        Box::pin(async move {
            let reply = off_loop(move || documented(desks.as_deref(), &desk, &name))
                .await
                .unwrap_or_else(|refused| refused);
            (reply.status, reply.content_type.to_string(), reply.body)
        })
    })
}

/// The document `name` of Desk `desk` under `desks`, as
/// [`crate::desks_dir::document`] reads it, 1 MiB at most: `{name, sha256,
/// bytes_b64}`. `404 desk` for a Desk with no directory there, `404
/// not_found` for a name it does not list or a file that cannot be read,
/// `413 too_large` for one past [`DOCUMENT_BYTES`].
pub(crate) fn documented(desks: Option<&std::path::Path>, desk: &str, name: &str) -> Reply {
    let dir = match crate::desks_dir::path_of(desks, desk) {
        Ok(dir) => dir,
        Err(reason) => return Reply::refusal(Code::Desk, reason),
    };
    match crate::desks_dir::document(&dir, name, Some(DOCUMENT_BYTES)) {
        None => Reply::refusal(
            Code::NotFound,
            format!("desk {desk} has no document {name}"),
        ),
        Some((_, _, None)) => Reply::refusal(
            Code::TooLarge,
            format!("the document {name} is past 1 MiB; a plugin reads 1 MiB at most"),
        ),
        Some((_, _, Some(body))) => Reply::of(
            200,
            &json!({
                "name": name,
                "sha256": crate::install::sha256(&body),
                "bytes_b64": base64::engine::general_purpose::STANDARD.encode(&body),
            }),
        ),
    }
}

/// A process's `buy`, the host having found its call open on a desk:
/// [`bought`] on the kernel's store, `desks` and state, off the loop. Before
/// the wire is served, `503 not_ready`.
fn buy(wire: Wired, desks: Option<std::path::PathBuf>) -> taji_host::Buy {
    Arc::new(move |ask| {
        let (wire, desks) = (wire.clone(), desks.clone());
        Box::pin(async move {
            let reply = match wire.get() {
                Some((_, _, plane)) => {
                    let plane = plane.clone();
                    off_loop(move || {
                        bought(
                            &ask,
                            &taji_trading::hub::store::Store::open(),
                            desks.as_deref(),
                            &taji_persist::state_dir(),
                            taji_types::clock::now().as_second(),
                            plane.as_ref(),
                        )
                    })
                    .await
                    .unwrap_or_else(|refused| refused)
                }
                None => Reply::refusal(Code::NotReady, "Taji's wire is not answering buys yet"),
            };
            (reply.status, reply.content_type.to_string(), reply.body)
        })
    })
}

/// `ask` as `POST /fetch` runs it (`fetch_with`): its words on its call's
/// desk, held to the device's budget under `state` and to its plugin's
/// (`plugin::budget`), each pull naming the plugin and that desk; answered
/// once every store write queued before the answer has landed, so a `scan`
/// after it reads what it bought.
pub(crate) fn bought(
    ask: &taji_host::BuyAsk,
    store: &taji_trading::hub::store::Store,
    desks: Option<&std::path::Path>,
    state: &std::path::Path,
    now: i64,
    plane: &dyn HistoryPlane,
) -> Reply {
    let buyer = taji_trading::hub::store::Buyer {
        plugin: ask.plugin.clone(),
        ceiling: crate::plugin::budget::ceiling(state, &ask.plugin),
        desk: ask.desk.clone(),
    };
    let mut body = ask.query.clone();
    body.insert("desk_id".into(), ask.desk.clone().into());
    body.insert("product".into(), ask.product.clone().into());
    body.insert("dry_run".into(), ask.dry_run.into());
    let body = Value::Object(body).to_string();
    let reply = super::data::fetch_with(
        body.as_bytes(),
        store,
        desks,
        state,
        now,
        plane,
        Some(&buyer),
    );
    match store.settled() {
        Ok(()) => reply,
        Err(why) => Reply::refusal(Code::Store, why),
    }
}

/// A process's `held`, `{product, symbols?}`, read once every store write
/// queued before it has landed: `{rows}`, for `bars` and `chains` each entry
/// `GET /held` lists, for `series` each registration, every row with the
/// `dataset` the store holds it as. Before the wire is served,
/// `503 not_ready`.
fn held(wire: Wired) -> taji_host::Held {
    Arc::new(move |body| {
        let wire = wire.clone();
        Box::pin(async move {
            let (product, symbols) = held_ask(&body)?;
            let not_ready = || Reply::refusal(Code::NotReady, "Taji's store is not read yet");
            let hub = (wire.get())
                .and_then(|(_, _, plane)| plane.hub())
                .ok_or_else(|| refusal_of(&not_ready()))?;
            let rows = off_loop(move || {
                hub.settled()?;
                held_rows(&hub, product, &symbols)
            })
            .await
            .and_then(|rows| rows.map_err(|why| Reply::refusal(Code::Store, why)))
            .map_err(|r| refusal_of(&r))?;
            Ok(json!({ "rows": rows }))
        })
    })
}

/// A `held` body as its product, `bars`, `chains` or `series`, and its
/// symbols, each an item as a read's (a `series` one `series:<name>`, or
/// `series:<name>@<N>` for one version), none for every one held.
fn held_ask(body: &Value) -> Result<(DataProduct, Vec<Subject>), Refusal> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Holding {
        product: String,
        #[serde(default)]
        symbols: Vec<String>,
    }
    let bad = |why: String| Refusal::new(400, "bad_ask", why);
    let asked = Holding::deserialize(body)
        .map_err(|e| bad(format!("a held is {{product, symbols?}}: {e}")))?;
    let product = super::data::asked_product(&asked.product)
        .filter(|p| {
            matches!(
                p,
                DataProduct::Bars | DataProduct::Chains | DataProduct::Series
            )
        })
        .ok_or_else(|| bad(format!("product {}: bars, chains or series", asked.product)))?;
    let symbols = (asked.symbols.iter())
        .map(|symbol| read::parse_item(symbol).map_err(bad))
        .collect::<Result<Vec<_>, _>>()?;
    let series = |symbol: &Subject| matches!(symbol, Subject::Series { .. });
    if let Some(symbol) = (symbols.iter()).find(|s| series(s) != (product == DataProduct::Series)) {
        return Err(bad(format!("{symbol}: not an item of {}", asked.product)));
    }
    Ok((product, symbols))
}

/// What `hub`'s store holds of `product` over `symbols` (every one where
/// none), each row named by the dataset the store holds it as, which a history
/// read stamps its part with ([`taji_trading::hub::history`]). No row names
/// that dataset's version: nothing promises one version one set of rows yet.
fn held_rows(
    hub: &taji_trading::hub::Hub,
    product: DataProduct,
    symbols: &[Subject],
) -> Result<Vec<Value>, String> {
    let named = |mut row: Value, dataset: String| {
        row["dataset"] = dataset.into();
        row
    };
    if product == DataProduct::Series {
        return Ok((held_series(hub.store_root(), symbols).into_iter())
            .map(|(row, dataset)| named(row, dataset))
            .collect());
    }
    (hub.held_datasets(Some(product), symbols).into_iter())
        .map(|(held, dataset)| {
            let row = serde_json::to_value(&held).map_err(|e| e.to_string())?;
            Ok(named(row, dataset))
        })
        .collect()
}

/// Each registration under `root` a `series` read serves (a `file` is
/// none), of the names `symbols` ask (every one where none), as `GET /held`
/// would list it: its span `[from, to)` through its last row, and its id.
fn held_series(root: &std::path::Path, symbols: &[Subject]) -> Vec<(Value, String)> {
    use taji_trading::hub::store::{self, Kind};
    let asked = |name: &str, version: u32| {
        symbols.is_empty()
            || symbols.iter().any(|symbol| {
                let Subject::Series { id } = symbol else {
                    return false;
                };
                store::series_spec(id).is_some_and(|(named, pinned)| {
                    named == name && pinned.is_none_or(|pinned| pinned == version)
                })
            })
    };
    (store::list_product(root, "series").into_iter())
        .filter_map(|p| {
            let custom = p.custom().filter(|c| c.kind != Kind::File)?;
            if !asked(&custom.name, custom.version) {
                return None;
            }
            let spans: Vec<Value> = (custom.from_utc.zip(custom.to_utc).into_iter())
                .map(|(from, to)| json!({ "from": from, "to": to + 1, "session": null }))
                .collect();
            let row = json!({
                "product": "series",
                "provider": null,
                "symbol": format!("series:{}@{}", custom.name, custom.version),
                "timeframe": null,
                "adjustment": null,
                "spans": spans,
                "rows": p.rows,
            });
            Some((row, p.id))
        })
        .collect()
}

/// A process's `scan`: [`Hub::history`](taji_trading::hub::Hub::history) of the ask its body names, read once
/// every store write queued before it has landed, its pages handed on one at
/// a time; the read ends at the first refusal that is not a missing symbol.
/// A first page the read refuses as the ask's (`400 bad_ask`: a product but
/// bars, chains, series and news, news not pinned, a `limit` out of range) is
/// the ask's refusal, before any frame. Before the wire is served, `503 not_ready`.
fn scan(wire: Wired) -> taji_host::Scan {
    Arc::new(move |body| {
        let wire = wire.clone();
        Box::pin(async move {
            let ask = history_ask(&body)?;
            let not_ready = || Reply::refusal(Code::NotReady, "Taji's history is not read yet");
            let hub = (wire.get())
                .and_then(|(_, _, plane)| plane.hub())
                .ok_or_else(|| refusal_of(&not_ready()))?;
            let settling = hub.clone();
            off_loop(move || settling.settled())
                .await
                .and_then(|settled| settled.map_err(|why| Reply::refusal(Code::Store, why)))
                .map_err(|r| refusal_of(&r))?;
            let (pages, read) = mpsc::channel(1);
            let (first, opened) = tokio::sync::oneshot::channel();
            let runtime = tokio::runtime::Handle::current();
            // A page is read off the store in place, so off this runtime's workers.
            std::thread::spawn(move || {
                runtime.block_on(async move {
                    let mut history = hub.history(ask);
                    let mut page = history.next().await;
                    if let Some(Err(HistoryError::Read(refused))) = page {
                        let _ = first.send(Err(refused));
                        return;
                    }
                    let _ = first.send(Ok(()));
                    while let Some(next) = page {
                        let next = scanned(next);
                        let ended = next.is_err();
                        if pages.send(next).await.is_err() || ended {
                            return;
                        }
                        page = history.next().await;
                    }
                });
            });
            match opened.await {
                Ok(Ok(())) => Ok(read),
                Ok(Err(refused)) => Err(refusal_of(&read_refusal(refused))),
                Err(_) => Err(refusal_of(&Reply::refusal(
                    Code::NoAnswer,
                    "the work answered nothing",
                ))),
            }
        })
    })
}

/// A `scan` body, its `credit` taken out, as the history read it asks:
/// `at` and `from` UTC seconds, the words as the wire's `get` reads them,
/// `provider` a provider's word alone: an account handle is refused as any
/// other word, so the answer never tells which accounts are linked.
/// Its instant bounds it: any `to`, or a `from` past `at`, is `400 lookahead`.
fn history_ask(body: &Value) -> Result<HistoryAsk, Refusal> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Scanning {
        product: String,
        symbols: Vec<String>,
        at: i64,
        from: Option<i64>,
        timeframe: Option<String>,
        adjustment: Option<String>,
        session: Option<String>,
        #[serde(default)]
        words: BTreeMap<String, String>,
        provider: Option<String>,
        limit: Option<usize>,
    }
    let bad = |why: String| Refusal::new(400, "bad_ask", why);
    let ahead = |why: String| Refusal::new(400, "lookahead", why);
    if body.get("to").is_some() {
        return Err(ahead("a scan reads as of its at and names no to".into()));
    }
    let asked = Scanning::deserialize(body).map_err(|e| {
        bad(format!(
            "a scan is {{product, symbols, at, from?, timeframe?, adjustment?, session?, words?, provider?, limit?, credit}}: {e}"
        ))
    })?;
    if let Some(from) = asked.from.filter(|&from| from > asked.at) {
        return Err(ahead(format!("from {from} is past at {}", asked.at)));
    }
    let product = super::data::asked_product(&asked.product)
        .ok_or_else(|| bad(format!("{} is no data product", asked.product)))?;
    if asked.symbols.is_empty() {
        return Err(bad("a scan names at least one symbol".into()));
    }
    let symbols = (asked.symbols.iter())
        .map(|symbol| read::parse_item(symbol).map_err(bad))
        .collect::<Result<_, _>>()?;
    let timeframe = (asked.timeframe.as_deref())
        .map(|word| products::timeframe_word(word).map_err(bad))
        .transpose()?;
    let adjustment = (asked.adjustment.as_deref())
        .map(|word| products::basis_word(word).map_err(bad))
        .transpose()?;
    let session = products::session_word(asked.session.as_deref(), timeframe).map_err(bad)?;
    let provider = (asked.provider.as_deref())
        .map(|word| {
            ProviderId::from_wire(word).ok_or_else(|| {
                let providers = (taji_trading::hub::capped().into_iter())
                    .map(|(p, _)| p.wire())
                    .collect::<Vec<_>>();
                bad(format!(
                    "provider {word}: a scan pins a provider ({})",
                    providers.join(" ")
                ))
            })
        })
        .transpose()?;
    Ok(HistoryAsk {
        product,
        symbols,
        at: asked.at,
        from: asked.from,
        to: None,
        timeframe,
        adjustment,
        session,
        words: asked.words,
        provider,
        limit: asked.limit,
        acts: false,
    })
}

/// A history page as a scan hands it on: a part, a missing symbol's entry,
/// or the refusal that ends the scan. A part's stamps stay here: until 2b's
/// R1 a version can name two row states, so no plugin is shown one (W0-3).
fn scanned(page: Result<HistoryPart, HistoryError>) -> Result<taji_host::Scanned, Refusal> {
    match page {
        Ok(HistoryPart { part, .. }) => Ok(taji_host::Scanned::Part(Box::new(part))),
        Err(HistoryError::Missing(missing)) => {
            Ok(taji_host::Scanned::Missing(super::data::entry(&missing)))
        }
        Err(HistoryError::Read(refused_read)) => Err(refusal_of(&read_refusal(refused_read))),
        Err(HistoryError::Moving { datasets, reads }) => Err(Refusal::new(
            409,
            "moving",
            format!(
                "{} moved through each of {reads} reads: scan again",
                datasets.join(", ")
            ),
        )),
        Err(HistoryError::Unstamped { reason }) => Err(Refusal::new(500, "unstamped", reason)),
    }
}

/// The local scope's token, the wire's answer and the hub its streams open
/// on, set once [`super::serve`] has built it.
pub(crate) type Wired = Arc<
    std::sync::OnceLock<(
        String,
        Arc<dyn Fn(Request) -> Reply + Send + Sync>,
        Arc<dyn HistoryPlane>,
    )>,
>;

/// A `get`'s answer: `GET /get/<product>?<query>`, through the wire's own answer.
async fn get(
    id: String,
    product: Option<DataProduct>,
    query: String,
    (token, scope): (Arc<String>, Scope),
    answer: Arc<dyn Fn(Request) -> Reply + Send + Sync>,
) -> (Market, Option<Vec<u8>>) {
    let word = product.map_or(super::sums::CALC, DataProduct::wire);
    let reply = get_reply(word, &query, (&token, scope), &answer).await;
    if let Some(product) = product
        && reply.status == 200
        && reply.content_type.starts_with("application/json")
    {
        return match serde_json::from_slice::<Value>(&reply.body) {
            Ok(body) => {
                let answered = Answered {
                    kind: "json",
                    id,
                    body,
                };
                (Market::Answered(answered), None)
            }
            Err(why) => (
                refusal(&id, &super::data::unanswered(product, None, why)),
                None,
            ),
        };
    }
    if reply.status == 200 {
        let cursor = arrow::ipc::reader::StreamReader::try_new(reply.body.as_slice(), None)
            .ok()
            .and_then(|stream| stream.schema().metadata().get("cursor").cloned());
        let rows = Rows {
            cursor: Some(cursor),
            ..Rows::of(&id)
        };
        return (Market::Rows(rows), Some(reply.body));
    }
    (refusal(&id, &reply), None)
}

/// What holds a subscription open; dropping it ends it. A tick stream's
/// feed lives in its [`pump`]; an indicators stream ends when its
/// [`heed_indicators`] does, which closes its sink.
enum Held {
    Bars(SubscriptionHandle),
    View(views::Watch),
    Ticks(u64),
    Indicators(u64),
}

impl Held {
    fn request_id(&self) -> u64 {
        match self {
            Self::Bars(handle) => handle.request_id(),
            Self::View(watch) => watch.request_id(),
            Self::Ticks(request_id) | Self::Indicators(request_id) => *request_id,
        }
    }
}

/// An indicators stream's pushes into its [`Pending`].
async fn heed_indicators(
    request_id: u64,
    mut pushed: mpsc::UnboundedReceiver<Pushed>,
    pending: Conflated,
    ready: Arc<Notify>,
) {
    while let Some(push) = pushed.recv().await {
        let mut pending = pending.lock().expect("never poisoned");
        let Some(Pending::Indicators { held, refused, .. }) = pending.get_mut(&request_id) else {
            return;
        };
        let (binding, whole, rows) = match push {
            Pushed::NotListed(chart) => {
                *refused = Some(chart);
                drop(pending);
                ready.notify_one();
                return;
            }
            Pushed::Dropped(binding) => (binding, true, None),
            Pushed::Whole(slice) => (slice.binding, true, Some(slice)),
            Pushed::Rows(slice) => (slice.binding, false, Some(slice)),
        };
        let at = held
            .iter()
            .position(|(id, _)| *id == binding)
            .unwrap_or_else(|| {
                held.push((binding, Bound::default()));
                held.len() - 1
            });
        let bound = &mut held[at].1;
        match (whole, rows, &mut bound.rows) {
            (true, rows, _) => {
                *bound = Bound {
                    dropped: true,
                    rows,
                }
            }
            (false, Some(rows), Some(old)) => old.merge(rows),
            (false, rows, held) => *held = rows,
        }
        drop(pending);
        ready.notify_one();
    }
}

/// The open subscriptions by the client's id, one a symbol or an account,
/// each with its [`heed`].
type Subs = HashMap<String, Vec<(Held, tokio::task::AbortHandle)>>;

fn unsubscribe(subs: &mut Subs, pending: &Conflated, id: &str) {
    for (held, heeding) in subs.remove(id).into_iter().flatten() {
        heeding.abort();
        pending
            .lock()
            .expect("never poisoned")
            .remove(&held.request_id());
    }
}

/// After auth (`by_header`: the scope of the `x-taji-token` the upgrade
/// carried, already checked), `hello`, then each subscription's frames ([`drain`], at most
/// once a [`FRAME`], and not while a ping has gone unanswered for a
/// [`MARKET_PING`]: the pending frames fold instead) and each `get`'s answer,
/// [`GETS`] read at once, numbered by `seq`, through one writer, each
/// counted in `turned` as it asks its turn. A ping
/// unanswered for [`SEND_TIMEOUT`] closes 4409. Closing drops every handle, so the pipeline
/// ends their listening on its next tick, and every `get` not yet read.
pub(super) async fn market(
    mut ws: Socket,
    (tokens, door, by_header): (Arc<Tokens>, Door, Option<Scope>),
    pipeline: Subscriber,
    views: Arc<views::Host>,
    plugins: Arc<crate::plugin::Registry>,
    answer: Arc<dyn Fn(Request) -> Reply + Send + Sync>,
    turned: Arc<AtomicUsize>,
) {
    let scope = match by_header {
        Some(scope) => scope,
        None => match authed(&mut ws, &tokens, &door, AUTH_WITHIN).await {
            Some((scope, _)) => scope,
            None => return,
        },
    };
    // A `get` goes to the wire's own answer as this socket's scope.
    let token = Arc::new(tokens.of(scope).to_string());
    let mut seq = 0u64;
    let hello = Numbered {
        frame: Greeting { kind: "hello" },
        seq,
    };
    if !send(&mut ws, frame(&hello, None)).await {
        return;
    }
    let pending = Conflated::default();
    let ready = Arc::new(Notify::new());
    // Closed as the socket ends, before any close handshake, so a turn a
    // finished or aborted `get` frees starts no other; the set drops with it.
    let (mut gets, turns) = (
        tokio::task::JoinSet::new(),
        Arc::new(tokio::sync::Semaphore::new(GETS)),
    );
    let mut subs = Subs::new();
    let mut peer = Peer::new(MARKET_PING);
    // `ready` marks the pending frames dirty; the frame timer drains them.
    let mut pace = Pace::new(tokio::time::Instant::now());
    let mut next = std::pin::pin!(tokio::time::sleep_until(pace.drained));
    'socket: loop {
        let out = tokio::select! {
            () = ready.notified() => {
                next.as_mut().reset(pace.heard());
                continue 'socket;
            }
            () = &mut next, if pace.due.is_some() && peer.waiting() <= MARKET_PING => {
                pace.drained(tokio::time::Instant::now());
                let out = drain(&pending, crate::data::now_secs());
                // A subscription the drain dropped (a style past its cap) ends here.
                let open = pending.lock().expect("never poisoned");
                for held in subs.values_mut() {
                    held.retain(|(sub, heeding)| {
                        open.contains_key(&sub.request_id()) || {
                            heeding.abort();
                            false
                        }
                    });
                }
                drop(open);
                out
            }
            Some(Ok(answer)) = gets.join_next() => vec![answer],
            _ = peer.ping.tick() => {
                if peer.waiting() >= SEND_TIMEOUT {
                    turns.close();
                    close(&mut ws, 4409, "overflow").await;
                    break 'socket;
                }
                if !peer.pinged(&mut ws).await {
                    break 'socket;
                }
                continue 'socket;
            }
            message = ws.next() => 'heard: {
                let ask = match heard(&mut ws, message, &door, &mut peer).await {
                    Heard::Ask(ask) => ask,
                    Heard::Nothing => continue 'socket,
                    Heard::Gone => break 'socket,
                };
                let id = ask["id"].as_str().unwrap_or_default().to_string();
                let refused = |error: ReadError| vec![(self::refused(&id, error.status(), &error), None)];
                let stream = match ask["type"].as_str() {
                    Some("stream") => {
                        // A `stream` under an open id replaces it, refused or not.
                        unsubscribe(&mut subs, &pending, &id);
                        match parsed::<Stream>(ask).and_then(|stream| stream.takes_its_words().map(|()| stream)) {
                            Ok(stream) => stream,
                            Err(error) => break 'heard refused(error),
                        }
                    }
                    Some("unsubscribe") => match parsed::<Unsubscribe>(ask) {
                        Ok(asked) => {
                            unsubscribe(&mut subs, &pending, &asked.id);
                            continue 'socket;
                        }
                        Err(error) => break 'heard refused(error),
                    },
                    Some("get") => {
                        let asked = match parsed::<Get>(ask) {
                            Ok(asked) => asked,
                            Err(error) => break 'heard refused(error),
                        };
                        let product = super::data::asked_product(&asked.product);
                        if product.is_none() && asked.product != super::sums::CALC {
                            let words: Vec<_> = DataProduct::ALL.iter().chain(&super::data::UNCLASSED).map(|p| p.wire()).chain([super::sums::CALC]).collect();
                            break 'heard refused(bad(format!("product: one of {}", words.join(" "))));
                        }
                        let query = asked.query.unwrap_or_default();
                        let reads = super::sums::Asked::of(&asked.product, &query).and_then(|asked| asked.each());
                        let reads = match reads {
                            Ok(reads) => reads,
                            Err(refused) => break 'heard vec![(refusal(&id, &refused), None)],
                        };
                        if let Some(refused) = (asked.pane.as_deref()).and_then(|pane| ungranted(&plugins, (pane, scope), &asked.product, &reads)) {
                            break 'heard vec![(refusal(&id, &refused), None)];
                        }
                        // The agent reads a written product where it can be marked (decision 16).
                        if scope == Scope::Agent
                            && let Some(written) = reads.iter().find(|read| plugins.written(read.product()).is_some())
                        {
                            break 'heard vec![(refusal(&id, &agent_written(written.product())), None)];
                        }
                        if product == Some(DataProduct::Bars)
                            && let Some(answer) = recorded(&pipeline, &asked.id, &query)
                        {
                            break 'heard vec![answer];
                        }
                        // A sum's reads go out at once, each a turn.
                        let many = u32::try_from(reads.len().clamp(1, GETS)).unwrap_or(1);
                        let (turns, token, answer) = (turns.clone(), token.clone(), answer.clone());
                        let turned = turned.clone();
                        gets.spawn(async move {
                            turned.fetch_add(1, Ordering::SeqCst);
                            let Ok(_turns) = turns.acquire_many(many).await else {
                                // The socket is ending; its set's drop aborts this task.
                                return std::future::pending().await;
                            };
                            get(asked.id, product, query, (token, scope), answer).await
                        });
                        continue 'socket;
                    }
                    _ => {
                        turns.close();
                        close(&mut ws, 4400, "unparseable").await;
                        break 'socket;
                    }
                };
                let step = match stream.steps() {
                    Ok(step) => step,
                    Err(refused) => break 'heard vec![(refusal(&id, &refused), None)],
                };
                let ticks = DataProduct::of_wire(&stream.product).filter(|p| TICKS.contains(p) || p.own().is_some());
                match (stream.product.as_str(), ticks) {
                    // The agent reads a binding where it can be marked (decision 9).
                    ("indicators", _) if scope == Scope::Agent => {
                        break 'heard vec![(refusal(&id, &Reply::refusal(Code::Scope, AGENT_INDICATORS)), None)];
                    }
                    (word, Some(_)) if scope == Scope::Agent && plugins.written(word).is_some() => {
                        break 'heard vec![(refusal(&id, &agent_written(word)), None)];
                    }
                    ("indicators", _) => {
                        let Some(chart) = stream.chart.as_deref() else {
                            break 'heard refused(bad("chart: desk/<id>/chart[/<pane>]"));
                        };
                        let request_id = NEXT_TICKS.fetch_add(1, Ordering::Relaxed);
                        pending.lock().expect("never poisoned").insert(request_id, Pending::Indicators {
                            id: stream.id.clone(),
                            held: Vec::new(),
                            refused: None,
                        });
                        let (sink, pushed) = mpsc::unbounded_channel();
                        views.indicators().watch(chart.to_string(), sink);
                        let heeding = tokio::spawn(heed_indicators(request_id, pushed, pending.clone(), ready.clone()));
                        subs.insert(stream.id.clone(), vec![(Held::Indicators(request_id), heeding.abort_handle())]);
                        continue 'socket;
                    }
                    ("positions", _) => {
                        let (view, field) = ("positions", "accounts");
                        let watched: Result<Vec<_>, _> = match view_keys(stream.accounts.as_deref(), field) {
                            Ok(keys) => keys
                                .iter()
                                .map(|key| {
                                    let (sink, messages) = mpsc::unbounded_channel();
                                    views.watch(view, key, sink).map(|watch| (watch, messages)).map_err(view_refusal)
                                })
                                .collect(),
                            Err(refusal) => Err(refusal),
                        };
                        match watched {
                            Err(error) => refused(error),
                            Ok(watched) => {
                                let mut held = Vec::new();
                                for (watch, messages) in watched {
                                    let request_id = watch.request_id();
                                    pending.lock().expect("never poisoned").insert(request_id, Pending::View { id: stream.id.clone(), view, rows: BTreeMap::new() });
                                    let heeding = tokio::spawn(heed(request_id, messages, (pending.clone(), ready.clone()), None, crate::data::now_secs));
                                    held.push((Held::View(watch), heeding.abort_handle()));
                                }
                                subs.insert(stream.id.clone(), held);
                                continue 'socket;
                            }
                        }
                    }
                    (_, Some(product)) => {
                        let opened = stream_fold(product, &stream).and_then(|fold| {
                            let (asked, policy) = tick_ask(views.plane().as_ref(), product, &stream, step.as_ref())?;
                            let feed = views.plane().stream(&asked, &policy)?;
                            let seeded = step.clone().map(|step| {
                                let g = taji_brokerage::Get {
                                    session: asked.session,
                                    words: asked.words.clone(),
                                    ..taji_brokerage::Get::new(product, asked.symbols.clone(), 0)
                                };
                                (step, g, Policy { provider: policy.provider, ..Policy::default() })
                            });
                            Ok((feed, asked.symbols, fold, seeded))
                        });
                        match opened {
                            Err(error) => refused(error),
                            Ok((mut feed, symbols, fold, seeded)) => {
                                let request_id = NEXT_TICKS.fetch_add(1, Ordering::Relaxed);
                                // A symbol refused at the open has no provider; its refusal is its first status.
                                let providers: BTreeMap<Subject, ProviderId> = symbols.iter().filter_map(|s| Some((s.clone(), feed.provider_of(s)?))).collect();
                                let downs = Said { downs: views.plane().hub().map(|hub| (hub, product)), ..Said::default() };
                                let mut statuses = providers.iter().fold(downs, |mut said, (s, provider)| {
                                    said.say(s.clone(), live_status(*provider, feed.delay_of(s), feed.native(s)));
                                    said
                                });
                                // A quote's rows are folded by the pump, which reads its day: its
                                // opening statuses go now, so none of them races its first rows.
                                let opening = if product == DataProduct::Quotes { std::mem::take(&mut statuses.due) } else { BTreeMap::new() };
                                pending.lock().expect("never poisoned").insert(request_id, Pending::Ticks {
                                    id: stream.id.clone(),
                                    product,
                                    statuses,
                                    quiet: BTreeSet::new(),
                                    providers,
                                    frames: BTreeMap::new(),
                                    fold,
                                    folded: step.map(|step| (Box::new(step), BTreeMap::new())),
                                    failed: None,
                                });
                                // A quote's ticks and refusal wait for the pump, which reads its day.
                                let spelled = spelled(&symbols);
                                // A folded stream's ticks wait for its seed, in the pump.
                                if product != DataProduct::Quotes && seeded.is_none() {
                                    for update in feed.drain() {
                                        tick(&pending, request_id, update, &spelled, &|s| (feed.delay_of(s), feed.native(s)));
                                    }
                                    ready.notify_one();
                                }
                                let pumping = tokio::spawn(pump(request_id, (product, symbols, spelled, seeded), (feed, views.plane().clone()), pending.clone(), ready.clone()));
                                subs.insert(stream.id.clone(), vec![(Held::Ticks(request_id), pumping.abort_handle())]);
                                if opening.is_empty() {
                                    continue 'socket;
                                }
                                opening.into_iter().map(|(symbol, status)| (Market::Status(addressed(status, &stream.id, symbol.to_string())), None)).collect()
                            }
                        }
                    }
                    _ => match market_keys(views.plane().as_ref(), &stream).and_then(|keys| Ok((keys, chart_of(&stream)?))) {
                        Err(error) => refused(error),
                        Ok((keys, chart)) => {
                            let mut held = Vec::new();
                            for key in keys {
                                // A stock chart keeps its options listed for a later search.
                                let (plane, symbol) = (views.plane().clone(), key.symbol.clone());
                                tokio::spawn(async move { plane.prefetch_chain(&symbol).await });
                                let (sink, messages) = mpsc::unbounded_channel();
                                let handle = pipeline.subscribe_to(key.clone(), stream.from, crate::data::Paint::default(), Sink::Socket(sink));
                                let request_id = handle.request_id();
                                pending.lock().expect("never poisoned").insert(request_id, Pending::new(stream.id.clone(), key.clone(), chart));
                                let sourced = Sourced { key, hub: views.plane().hub() };
                                let heeding = tokio::spawn(heed(request_id, messages, (pending.clone(), ready.clone()), Some(sourced), crate::data::now_secs));
                                held.push((Held::Bars(handle), heeding.abort_handle()));
                            }
                            subs.insert(stream.id.clone(), held);
                            continue 'socket;
                        }
                    },
                }
            }
        };
        for (header, arrow) in out {
            seq += 1;
            let numbered = Numbered { frame: header, seq };
            if !send(&mut ws, frame(&numbered, arrow.as_deref())).await {
                break 'socket;
            }
        }
    }
    turns.close();
    for (_, heeding) in subs.into_values().flatten() {
        heeding.abort();
    }
}

#[cfg(test)]
mod tests {
    use std::net::{SocketAddr, TcpListener};

    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    use tokio_tungstenite::tungstenite::{self, WebSocket};

    use super::super::tests::{TOKEN, runtime, tokens, wire};
    use super::super::to_wire;
    use super::super::{Reply, read_request};
    use super::*;
    #[cfg(unix)]
    use crate::agent::tests::{answering, started, turn};
    use serde_json::json;
    use taji_types::Timeframe;

    type Client = WebSocket<TcpStream>;

    use taji_types::testing::{HANG, until};

    /// A request printed names its route and none of its secrets.
    #[test]
    fn a_printed_request_holds_no_token_and_no_query() {
        let mut request = super::asked(
            "/read/x?key=in-the-query".into(),
            Some("the-token".into()),
            taji_plugin::Scope::Agent,
        );
        request.body = b"in-the-body".to_vec();
        assert_eq!(
            format!("{request:?}"),
            r#"Request { method: "GET", path: "/read/x", .. }"#
        );
    }

    /// The socket, or the status refusing the upgrade.
    fn dial(addr: SocketAddr, origin: Option<&str>) -> Result<Client, u16> {
        dial_at(addr, "/ws/live", origin)
    }

    fn dial_at(addr: SocketAddr, path: &str, origin: Option<&str>) -> Result<Client, u16> {
        dial_with(addr, path, origin, None)
    }

    fn dial_with(
        addr: SocketAddr,
        path: &str,
        origin: Option<&str>,
        token: Option<&str>,
    ) -> Result<Client, u16> {
        dial_on(TcpStream::connect(addr).unwrap(), addr, path, origin, token)
    }

    /// [`dial_with`] over `stream`, connected to `addr`.
    fn dial_on(
        stream: TcpStream,
        addr: SocketAddr,
        path: &str,
        origin: Option<&str>,
        token: Option<&str>,
    ) -> Result<Client, u16> {
        let mut ask = format!("ws://{addr}{path}").into_client_request().unwrap();
        if let Some(origin) = origin {
            ask.headers_mut().insert("Origin", origin.parse().unwrap());
        }
        if let Some(token) = token {
            ask.headers_mut()
                .insert("x-taji-token", token.parse().unwrap());
        }
        stream.set_read_timeout(Some(HANG)).unwrap();
        tungstenite::client(ask, stream)
            .map(|(socket, _)| socket)
            .map_err(|error| match error {
                tungstenite::HandshakeError::Failure(tungstenite::Error::Http(answer)) => {
                    answer.status().as_u16()
                }
                other => panic!("an upgrade or its refusal, not {other}"),
            })
    }

    fn authed(addr: SocketAddr) -> Client {
        authed_at(addr, "/ws/live")
    }

    fn authed_at(addr: SocketAddr, path: &str) -> Client {
        hello(dial_at(addr, path, None).unwrap(), path)
    }

    /// `socket`, dialed at `path`, past its auth and `hello`.
    fn hello(mut socket: Client, path: &str) -> Client {
        socket
            .send(Message::text(
                json!({ "type": "auth", "token": TOKEN }).to_string(),
            ))
            .unwrap();
        let mut hello = next(&mut socket);
        // `/ws/live`'s names its connection; the others' name nothing.
        let client = hello.as_object_mut().unwrap().remove("client");
        assert_eq!(client.is_some(), path == "/ws/live", "{hello}");
        assert!(client.is_none_or(|client| client.is_string()));
        // `/ws/live`'s `seq` is the kernel's current; the others number per socket from 0.
        if path == "/ws/live" {
            assert!(hello["seq"].is_u64(), "{hello}");
            hello["seq"] = 0.into();
        }
        assert_eq!(hello, json!({ "type": "hello", "seq": 0 }));
        socket
    }

    /// The next frame's header; its Arrow tail is empty on this socket. A
    /// `rate_limits` frame is passed over: it reads process-wide registries,
    /// so another test's usage reaches every socket (`rate_limits_frame` hears it).
    fn next<S: std::io::Read + Write>(socket: &mut WebSocket<S>) -> Value {
        loop {
            let header = rate_limits_frame(socket);
            if !matches!(header["type"].as_str(), Some("rate_limits" | "beat")) {
                return header;
            }
        }
    }

    /// `header`, sent on `/ws/live` by `side`, held to the contract.
    fn live_conforms(side: &str, header: &Value) {
        super::super::answers::frame_conforms("/ws/live", side, header)
            .unwrap_or_else(|fault| panic!("{fault}"));
    }

    /// `/ws/live` frames as their headers, each held to the contract.
    fn headers(frames: Vec<Vec<u8>>) -> Vec<Value> {
        (frames.iter())
            .map(|bytes| {
                let length = u32::from_le_bytes(bytes[..4].try_into().expect("a length")) as usize;
                let header: Value =
                    serde_json::from_slice(&bytes[4..4 + length]).expect("a JSON header");
                live_conforms("kernel", &header);
                header
            })
            .collect()
    }

    /// The next frame's header, a `rate_limits` frame included.
    fn rate_limits_frame<S: std::io::Read + Write>(socket: &mut WebSocket<S>) -> Value {
        let (header, arrow) = next_with(socket);
        assert!(arrow.is_empty(), "no Arrow on /ws/live");
        header
    }

    /// The next frame's header and Arrow tail; the kernel's pings, which the
    /// next read answers, are passed over.
    fn next_with<S: std::io::Read + Write>(socket: &mut WebSocket<S>) -> (Value, Vec<u8>) {
        loop {
            match socket.read().unwrap() {
                Message::Binary(bytes) => return split(&bytes),
                Message::Ping(_) => {}
                other => panic!("a binary frame, not {other:?}"),
            }
        }
    }

    /// A binary frame's JSON header and Arrow tail.
    fn split(bytes: &[u8]) -> (Value, Vec<u8>) {
        let length = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
        (
            serde_json::from_slice(&bytes[4..4 + length]).unwrap(),
            bytes[4 + length..].to_vec(),
        )
    }

    /// `market` over `pipeline` and `answer`, on one socket, as `connection` upgrades it.
    fn market_wire(
        pipeline: Subscriber,
        answer: impl Fn(Request) -> Reply + Send + Sync + 'static,
    ) -> SocketAddr {
        market_wire_at(
            TcpListener::bind("127.0.0.1:0").unwrap(),
            pipeline,
            unviewed(),
            Arc::default(),
            answer,
        )
        .0
    }

    fn unviewed() -> Arc<views::Host> {
        views::Host::new(
            Vec::new,
            crate::views::tests::unlinked(),
            Stamper::booted(),
            runtime(),
        )
    }

    /// [`market_wire`] with `views` behind it.
    fn market_wire_over(
        pipeline: Subscriber,
        views: Arc<views::Host>,
        answer: impl Fn(Request) -> Reply + Send + Sync + 'static,
    ) -> SocketAddr {
        market_wire_at(
            TcpListener::bind("127.0.0.1:0").unwrap(),
            pipeline,
            views,
            Arc::default(),
            answer,
        )
        .0
    }

    /// [`market_wire_over`] on `listener`, and whether its socket has ended.
    fn market_wire_at(
        listener: TcpListener,
        pipeline: Subscriber,
        views: Arc<views::Host>,
        plugins: Arc<crate::plugin::Registry>,
        answer: impl Fn(Request) -> Reply + Send + Sync + 'static,
    ) -> (SocketAddr, Arc<AtomicBool>) {
        market_wire_asked(listener, pipeline, views, plugins, answer, Arc::default())
    }

    /// [`market_wire_at`] counting each `get` in `asked` as it asks its turn.
    fn market_wire_asked(
        listener: TcpListener,
        pipeline: Subscriber,
        views: Arc<views::Host>,
        plugins: Arc<crate::plugin::Registry>,
        answer: impl Fn(Request) -> Reply + Send + Sync + 'static,
        asked: Arc<AtomicUsize>,
    ) -> (SocketAddr, Arc<AtomicBool>) {
        let addr = listener.local_addr().unwrap();
        let answer: Arc<dyn Fn(Request) -> Reply + Send + Sync> = Arc::new(answer);
        let ended = Arc::new(AtomicBool::new(false));
        let ending = ended.clone();
        let rt = runtime();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let request = read_request(&mut std::io::BufReader::new(&stream), &Door::Local, |_| {
                true
            })
            .unwrap()
            .unwrap();
            upgrade(stream, &request.ws_key.unwrap(), &rt, None, move |socket| {
                Box::pin(async move {
                    market(
                        socket,
                        (Arc::new(tokens()), Door::Local, None),
                        pipeline,
                        views,
                        plugins,
                        answer,
                        asked,
                    )
                    .await;
                    ending.store(true, Ordering::SeqCst);
                })
            });
        });
        (addr, ended)
    }

    fn ask<S: std::io::Read + Write>(socket: &mut WebSocket<S>, ask: &Value) {
        socket.send(Message::text(ask.to_string())).unwrap();
    }

    /// `bytes`' one batch, held to [`read::bars_stream_schema`]: `(start, close, volume, closed)` per row.
    fn ipc_bars(
        bytes: &[u8],
    ) -> Vec<(
        i64,
        Option<rust_decimal::Decimal>,
        Option<rust_decimal::Decimal>,
        bool,
    )> {
        use arrow::array::AsArray;
        use arrow::datatypes::{Decimal128Type, TimestampMicrosecondType};
        let batch = read::decode_ipc(bytes).unwrap();
        assert_eq!(batch.schema().fields(), read::bars_stream_schema().fields());
        let (start, close) = (
            batch.column(2).as_primitive::<TimestampMicrosecondType>(),
            batch
                .column(7)
                .as_primitive::<arrow::datatypes::Decimal128Type>(),
        );
        let (volume, closed) = (
            batch.column(8).as_primitive::<Decimal128Type>(),
            batch.column(13).as_boolean(),
        );
        (0..batch.num_rows())
            .map(|i| {
                (
                    start.value(i) / 1_000_000,
                    read::dec_at(close, i),
                    read::dec_at(volume, i),
                    closed.value(i),
                )
            })
            .collect()
    }

    fn closed<S: std::io::Read + Write>(socket: &mut WebSocket<S>) -> (u16, String) {
        loop {
            match socket.read() {
                Ok(Message::Close(Some(close))) => {
                    return (close.code.into(), close.reason.to_string());
                }
                Ok(Message::Binary(_) | Message::Ping(_)) => {}
                other => panic!("a close frame, not {other:?}"),
            }
        }
    }

    /// One warning names `client`'s address and 4409: `logged` is process-wide, so the address picks this test's line.
    fn assert_overflow_logged(logged: &Mutex<Vec<String>>, client: &Client) {
        let from = client.get_ref().local_addr().unwrap().to_string();
        let lines = logged
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        let ours = lines
            .iter()
            .filter(|line| line.contains("4409") && line.contains(&from))
            .count();
        assert_eq!(ours, 1, "one 4409 warning for {from}: {lines:?}");
    }

    fn quiet() -> SocketAddr {
        wire(|_| Reply::json(200, &json!({})), Stamper::booted())
    }

    /// `/ws/live` over `changes` and `/ws/agent` over `agent`, one socket
    /// per connection, as `connection` upgrades them.
    #[cfg(unix)]
    fn chat_wire(agent: Arc<Agent>, changes: Stamper) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let stamped = Live::new(changes.clone(), Carried::default());
        let rt = runtime();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let stream = stream.unwrap();
                let request =
                    read_request(&mut std::io::BufReader::new(&stream), &Door::Local, |_| {
                        true
                    })
                    .unwrap()
                    .unwrap();
                let (token, agent, stamped) = (Arc::new(tokens()), agent.clone(), stamped.clone());
                upgrade(stream, &request.ws_key.unwrap(), &rt, None, move |socket| {
                    if request.path == "/ws/live" {
                        Box::pin(live(
                            socket,
                            token,
                            Door::Local,
                            stamped,
                            Arc::new(|_, _| {}),
                        ))
                    } else {
                        Box::pin(super::agent(socket, token, Door::Local, agent))
                    }
                });
            }
        });
        addr
    }

    /// `header`, sent on `/ws/agent` by `side`, held to the contract.
    #[cfg(unix)]
    fn chat_conforms(side: &str, header: &Value) {
        super::super::answers::frame_conforms("/ws/agent", side, header)
            .unwrap_or_else(|fault| panic!("{fault}"));
    }

    /// `ask`, sent on a `/ws/agent` socket, held to the contract.
    #[cfg(unix)]
    fn chat_says(socket: &mut Client, ask: &Value) {
        socket.send(Message::text(ask.to_string())).unwrap();
        chat_conforms("client", ask);
    }

    /// The next frame on a `/ws/agent` socket, held to the contract.
    #[cfg(unix)]
    fn chat_next(socket: &mut Client) -> Value {
        let header = next(socket);
        chat_conforms("kernel", &header);
        header
    }

    /// A `/ws/agent` socket past its auth and `hello`.
    #[cfg(unix)]
    fn chat_authed(addr: SocketAddr) -> Client {
        let mut socket = dial_at(addr, "/ws/agent", None).unwrap();
        chat_says(&mut socket, &json!({ "type": "auth", "token": TOKEN }));
        assert_eq!(chat_next(&mut socket), json!({ "type": "hello", "seq": 0 }));
        socket
    }

    /// A window's indicator previews are its `/ws/live` connection's: the
    /// socket closing, however it closes, tells `gone` the `hello`'s client.
    #[test]
    fn a_closed_live_socket_tells_gone_its_hellos_client() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (heard, hear) = std::sync::mpsc::channel::<String>();
        let rt = runtime();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let stream = stream.unwrap();
                let request =
                    read_request(&mut std::io::BufReader::new(&stream), &Door::Local, |_| {
                        true
                    })
                    .unwrap()
                    .unwrap();
                let heard = Mutex::new(heard.clone());
                let gone: Gone = Arc::new(move |_, client| {
                    let _ = heard.lock().unwrap().send(client);
                });
                let token = Arc::new(tokens());
                let stamped = Live::new(Stamper::booted(), Carried::default());
                upgrade(stream, &request.ws_key.unwrap(), &rt, None, move |socket| {
                    Box::pin(live(socket, token, Door::Local, stamped, gone))
                });
            }
        });
        let mut socket = dial_at(addr, "/ws/live", None).unwrap();
        socket
            .send(Message::text(
                json!({ "type": "auth", "token": TOKEN }).to_string(),
            ))
            .unwrap();
        let client = next(&mut socket)["client"].as_str().unwrap().to_string();
        assert!(hear.try_recv().is_err(), "open, nothing gone");
        drop(socket);
        assert_eq!(hear.recv_timeout(HANG).unwrap(), client);
    }

    /// A window's `get` still waiting on its vendor at `ui/quit` holds no part
    /// of the runtime's drop, which the process's exit, and the wire's port
    /// closing, wait on.
    #[test]
    fn a_get_in_flight_never_holds_the_quit() {
        let (release, held) = std::sync::mpsc::channel::<()>();
        let held = Mutex::new(held);
        let (began, begun) = std::sync::mpsc::channel();
        let answer: Arc<dyn Fn(Request) -> Reply + Send + Sync> = Arc::new(move |_| {
            let _ = began.send(());
            let _ = held.lock().unwrap().recv();
            Reply::json(200, &json!({}))
        });
        // An hour's drop wait: a get that holds the drop hangs it past `HANG`.
        let runtime = crate::exit_trace::BoundedRuntime::with_wait(
            tokio::runtime::Runtime::new().unwrap(),
            Duration::from_secs(3600),
        );
        let token = Arc::new(TOKEN.to_string());
        runtime.handle().spawn(get(
            "1".into(),
            Some(DataProduct::Bars),
            String::new(),
            (token, Scope::Local),
            answer,
        ));
        begun.recv_timeout(HANG).unwrap();
        let (dropped, done) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            drop(runtime);
            let _ = dropped.send(());
        });
        assert!(
            done.recv_timeout(HANG).is_ok(),
            "the drop waited on the get"
        );
        drop(release);
    }

    /// A process's `get` answers `503 starting` until the wire is served,
    /// then the wire's own reply to `GET /get/<word>?<query>`, as the local scope.
    #[test]
    fn a_process_get_answers_starting_until_the_wire_is_served() {
        let wired = Wired::default();
        let get = process_asks(wired.clone(), None, Arc::new(Vec::new)).get;
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (status, content_type, body) =
            runtime.block_on(get("bars".into(), "symbols=index:$TOY".into()));
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            (status, content_type.as_str(), &body["error"]),
            (503, "application/json", &json!("not_ready"))
        );
        let answer: Arc<dyn Fn(Request) -> Reply + Send + Sync> = Arc::new(|request| {
            let said = format!("{} {}", request.path, request.token.unwrap_or_default());
            Reply::json(200, &json!(said))
        });
        let plane: Arc<dyn HistoryPlane> = Arc::new(Ticking(Mutex::default()));
        wired.set((TOKEN.to_string(), answer, plane)).ok().unwrap();
        let (status, _, body) = runtime.block_on(get("bars".into(), "symbols=index:$TOY".into()));
        assert_eq!(
            (status, serde_json::from_slice::<Value>(&body).unwrap()),
            (200, json!(format!("/get/bars?symbols=index:$TOY {TOKEN}")))
        );
    }

    /// A process's `get` reads every write queued before it: a chain stamped and
    /// queued behind a held writer is read once it lands, never missed.
    #[test]
    fn a_process_get_reads_a_chain_queued_before_it() {
        use taji_trading::hub::store::{Store, chain_day};
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let store = Store::new(cache.path().to_path_buf());
        let hub =
            taji_trading::hub::Hub::stored(Vec::new(), runtime.handle().clone(), store.clone());
        let spy: Subject = "equity:SPY".parse().unwrap();
        let chain = taji_brokerage::chain::Chain {
            underlying: "SPY".into(),
            provider: taji_alpaca::provider(),
            spot: None,
            ts: taji_types::clock::now(),
            expiries: Vec::new(),
            rows: Vec::new(),
            warnings: Vec::new(),
            feed: None,
        };
        let day = chain
            .ts
            .in_tz("America/New_York")
            .unwrap()
            .date()
            .to_string();
        let release = taji_trading::hub::fake::hold_writer(&store);
        store.put_chain(&chain, &spy).unwrap();
        let root = store.root.clone();
        let answer: Arc<dyn Fn(Request) -> Reply + Send + Sync> =
            Arc::new(move |_| Reply::json(200, &json!(chain_day(&root, &spy, &day).is_some())));
        let wired = Wired::default();
        let plane: Arc<dyn HistoryPlane> = hub;
        wired.set((TOKEN.to_string(), answer, plane)).ok().unwrap();
        let get = process_asks(wired, None, Arc::new(Vec::new)).get;
        let (sent, answered) = std::sync::mpsc::channel();
        runtime.spawn(async move {
            let _ = sent.send(get("chains".into(), "symbols=equity:SPY".into()).await);
        });
        // Answered while the writer is held, it read the store before the chain landed.
        let early = answered.recv_timeout(Duration::from_secs(2)).ok();
        release.send(()).unwrap();
        let (status, _, body) = early
            .unwrap_or_else(|| (answered.recv_timeout(HANG)).expect("answered once it landed"));
        assert_eq!(
            (status, serde_json::from_slice::<Value>(&body).unwrap()),
            (200, json!(true))
        );
    }

    /// The scan a process plugin asks of `store`'s hub, and the hub.
    fn scan_of(
        runtime: &tokio::runtime::Runtime,
        store: &taji_trading::hub::store::Store,
    ) -> (taji_host::Scan, Arc<taji_trading::hub::Hub>) {
        let (asks, hub) = asks_of(runtime, store);
        (asks.scan, hub)
    }

    /// The asks a process plugin makes of `store`'s hub, every Open source
    /// registered as the kernel's boot registers them, and the hub.
    fn asks_of(
        runtime: &tokio::runtime::Runtime,
        store: &taji_trading::hub::store::Store,
    ) -> (taji_host::Asks, Arc<taji_trading::hub::Hub>) {
        let sources = crate::wire::fixture::composed().vendors().seat().0;
        let hub = taji_trading::hub::Hub::sourced(
            Vec::new(),
            sources,
            runtime.handle().clone(),
            store.clone(),
        );
        let answer: Arc<dyn Fn(Request) -> Reply + Send + Sync> =
            Arc::new(|_| Reply::json(500, &json!("a scan asks no route")));
        let wired = Wired::default();
        let plane: Arc<dyn HistoryPlane> = hub.clone();
        wired.set((TOKEN.to_string(), answer, plane)).ok().unwrap();
        (process_asks(wired, None, Arc::new(Vec::new)), hub)
    }

    /// Every page `body` scans, in order, or the ask's refusal.
    fn scan_pages(
        runtime: &tokio::runtime::Runtime,
        scan: &taji_host::Scan,
        body: Value,
    ) -> Result<Vec<Result<taji_host::Scanned, taji_plugin::Refusal>>, taji_plugin::Refusal> {
        runtime.block_on(async {
            let mut pages = scan(body).await?;
            let mut read = Vec::new();
            while let Some(page) =
                (tokio::time::timeout(HANG, pages.recv()).await).expect("a page in time")
            {
                read.push(page);
            }
            Ok(read)
        })
    }

    /// Each part `pages` hands out.
    fn parts(
        pages: Vec<Result<taji_host::Scanned, taji_plugin::Refusal>>,
    ) -> Vec<taji_brokerage::Part> {
        (pages.into_iter())
            .map(|page| match page {
                Ok(taji_host::Scanned::Part(part)) => *part,
                other => panic!("not a part: {other:?}"),
            })
            .collect()
    }

    /// When each of `part`'s rows became knowable, in UTC microseconds.
    fn knowable_us(part: &taji_brokerage::Part) -> Vec<i64> {
        use taji_trading::hub::fake::micros;
        match &part.rows {
            taji_brokerage::Rows::Batch(batch) if batch.column_by_name("knowable").is_some() => {
                micros(batch, "knowable")
            }
            taji_brokerage::Rows::Batch(batch) => micros(batch, "snapshot_dt"),
            taji_brokerage::Rows::Series { knowable_utc, .. } => {
                knowable_utc.iter().map(|s| s * 1_000_000).collect()
            }
            other => panic!("rows no scan reads: {other:?}"),
        }
    }

    /// SPY's chain of one row off Alpaca at `at` (UTC seconds).
    fn hold_chain(store: &taji_trading::hub::store::Store, at: i64) {
        let row = taji_brokerage::chain::ChainRow::listing("SPY", "SPY261120P00500000")
            .expect("an option");
        let chain = taji_brokerage::chain::Chain {
            underlying: "SPY".into(),
            provider: taji_alpaca::provider(),
            spot: Some(rust_decimal::Decimal::new(500, 0)),
            ts: jiff::Timestamp::from_second(at).expect("an instant"),
            expiries: Vec::new(),
            rows: vec![row],
            warnings: Vec::new(),
            feed: None,
        };
        let spy: Subject = "equity:SPY".parse().unwrap();
        store.put_chain(&chain, &spy).expect("a chain");
    }

    /// `series:edge@<version>` as `edge_series` registers `@1`, each value
    /// 100 more, registered at `at` (UTC seconds).
    fn register_edge(store: &taji_trading::hub::store::Store, version: u32, at: i64) {
        use taji_trading::hub::fake::{D0, DAY, edge_seconds};
        use taji_trading::hub::store::{
            Available, Custom, Kind, Origin, Provenance, Table, write_table,
        };
        let table = Table {
            columns: vec!["value".into()],
            rows: (edge_seconds(D0, DAY).into_iter().zip(0_u8..))
                .map(|(ts, i)| (ts, vec![100.0 + f64::from(i)]))
                .collect(),
        };
        let custom = Provenance {
            id: format!("series:edge@{version}"),
            origin: Origin::Custom(Custom {
                name: "edge".into(),
                version,
                sha256: version.to_string().repeat(64),
                kind: Kind::Series,
                columns: table.columns.clone(),
                source: "a test".into(),
                url: None,
                how: None,
                available: Some(Available::LocalTime {
                    local_time: "08:00".into(),
                    zone: "UTC".into(),
                }),
                from_utc: Some(D0),
                to_utc: Some(D0 + 12 * DAY),
                arrived: Vec::new(),
            }),
            fetched_at_utc: at,
            cost_usd: rust_decimal::Decimal::ZERO,
            rows: table.rows.len(),
            desk_id: "d".into(),
        };
        write_table(&store.root, &custom, &table).expect("the series");
    }

    /// 2026-10-08 14:30 UTC: a session day's snapshot.
    const SNAPSHOT: i64 = 1_791_469_800;

    /// Bars, a chain and a `series:` table, each held past the instant asked:
    /// a `to`, or a `from` past `at`, is `400 lookahead`; read as of `at`,
    /// every row is knowable by it. An unversioned `series:` reads its newest
    /// registration now, one made after `at` included (W0-4's place to
    /// reverse). A quotes scan is the ask's refusal, before any frame: the
    /// store never holds a quotes span.
    #[test]
    fn a_scan_past_its_instant_is_refused() {
        use taji_trading::hub::fake::{D0, DAY, edge_series, seed_aapl, store};
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (_tmp, store) = store();
        seed_aapl(&store);
        hold_chain(&store, SNAPSHOT);
        hold_chain(&store, SNAPSHOT + 3_600);
        edge_series(&store);
        let (scan, _hub) = scan_of(&runtime, &store);
        let bars_at = D0 + 9 * DAY + 21 * 3_600 - 1;
        let families = [
            json!({ "product": "bars", "symbols": ["equity:AAPL"], "at": bars_at, "from": D0,
                "timeframe": "D", "provider": "alpaca" }),
            json!({ "product": "chains", "symbols": ["equity:SPY"], "at": SNAPSHOT + 600,
                "from": SNAPSHOT - 10, "provider": "alpaca" }),
            json!({ "product": "series", "symbols": ["series:edge"], "at": D0 + 3 * DAY + 8 * 3_600,
                "from": D0 }),
        ];
        for body in families {
            let at = body["at"].as_i64().unwrap();
            let mut ahead = body.clone();
            ahead["to"] = json!(at + DAY);
            let mut from_past = body.clone();
            from_past["from"] = json!(at + 1);
            for refused in [ahead, from_past] {
                let refused = scan_pages(&runtime, &scan, refused).expect_err("refused");
                assert_eq!(
                    (refused.status, refused.error.as_str()),
                    (400, "lookahead"),
                    "{body}"
                );
            }
            let read = parts(scan_pages(&runtime, &scan, body.clone()).expect("a scan"));
            let rows: Vec<i64> = read.iter().flat_map(knowable_us).collect();
            assert!(!rows.is_empty(), "{body} read nothing");
            assert!(
                rows.iter().all(|&us| us <= at * 1_000_000),
                "{body}: {rows:?}"
            );
        }
        // W0-4, built on 2b's default: an unversioned `series:` at `at` reads
        // its newest registration now, here `@2`, registered after `at`. The
        // other answer, the newest registered by `at`, would read `@1`.
        let series_at = D0 + 3 * DAY + 8 * 3_600;
        register_edge(&store, 2, series_at + DAY);
        let series = json!({ "product": "series", "symbols": ["series:edge"], "at": series_at,
            "from": D0 });
        let read = parts(scan_pages(&runtime, &scan, series).expect("a scan"));
        let values: Vec<f64> = (read.iter())
            .flat_map(|part| match &part.rows {
                taji_brokerage::Rows::Series { values, .. } => values[0].clone(),
                other => panic!("not a series: {other:?}"),
            })
            .collect();
        assert!(!values.is_empty(), "series:edge read nothing");
        assert!(values.iter().all(|&v| v >= 100.0), "not @2's: {values:?}");
        let quotes =
            json!({ "product": "quotes", "symbols": ["equity:AAPL"], "at": bars_at, "from": D0 });
        let mut ahead = quotes.clone();
        ahead["to"] = json!(bars_at + DAY);
        let refused = scan_pages(&runtime, &scan, ahead).expect_err("refused");
        assert_eq!((refused.status, refused.error.as_str()), (400, "lookahead"));
        // Refused whole by the history read, as a quotes scan is, before any frame.
        let limitless = json!({ "product": "bars", "symbols": ["equity:AAPL"], "at": bars_at,
            "from": D0, "timeframe": "D", "limit": 0 });
        let unpinned = json!({ "product": "news", "symbols": ["equity:AAPL"], "at": bars_at });
        for body in [quotes, limitless, unpinned] {
            let refused = scan_pages(&runtime, &scan, body.clone()).expect_err("the ask's refusal");
            assert_eq!(
                (refused.status, refused.error.as_str()),
                (400, "bad_ask"),
                "{body}"
            );
        }
    }

    /// AAPL held, MSFT not: AAPL's part, then MSFT's entry as the wire's
    /// `missing` lists it, and nothing asked of the vendor or stored.
    #[test]
    fn a_scan_of_an_unheld_span_names_it_missing() {
        use taji_trading::hub::fake::{D0, DAY, FakeHistory, item, seed_aapl, store};
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (_tmp, store) = store();
        seed_aapl(&store);
        let (scan, hub) = scan_of(&runtime, &store);
        let vendor = Arc::new(FakeHistory::new());
        hub.seat(taji_alpaca::provider(), vendor.clone());
        let body = json!({ "product": "bars", "symbols": ["equity:AAPL", "equity:MSFT"],
            "at": D0 + 20 * DAY - 1, "from": D0, "timeframe": "D", "provider": "alpaca" });
        let mut read = scan_pages(&runtime, &scan, body)
            .expect("a scan")
            .into_iter();
        let Some(Ok(taji_host::Scanned::Part(part))) = read.next() else {
            panic!("AAPL's part first");
        };
        assert_eq!(part.symbol, Some(item("AAPL")));
        let Some(Ok(taji_host::Scanned::Missing(entry))) = read.next() else {
            panic!("MSFT's entry next");
        };
        assert_eq!(
            (
                &entry["product"],
                &entry["symbol"],
                &entry["timeframe"],
                &entry["status"]
            ),
            (
                &json!("bars"),
                &json!("equity:MSFT"),
                &json!("D"),
                &json!(409)
            )
        );
        assert_eq!(entry["error"]["error"], json!("fetch_first"));
        assert!(read.next().is_none(), "the scan ends after MSFT");
        assert_eq!(vendor.asked(), [], "the vendor was asked");
        assert_eq!(
            hub.held_spans(Some(DataProduct::Bars), &[item("MSFT")]),
            [],
            "MSFT was stored"
        );
    }

    /// What a plugin's buys need: a store whose hub's Databento is a
    /// [`FakeHistory`](taji_trading::hub::fake::FakeHistory) pricing any span
    /// at `FAKE_COST`, the asks reading that store, a desks dir holding one
    /// Desk (its id), and a state dir whose device budget is $10 and whose
    /// plugin `gex`'s is `budget`.
    struct Buying {
        runtime: tokio::runtime::Runtime,
        store: taji_trading::hub::store::Store,
        asks: taji_host::Asks,
        hub: Arc<taji_trading::hub::Hub>,
        desks: tempfile::TempDir,
        state: tempfile::TempDir,
        desk: String,
        _store: tempfile::TempDir,
    }

    impl Buying {
        fn new(budget: rust_decimal::Decimal) -> Self {
            let runtime = tokio::runtime::Runtime::new().unwrap();
            let (tmp, store) = taji_trading::hub::fake::store();
            let (asks, hub) = asks_of(&runtime, &store);
            let vendor = Arc::new(taji_trading::hub::fake::FakeHistory::new());
            hub.seat(taji_databento::provider(), vendor);
            taji_trading::hub::fake::want(&hub, vec![taji_databento::provider()]);
            let (desks, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
            let desk = taji_pane_layout::Desk::new(taji_pane_layout::PaneLayout::create());
            crate::desks_dir::create(desks.path(), &desk).expect("the desk");
            crate::data::budget::set_device_at(state.path(), rust_decimal::Decimal::TEN)
                .expect("a device budget");
            crate::plugin::budget::set(state.path(), "gex", budget).expect("its budget");
            Self {
                runtime,
                store,
                asks,
                hub,
                desks,
                state,
                desk: desk.id.to_string(),
                _store: tmp,
            }
        }

        /// `gex`'s buy of ESZ26's minutes for an hour from `MINUTE`, on its
        /// call's desk: its status and JSON body.
        fn buy(&self, dry_run: bool) -> (u16, Value) {
            self.buy_under(Some(self.desks.path()), dry_run)
        }

        /// [`Self::buy`] with `desks` the kernel's desks root.
        fn buy_under(&self, desks: Option<&std::path::Path>, dry_run: bool) -> (u16, Value) {
            use taji_trading::hub::fake::MINUTE;
            let query = json!({ "symbols": "future:ESZ26", "timeframe": "1m",
                "adjustment": "raw", "from": MINUTE, "to": MINUTE + 3_600 });
            let ask = taji_host::BuyAsk {
                plugin: "gex".into(),
                desk: self.desk.clone(),
                product: "bars".into(),
                query: query.as_object().unwrap().clone(),
                dry_run,
            };
            let reply = super::bought(
                &ask,
                &self.store,
                desks,
                self.state.path(),
                taji_types::clock::now().as_second(),
                self.hub.as_ref(),
            );
            (reply.status, serde_json::from_slice(&reply.body).unwrap())
        }

        /// Each pull that cost something, as the plugin and desk it names.
        fn paid_pulls(&self) -> Vec<(Option<String>, Option<String>)> {
            (self.store.pull_rows().unwrap().into_iter())
                .filter(|row| row.cost_usd > rust_decimal::Decimal::ZERO)
                .map(|row| (row.plugin, row.desk))
                .collect()
        }
    }

    /// A buy inside a call on a Desk is bought, its pull naming the plugin
    /// and that desk, and counted in the plugin's spend.
    #[test]
    fn a_buys_pull_names_its_calls_desk() {
        let buying = Buying::new(rust_decimal::Decimal::ONE);
        let (status, body) = buying.buy(false);
        assert_eq!(status, 200, "{body}");
        assert_eq!(
            buying.paid_pulls(),
            [(Some("gex".to_string()), Some(buying.desk.clone()))]
        );
        assert_eq!(
            buying.store.spend_of("gex"),
            taji_trading::hub::fake::FAKE_COST
        );
    }

    /// A buy past the plugin's own budget, the device's well above it, is
    /// `402 budget` naming the plugin, and nothing is bought.
    #[test]
    fn a_buy_past_the_plugins_budget_is_refused_naming_it() {
        let buying = Buying::new(rust_decimal::Decimal::new(10, 2));
        let (status, body) = buying.buy(false);
        assert_eq!((status, &body["error"]), (402, &json!("budget")), "{body}");
        assert_eq!(
            body["reason"],
            "the data budget of gex refuses $0.25, $0 spent of $0.1; raise it in Taji's window: \
             Plugins",
            "{body}"
        );
        assert_eq!(buying.paid_pulls(), []);
    }

    /// A buy and a quote inside a call on a Desk the kernel holds with no
    /// directory, as on a stateless or snapshot boot, are `404 desk`, as
    /// `POST /fetch` answers a `desk_id` it cannot find (W0-6, as built),
    /// and nothing is bought.
    #[test]
    fn a_buy_on_a_desk_with_no_directory_is_404_desk() {
        let buying = Buying::new(rust_decimal::Decimal::ONE);
        for dry_run in [false, true] {
            let (status, body) = buying.buy_under(None, dry_run);
            assert_eq!(
                (status, &body["error"]),
                (404, &json!("desk")),
                "dry_run {dry_run}: {body}"
            );
        }
        assert_eq!(buying.paid_pulls(), []);
    }

    /// A quote inside a call answers the price and reserves nothing: no pull,
    /// no spend, and a buy at exactly the budget passes after it.
    #[test]
    fn a_dry_run_inside_a_call_quotes_and_reserves_nothing() {
        let buying = Buying::new(taji_trading::hub::fake::FAKE_COST);
        let (status, quote) = buying.buy(true);
        assert_eq!(status, 200, "{quote}");
        assert_eq!(quote["cost_usd"], json!("0.25"), "{quote}");
        assert_eq!(buying.paid_pulls(), []);
        assert_eq!(buying.store.spend_of("gex"), rust_decimal::Decimal::ZERO);
        let (status, body) = buying.buy(false);
        assert_eq!(status, 200, "{body}");
    }

    /// The span a buy bought is the next scan's rows, where before it was
    /// the scan's `missing` entry.
    #[test]
    fn a_bought_span_is_seen_by_the_next_scan() {
        use taji_trading::hub::fake::MINUTE;
        let buying = Buying::new(rust_decimal::Decimal::ONE);
        let body = json!({ "product": "bars", "symbols": ["future:ESZ26"], "at": MINUTE + 3_599,
            "from": MINUTE, "timeframe": "1m", "provider": "databento" });
        let scanned =
            || scan_pages(&buying.runtime, &buying.asks.scan, body.clone()).expect("a scan");
        let before = scanned();
        assert!(
            matches!(before.as_slice(), [Ok(taji_host::Scanned::Missing(_))]),
            "{before:?}"
        );
        let (status, bought) = buying.buy(false);
        assert_eq!(status, 200, "{bought}");
        let after = parts(scanned());
        assert_eq!(after.len(), 1, "{after:?}");
        assert!(after[0].count > 0, "{:?}", after[0]);
    }

    /// A desks dir holding one Desk, and that Desk's id and directory.
    fn one_desk() -> (tempfile::TempDir, String, std::path::PathBuf) {
        let desks = tempfile::tempdir().unwrap();
        let desk = taji_pane_layout::Desk::new(taji_pane_layout::PaneLayout::create());
        let dir = crate::desks_dir::create(desks.path(), &desk).expect("the desk");
        std::fs::create_dir_all(dir.join(crate::desks_dir::DOCUMENTS)).unwrap();
        (desks, desk.id.to_string(), dir)
    }

    /// `(status, body)` of a plugin's read of `name` on `desk`.
    fn read_document(desks: Option<&std::path::Path>, desk: &str, name: &str) -> (u16, Value) {
        let reply = super::documented(desks, desk, name);
        (reply.status, serde_json::from_slice(&reply.body).unwrap())
    }

    /// A document of a Desk the desks dir does not hold, or of no desks dir
    /// at all, is `404 desk`, and a name the Desk does not list `404
    /// not_found`; a listed one is its bytes and their sha256.
    #[test]
    fn a_document_of_an_unknown_desk_is_404() {
        let (desks, desk, dir) = one_desk();
        std::fs::write(dir.join("documents/plan.md"), b"buy the open").unwrap();
        let other = taji_types::DeskId::new().to_string();
        for (desks, desk) in [(Some(desks.path()), other.as_str()), (None, desk.as_str())] {
            let (status, body) = read_document(desks, desk, "plan.md");
            assert_eq!((status, &body["error"]), (404, &json!("desk")), "{body}");
        }
        let at = Some(desks.path());
        for name in ["gone.md", "../desk.json", "", "."] {
            let (status, body) = read_document(at, &desk, name);
            assert_eq!(
                (status, &body["error"]),
                (404, &json!("not_found")),
                "{name}: {body}"
            );
        }
        let (status, body) = read_document(at, &desk, "plan.md");
        assert_eq!(status, 200, "{body}");
        assert_eq!(
            body,
            json!({ "name": "plan.md", "sha256": crate::install::sha256(b"buy the open"),
                "bytes_b64": base64::engine::general_purpose::STANDARD.encode(b"buy the open") })
        );
    }

    /// A process's `document` reads the desks root the kernel booted with,
    /// never another: a Desk under it is read, and with no root, as on a
    /// snapshot boot or a stateless one, every Desk is `404 desk`.
    #[test]
    fn a_process_document_reads_the_kernels_own_desks_root() {
        let (desks, desk, dir) = one_desk();
        std::fs::write(dir.join("documents/plan.md"), b"buy the open").unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let read = |root: Option<std::path::PathBuf>| {
            let document = process_asks(Wired::default(), root, Arc::new(Vec::new)).document;
            let (status, _, body) = runtime.block_on(document(desk.clone(), "plan.md".into()));
            (status, serde_json::from_slice::<Value>(&body).unwrap())
        };
        let (status, body) = read(Some(desks.path().to_path_buf()));
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["name"], json!("plan.md"));
        let (status, body) = read(None);
        assert_eq!((status, &body["error"]), (404, &json!("desk")), "{body}");
    }

    /// A process's hello lists the registry's desks as they stand when it
    /// greets: those seeded, then each made or deleted since.
    #[test]
    fn a_process_hello_lists_the_registrys_desks() {
        let registry = crate::plugin::Registry::default();
        registry.seed(["D1".to_string()]);
        let asks = process_asks(Wired::default(), None, registry.listed());
        assert_eq!((asks.desks)(), ["D1"]);
        registry.desk(&taji_plugin::DeskMove::Made("D2".into()));
        registry.desk(&taji_plugin::DeskMove::Deleted("D1".into()));
        assert_eq!((asks.desks)(), ["D2"]);
    }

    /// A process's hello says records are kept only where the kernel booted
    /// with a desks root: on a snapshot or stateless boot, a desk's folder an
    /// earlier boot made is not its records.
    #[test]
    fn a_process_hears_records_are_kept_only_with_a_desks_root() {
        let (desks, _, _) = one_desk();
        for (root, kept) in [(Some(desks.path().to_path_buf()), true), (None, false)] {
            assert_eq!(
                process_asks(Wired::default(), root, Arc::new(Vec::new)).records,
                kept
            );
        }
    }

    /// A document past 1 MiB, one added by hand, is `413 too_large`; one of
    /// 1 MiB is read whole.
    #[test]
    fn a_document_past_1_mib_is_refused() {
        let (desks, desk, dir) = one_desk();
        std::fs::write(dir.join("documents/full.bin"), vec![7; 1 << 20]).unwrap();
        std::fs::write(dir.join("documents/past.bin"), vec![7; (1 << 20) + 1]).unwrap();
        let at = Some(desks.path());
        let (status, body) = read_document(at, &desk, "past.bin");
        assert_eq!(
            (status, &body["error"]),
            (413, &json!("too_large")),
            "{body}"
        );
        let (status, body) = read_document(at, &desk, "full.bin");
        assert_eq!(status, 200, "{}", body["error"]);
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(body["bytes_b64"].as_str().unwrap())
            .unwrap();
        assert_eq!(bytes.len(), 1 << 20);
    }

    /// A buy is answered only once every store write queued before its
    /// answer has landed: while the store's writer is held, a chain buy,
    /// which `POST /fetch` answers without waiting on the writer, is not.
    #[test]
    fn a_buy_is_answered_once_the_store_has_settled() {
        use taji_trading::hub::fake::{hold_writer, metered_chains_hub, store};
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (_tmp, store) = store();
        let (hub, _source, _p) = {
            let _in = runtime.enter();
            metered_chains_hub(&store)
        };
        let (desks, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let desk = taji_pane_layout::Desk::new(taji_pane_layout::PaneLayout::create());
        crate::desks_dir::create(desks.path(), &desk).expect("the desk");
        crate::data::budget::set_device_at(state.path(), rust_decimal::Decimal::TEN)
            .expect("a device budget");
        crate::plugin::budget::set(state.path(), "gex", rust_decimal::Decimal::TEN)
            .expect("its budget");
        let ask = taji_host::BuyAsk {
            plugin: "gex".into(),
            desk: desk.id.to_string(),
            product: "chains".into(),
            query: json!({ "symbols": "equity:SPY" })
                .as_object()
                .unwrap()
                .clone(),
            dry_run: false,
        };
        let writer = hold_writer(&store);
        let (done, answered) = std::sync::mpsc::channel();
        std::thread::scope(|s| {
            s.spawn(|| {
                let reply = super::bought(
                    &ask,
                    &store,
                    Some(desks.path()),
                    state.path(),
                    taji_types::clock::now().as_second(),
                    hub.as_ref(),
                );
                done.send(reply).expect("the test waits");
            });
            assert!(
                answered.recv_timeout(Duration::from_millis(300)).is_err(),
                "answered while a store write queued before it was unlanded"
            );
            drop(writer);
            let reply = answered.recv_timeout(HANG).expect("answered once landed");
            assert_eq!(
                reply.status,
                200,
                "{}",
                String::from_utf8_lossy(&reply.body)
            );
        });
    }

    /// A history refusal ends the scan as the wire's read refuses it; a
    /// version moving through every read is `409 moving`, an unstamped part
    /// `500 unstamped`.
    #[test]
    fn a_scan_ends_with_its_historys_refusal() {
        let ended = |error| {
            let refused = super::scanned(Err(error)).expect_err("a refusal");
            (refused.status, refused.error)
        };
        let bad = taji_brokerage::read::ReadError::BadAsk {
            reason: "no quotes".into(),
        };
        assert_eq!(ended(HistoryError::Read(bad)), (400, "bad_ask".into()));
        let moving = HistoryError::Moving {
            datasets: vec!["chains:alpaca:equity:SPY".into()],
            reads: 3,
        };
        assert_eq!(ended(moving), (409, "moving".into()));
        let unstamped = HistoryError::Unstamped {
            reason: "a part of no symbol".into(),
        };
        assert_eq!(ended(unstamped), (500, "unstamped".into()));
    }

    /// A scan pins a provider word alone: an account handle, linked or not,
    /// is refused as a word naming no provider is, naming only the providers,
    /// so its answer never tells a plugin which accounts are linked.
    #[test]
    fn a_scan_pinning_an_account_handle_is_refused_as_an_unknown_word() {
        let pinned = |word: &str| {
            history_ask(&json!({ "product": "bars", "symbols": ["equity:AAPL"],
                "at": SNAPSHOT, "timeframe": "D", "provider": word }))
        };
        let alpaca = taji_alpaca::provider();
        let ask = pinned("alpaca").expect("a provider word");
        assert_eq!(ask.provider, Some(alpaca));
        let refused = |word: &str| {
            let r = pinned(word).expect_err(word);
            (r.status, r.error, r.reason.replace(word, "<word>"))
        };
        let unknown = refused("nonesuch");
        assert_eq!((unknown.0, unknown.1.as_str()), (400, "bad_ask"));
        assert!(!unknown.2.contains("account"), "{}", unknown.2);
        for handle in ["alpaca_live_1234", "alpaca_paper_0000", "taji_sim"] {
            assert_eq!(refused(handle), unknown, "{handle}");
        }
    }

    /// `held` asked `body` of `asks`, its answer or refusal.
    fn held_answer(
        runtime: &tokio::runtime::Runtime,
        asks: &taji_host::Asks,
        body: Value,
    ) -> Result<Value, taji_plugin::Refusal> {
        runtime.block_on((asks.held)(body))
    }

    /// The datasets and versions the first part of `body`'s scan read.
    fn stamps(
        runtime: &tokio::runtime::Runtime,
        hub: &Arc<taji_trading::hub::Hub>,
        body: &Value,
    ) -> Vec<taji_trading::hub::history::Stamp> {
        let ask = history_ask(body).expect("a scan");
        let page = runtime.block_on(async { hub.history(ask).next().await });
        page.expect("a page").expect("a part").read
    }

    /// SPY's chain held on two New York days is one row naming each day and
    /// its dataset as a scan of it stamps it, but no version: until a stamp
    /// promises "same stamp, same rows", nothing shows one to a plugin (W0-3).
    #[test]
    fn held_names_each_chain_day_and_no_version() {
        use taji_trading::hub::fake::{DAY, store};
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (_tmp, store) = store();
        hold_chain(&store, SNAPSHOT);
        hold_chain(&store, SNAPSHOT + 3_600);
        hold_chain(&store, SNAPSHOT + DAY);
        let (asks, hub) = asks_of(&runtime, &store);
        let chains = json!({ "product": "chains", "symbols": ["equity:SPY"] });
        let held = held_answer(&runtime, &asks, chains.clone()).expect("held");
        let [row] = held["rows"].as_array().expect("rows").as_slice() else {
            panic!("one row: {held}");
        };
        // 2026-10-08 00:00 in New York, EDT.
        let day = SNAPSHOT - 14 * 3_600 - 1_800 + 4 * 3_600;
        assert_eq!(
            (
                &row["symbol"],
                &row["provider"],
                &row["timeframe"],
                &row["spans"]
            ),
            (
                &json!("equity:SPY"),
                &json!("alpaca"),
                &json!(null),
                &json!([
                    { "from": day, "to": day + DAY, "session": null },
                    { "from": day + DAY, "to": day + 2 * DAY, "session": null },
                ])
            )
        );
        assert_eq!(row.get("version"), None, "a held row named a version");
        let scanned = json!({ "product": "chains", "symbols": ["equity:SPY"],
            "at": SNAPSHOT + DAY + 600, "from": SNAPSHOT - 10, "provider": "alpaca" });
        let [stamp] = stamps(&runtime, &hub, &scanned)
            .try_into()
            .expect("one stamp");
        assert_eq!(row["dataset"], json!(stamp.dataset));
        hold_chain(&store, SNAPSHOT + 2 * DAY);
        let again = held_answer(&runtime, &asks, chains).expect("held");
        let row = &again["rows"][0];
        assert_eq!(row["dataset"], json!(stamp.dataset));
        assert_eq!(row.get("version"), None, "a held row named a version");
        assert_eq!(row["spans"].as_array().map(Vec::len), Some(3));
    }

    /// A bars series held at a tier its timeframe would not read today (a
    /// CME crypto future's 5m, which reads 1m) is named by the dataset the
    /// store holds it as.
    #[test]
    fn held_names_a_bars_series_by_the_dataset_it_is_held_as() {
        use taji_brokerage::{InstrumentClass, Interval};
        use taji_trading::hub::fake::{D0, minute_at, seed_symbol, store};
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (_tmp, store) = store();
        let rows: Vec<OHLCV> = (0..3).map(|i| minute_at(D0 + i * 300, 1.0)).collect();
        seed_symbol(
            &store,
            ("BTCZ26", InstrumentClass::Future),
            Interval::FiveMinute,
            &rows,
            D0 + 900,
        );
        let [stored] = taji_trading::hub::store::list_product(&store.root, "bars")
            .try_into()
            .expect("one bars dataset");
        let (asks, _hub) = asks_of(&runtime, &store);
        let bars = held_answer(&runtime, &asks, json!({ "product": "bars" })).expect("held");
        let [row] = bars["rows"].as_array().expect("rows").as_slice() else {
            panic!("one row: {bars}");
        };
        assert_eq!(
            (&row["timeframe"], &row["dataset"]),
            (&json!("5m"), &json!(stored.id))
        );
    }

    /// A bars series is named by the dataset a scan of it stamps; each
    /// `series:` registration is a row of its own, `series:<name>@<N>`
    /// asking one; an item of another product, or another product, is
    /// `400 bad_ask`.
    #[test]
    fn held_names_bars_and_each_series_registration() {
        use taji_trading::hub::fake::{D0, DAY, edge_series, seed_aapl, store};
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (_tmp, store) = store();
        seed_aapl(&store);
        edge_series(&store);
        register_edge(&store, 2, D0 + 20 * DAY);
        let (asks, hub) = asks_of(&runtime, &store);
        let bars = held_answer(&runtime, &asks, json!({ "product": "bars" })).expect("held");
        let [row] = bars["rows"].as_array().expect("rows").as_slice() else {
            panic!("one row: {bars}");
        };
        let scanned = json!({ "product": "bars", "symbols": ["equity:AAPL"],
            "at": D0 + 9 * DAY + 21 * 3_600 - 1, "from": D0, "timeframe": "D", "provider": "alpaca" });
        let [stamp] = stamps(&runtime, &hub, &scanned)
            .try_into()
            .expect("one stamp");
        assert_eq!(
            (&row["dataset"], &row["timeframe"], row.get("version")),
            (&json!(stamp.dataset), &json!("D"), None)
        );
        let series = |symbols: Value| {
            let held = held_answer(
                &runtime,
                &asks,
                json!({ "product": "series", "symbols": symbols }),
            );
            let held = held.expect("held");
            (held["rows"].as_array().expect("rows").iter())
                .map(|row| (row["symbol"].to_string(), row["dataset"].to_string()))
                .collect::<BTreeSet<_>>()
        };
        let named = |n: u32| {
            let id = json!(format!("series:edge@{n}")).to_string();
            (id.clone(), id)
        };
        assert_eq!(series(json!([])), [named(1), named(2)].into());
        assert_eq!(series(json!(["series:edge"])), [named(1), named(2)].into());
        assert_eq!(series(json!(["series:edge@2"])), [named(2)].into());
        let edge = held_answer(
            &runtime,
            &asks,
            json!({ "product": "series",
            "symbols": ["series:edge@2"] }),
        )
        .expect("held");
        let row = &edge["rows"][0];
        assert_eq!(
            (
                &row["provider"],
                &row["spans"][0]["from"],
                row.get("version")
            ),
            (&json!(null), &json!(D0), None)
        );
        for body in [
            json!({ "product": "series", "symbols": ["equity:AAPL"] }),
            json!({ "product": "bars", "symbols": ["series:edge"] }),
            json!({ "product": "quotes" }),
            json!({ "product": "bars", "at": D0 }),
        ] {
            let refused = held_answer(&runtime, &asks, body.clone()).expect_err("refused");
            assert_eq!(
                (refused.status, refused.error.as_str()),
                (400, "bad_ask"),
                "{body}"
            );
        }
    }

    /// Twenty underlyings' chains, a snapshot a session day for 20 days,
    /// scanned as of just past the last: the seconds it takes, printed.
    #[test]
    fn a_twenty_symbol_scan_prints_its_seconds() {
        use taji_trading::hub::fake::{DAY, store};
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (_tmp, store) = store();
        let underlyings: Vec<String> = (0..20).map(|i| format!("U{i:02}")).collect();
        let days: Vec<i64> = (0..28)
            .map(|d| SNAPSHOT + d * DAY)
            .filter(|t| {
                let day = jiff::Timestamp::from_second(*t).unwrap();
                let weekday = day.in_tz("UTC").unwrap().weekday();
                !matches!(
                    weekday,
                    jiff::civil::Weekday::Saturday | jiff::civil::Weekday::Sunday
                )
            })
            .take(20)
            .collect();
        for underlying in &underlyings {
            let item: Subject = format!("equity:{underlying}").parse().unwrap();
            for &at in &days {
                let rows = (0..50)
                    .map(|k| {
                        let contract = format!("{underlying}261120C{:05}000", 400 + k);
                        taji_brokerage::chain::ChainRow::listing(underlying, &contract)
                            .expect("an option")
                    })
                    .collect();
                let chain = taji_brokerage::chain::Chain {
                    underlying: underlying.clone(),
                    provider: taji_alpaca::provider(),
                    spot: Some(rust_decimal::Decimal::new(500, 0)),
                    ts: jiff::Timestamp::from_second(at).unwrap(),
                    expiries: Vec::new(),
                    rows,
                    warnings: Vec::new(),
                    feed: None,
                };
                store.put_chain(&chain, &item).expect("a chain");
            }
        }
        let (scan, _hub) = scan_of(&runtime, &store);
        let at = days.last().unwrap() + 600;
        let symbols: Vec<String> = underlyings.iter().map(|u| format!("equity:{u}")).collect();
        let body = json!({ "product": "chains", "symbols": symbols, "at": at,
            "from": SNAPSHOT - 10, "provider": "alpaca" });
        let started = std::time::Instant::now();
        let read = parts(scan_pages(&runtime, &scan, body).expect("a scan"));
        let rows: usize = read.iter().map(|part| part.count).sum();
        println!(
            "a twenty-symbol chains scan: {} parts, {rows} rows in {:.2} s",
            read.len(),
            started.elapsed().as_secs_f64()
        );
        assert_eq!(read.len(), underlyings.len() * days.len());
    }

    #[test]
    fn the_accept_key_is_rfc_6455s() {
        assert_eq!(
            accept("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }

    #[test]
    fn a_foreign_origin_is_403_before_any_101_and_the_pages_own_is_upgraded() {
        let addr = quiet();
        match dial(addr, Some("http://evil.example")) {
            Err(status) => assert_eq!(status, 403),
            Ok(_) => panic!("a 403, not a 101"),
        }
        for origin in [
            format!("http://127.0.0.1:{}", addr.port()),
            format!("http://localhost:{}", addr.port()),
        ] {
            assert!(dial(addr, Some(&origin)).is_ok(), "{origin}");
        }
        assert!(!origin_ok(Some("http://127.0.0.1:1"), addr.port()));
    }

    #[test]
    fn a_wrong_token_is_closed_4401() {
        let addr = quiet();
        let mut wrong = dial(addr, None).unwrap();
        wrong
            .send(Message::text(
                json!({ "type": "auth", "token": "nope" }).to_string(),
            ))
            .unwrap();
        assert_eq!(closed(&mut wrong), (4401, "unauthorized".into()));
        // The token's length, which the compare's time must not tell apart.
        let mut same_length = dial(addr, None).unwrap();
        same_length
            .send(Message::text(
                json!({ "type": "auth", "token": "test-tokem" }).to_string(),
            ))
            .unwrap();
        assert_eq!(closed(&mut same_length), (4401, "unauthorized".into()));
    }

    /// The token is read first: a good one whose message the kernel does not
    /// read is closed 4400 naming what is wrong, a bad one 4401 whatever else
    /// it says.
    #[test]
    fn a_good_token_with_a_wrong_member_is_closed_4400_naming_it() {
        let addr = quiet();
        let closes = |auth: Value| {
            let mut socket = dial(addr, None).unwrap();
            socket.send(Message::text(auth.to_string())).unwrap();
            closed(&mut socket)
        };
        let long = "m".repeat(200);
        for (member, value, named) in [
            ("sinse", json!(4), "unknown field `sinse`"),
            ("since", json!("4"), "invalid type"),
            ("api", json!("0.99.0"), "0.99.0"),
            ("api", json!("newest"), "newest"),
            ("type", json!("stream"), "stream"),
            (long.as_str(), json!(1), "unknown field `mmm"),
        ] {
            let mut auth = json!({ "type": "auth", "token": TOKEN });
            auth[member] = value;
            let (code, reason) = closes(auth.clone());
            assert_eq!(code, 4400, "{auth}: {reason}");
            assert!(reason.contains(named), "{auth}: {reason}");
            auth["token"] = json!("nope");
            assert_eq!(closes(auth), (4401, "unauthorized".into()));
        }
        let mut socket = dial(addr, None).unwrap();
        let auth = json!({ "type": "auth", "token": TOKEN, "api": super::super::routes::API });
        socket.send(Message::text(auth.to_string())).unwrap();
        assert_eq!(next(&mut socket)["type"], "hello");
    }

    /// A socket that sends nothing within `within` is closed 4401, not before.
    #[tokio::test]
    async fn a_late_first_message_is_closed_4401() {
        const WITHIN: Duration = Duration::from_millis(200);
        let (mut server, mut client) = socket_pair().await;
        // Before the socket is served, so before its timer starts.
        let opened = std::time::Instant::now();
        let task = tokio::spawn(async move {
            super::authed(&mut server, &tokens(), &Door::Local, WITHIN)
                .await
                .is_none()
        });
        let Some(Ok(Message::Close(Some(close)))) = client.next().await else {
            panic!("a close frame");
        };
        assert!(
            opened.elapsed() >= WITHIN,
            "no close before its wait: {:?}",
            opened.elapsed()
        );
        assert_eq!(
            (u16::from(close.code), &*close.reason),
            (4401, "unauthorized")
        );
        // Answers the close, so the server's closing handshake ends at once.
        assert!(client.next().await.is_none());
        assert!(task.await.unwrap(), "no auth");
    }

    /// `/ws/market` takes the token on the upgrade as an HTTP route does:
    /// right needs no auth message, wrong is 401 before any 101.
    #[test]
    fn market_takes_the_header_token() {
        let changes = Stamper::booted();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        super::super::serve(
            listener,
            tokens(),
            "/nonexistent/taji-wire-tests".into(),
            Arc::new(crate::plugin::Registry::default()),
            || false,
            |_| Reply::json(200, &json!({})),
            |_, _| {},
            changes.clone(),
            crate::wire::events::Events::new(changes.clone()),
            Default::default(),
            Arc::new(super::super::agents::Agents::boot(std::path::Path::new(
                "/nonexistent/taji-wire-tests",
            ))),
            Subscriber::none(),
            views::Host::new(
                Vec::new,
                crate::views::tests::unlinked(),
                changes.clone(),
                runtime(),
            ),
            runtime(),
        );
        let mut market = dial_with(addr, "/ws/market", None, Some(TOKEN)).unwrap();
        assert_eq!(
            market_next(&mut market),
            json!({ "type": "hello", "seq": 0 })
        );
        assert_eq!(
            dial_with(addr, "/ws/market", None, Some("nope")).err(),
            Some(401)
        );
    }

    #[test]
    fn hello_then_each_change_numbered() {
        let changes = Stamper::booted();
        let (mut socket, boot) = begun(wire(|_| Reply::json(200, &json!({})), changes.clone()));
        let _ = changes.send(ModelEvent::Changed {
            path: "trading/taji_sim/orders".into(),
        });
        let _ = changes.send(ModelEvent::Link {
            record: "alpaca_paper".into(),
            err: Some("refused".into()),
        });
        assert_eq!(
            next(&mut socket),
            json!({ "type": "changed", "seq": boot + 1, "paths": [{ "path": "trading/taji_sim/orders" }] })
        );
        assert_eq!(
            next(&mut socket),
            json!({ "type": "failed", "seq": boot + 2, "path": "link", "err": "refused", "record": "alpaca_paper" })
        );
    }

    /// `/ws/live` alone over `live`, one socket per connection.
    fn live_wire(live: Live) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let rt = runtime();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let stream = stream.unwrap();
                let request =
                    read_request(&mut std::io::BufReader::new(&stream), &Door::Local, |_| {
                        true
                    })
                    .unwrap()
                    .unwrap();
                let (token, live) = (Arc::new(tokens()), live.clone());
                upgrade(stream, &request.ws_key.unwrap(), &rt, None, move |socket| {
                    Box::pin(super::live(
                        socket,
                        token,
                        Door::Local,
                        live,
                        Arc::new(|_, _| {}),
                    ))
                });
            }
        });
        addr
    }

    /// An authed `/ws/live` socket and its `hello`'s `seq`, the counter then.
    fn begun(addr: SocketAddr) -> (Client, u64) {
        let mut socket = dial(addr, None).unwrap();
        let auth = json!({ "type": "auth", "token": TOKEN });
        socket.send(Message::text(auth.to_string())).unwrap();
        live_conforms("client", &auth);
        let hello = next(&mut socket);
        live_conforms("kernel", &hello);
        (socket, hello["seq"].as_u64().unwrap())
    }

    /// A `/ws/live` socket whose auth carries `since`, and its `hello`.
    fn resumed(addr: SocketAddr, since: u64) -> (Client, Value) {
        let mut socket = dial(addr, None).unwrap();
        let auth = json!({ "type": "auth", "token": TOKEN, "since": since });
        socket.send(Message::text(auth.to_string())).unwrap();
        live_conforms("client", &auth);
        let mut hello = next(&mut socket);
        live_conforms("kernel", &hello);
        hello.as_object_mut().unwrap().remove("client");
        (socket, hello)
    }

    fn changed(path: &str) -> ModelEvent {
        ModelEvent::Changed { path: path.into() }
    }

    /// Frames until one whose `seq` reaches `seq`, each `seq` above the last.
    fn through(socket: &mut Client, seq: u64) -> Vec<Value> {
        let mut heard: Vec<Value> = Vec::new();
        while heard
            .last()
            .is_none_or(|last| last["seq"].as_u64().unwrap() < seq)
        {
            let frame = next(socket);
            if let Some(last) = heard.last() {
                assert!(
                    frame["seq"].as_u64() > last["seq"].as_u64(),
                    "{last} then {frame}"
                );
            }
            heard.push(frame);
        }
        heard
    }

    /// The paths of `frames`' envelopes, in order.
    fn paths(frames: &[Value]) -> Vec<Value> {
        frames
            .iter()
            .flat_map(|frame| frame["paths"].as_array().cloned().unwrap_or_default())
            .collect()
    }

    /// A burst on one path is that path once in each envelope that carries
    /// it; how many envelopes is the drain's pace (`rows_inside_one_frame_drain_as_one`).
    #[test]
    fn a_burst_on_one_path_frames_that_path_alone() {
        let changes = Stamper::booted();
        let (mut socket, boot) = begun(wire(|_| Reply::json(200, &json!({})), changes.clone()));
        for _ in 0..100 {
            let _ = changes.send(changed("desk/d1/chart"));
        }
        let frames = through(&mut socket, boot + 100);
        assert!(
            (frames.iter()).all(|frame| frame["paths"] == json!([{ "path": "desk/d1/chart" }])),
            "{frames:?}"
        );
        // A change after the burst, heard next but for a `rate_limits`: nothing of the burst came after it.
        let marker = changes.send(changed("desk/d1/marker"));
        loop {
            let header = next(&mut socket);
            if header["seq"] == marker {
                break;
            }
            assert_eq!(header["type"], "rate_limits", "after the burst: {header}");
        }
    }

    /// A run of changes is one envelope flushed ahead of the frame that ends
    /// it, each path once at its newest place; `failed` and a link record
    /// are their own frames, in the order they came.
    #[test]
    fn failed_and_link_record_frames_never_merge_and_keep_their_order() {
        let mut unsent = Unsent::default();
        for (seq, event) in [
            changed("desk/a"),
            changed("desk/c"),
            ModelEvent::Failed {
                path: "desk/a".into(),
                err: "nope".into(),
            },
            changed("desk/a"),
            ModelEvent::Link {
                record: "alpaca_paper".into(),
                err: None,
            },
            changed("desk/b"),
        ]
        .into_iter()
        .enumerate()
        {
            unsent.hear(Stamped(seq as u64 + 2, event));
        }
        unsent.lagged(8);
        unsent.lagged(9);
        assert_eq!(
            headers(unsent.drain(&Small::default())),
            [
                json!({ "type": "changed", "seq": 3, "paths": [{ "path": "desk/c" }] }),
                json!({ "type": "failed", "seq": 4, "path": "desk/a", "err": "nope" }),
                json!({ "type": "changed", "seq": 5, "paths": [{ "path": "desk/a" }] }),
                json!({ "type": "changed", "seq": 6, "path": "link", "record": "alpaca_paper" }),
                json!({ "type": "changed", "seq": 7, "paths": [{ "path": "desk/b" }] }),
                json!({ "type": "lagged", "seq": 9 }),
            ]
        );
        assert!(unsent.drain(&Small::default()).is_empty(), "drained once");
    }

    /// A chart verb's 200 names its undo frame's `seq`: drained together the
    /// object's path rides that envelope, drained apart (the writer's timer
    /// fired between the two sends) the envelope at that `seq` holds only the
    /// undo, so the window waits on the refetch an earlier frame began.
    #[test]
    fn an_object_and_its_undo_drained_apart_are_two_envelopes() {
        let mut together = Unsent::default();
        together.hear(Stamped(7, changed("objects/o1")));
        together.hear(Stamped(8, changed("desk/d1/undo")));
        assert_eq!(
            headers(together.drain(&Small::default())),
            [
                json!({ "type": "changed", "seq": 8, "paths": [{ "path": "objects/o1" }, { "path": "desk/d1/undo" }] })
            ]
        );
        let mut apart = Unsent::default();
        apart.hear(Stamped(7, changed("objects/o1")));
        let first = apart.drain(&Small::default());
        apart.hear(Stamped(8, changed("desk/d1/undo")));
        assert_eq!(
            [headers(first), headers(apart.drain(&Small::default()))],
            [
                [json!({ "type": "changed", "seq": 7, "paths": [{ "path": "objects/o1" }] })],
                [json!({ "type": "changed", "seq": 8, "paths": [{ "path": "desk/d1/undo" }] })],
            ]
        );
    }

    /// Stamped changes that overrun a socket's receiver are a `lagged` frame
    /// on an open socket, and a `since` from before them is a resync.
    #[test]
    fn a_lagging_change_source_frames_lagged_and_stays_open() {
        let changes = Stamper::deep(1);
        let addr = wire(|_| Reply::json(200, &json!({})), changes.clone());
        let (mut socket, boot) = begun(addr);
        let mut end = boot;
        for at in 0..10_000 {
            end = changes.send(changed(&format!("ui/{at}")));
        }
        let burst = through(&mut socket, end);
        assert!(burst.iter().any(|frame| frame["type"] == "lagged"));
        // The receiver may still be a lag behind, so `after` is either heard or
        // stood for by a `lagged` at its own `seq`: the next frame either way.
        let after = changes.send(changed("after"));
        let frame = next(&mut socket);
        assert!(
            frame == json!({ "type": "changed", "seq": after, "paths": [{ "path": "after" }] })
                || frame == json!({ "type": "lagged", "seq": after }),
            "{frame}"
        );
        assert_eq!(resumed(addr, boot).1["resync"], true);
    }

    /// A lag resumes the receiver at the oldest change kept then, and the
    /// floor is the counter read after: a change stamped between leaves the
    /// receiver behind it, so it lags again having lost nothing past the
    /// floor, and frames no second `lagged`.
    #[tokio::test(start_paused = true)]
    async fn a_lag_that_loses_nothing_past_the_floor_frames_nothing() {
        use futures_util::FutureExt;
        let changes = Stamper::deep(1);
        let (mut frames, _) = Frames::opened(
            &Live::new(changes.clone(), Carried::default()),
            "test",
            None,
        );
        // Where the race leaves the receiver: at the first change, which the
        // second, counted in the floor, overwrote.
        let behind = changes.subscribe();
        changes.send(changed("a"));
        let floor = changes.send(changed("b"));
        assert_eq!(
            headers(frames.next().await),
            [json!({ "type": "lagged", "seq": floor })]
        );
        frames.changes = behind;
        assert!(frames.next().now_or_never().is_none(), "nothing due");
        let after = changes.send(changed("after"));
        assert_eq!(
            headers(frames.next().await),
            [json!({ "type": "changed", "seq": after, "paths": [{ "path": "after" }] })]
        );
    }

    /// A socket that falls past [`RING`] stamped frames behind frames
    /// `lagged` at the counter and hears on. Its task polls [`Frames::next`]
    /// only between sends, so a send that waits on a slow client is these
    /// frames left unpolled while the changes are stamped.
    #[tokio::test(start_paused = true)]
    async fn a_socket_behind_the_stamped_changes_frames_lagged_and_stays_open() {
        let changes = Stamper::booted();
        let (mut frames, hello) = Frames::opened(
            &Live::new(changes.clone(), Carried::default()),
            "test",
            None,
        );
        let boot = hello.seq;
        changes.send(changed("first"));
        assert_eq!(
            headers(frames.next().await),
            [json!({ "type": "changed", "seq": boot + 1, "paths": [{ "path": "first" }] })]
        );
        let behind = RING as u64 + 16;
        for at in 0..behind {
            changes.send(changed(&format!("desk/{at}")));
        }
        // The counter itself: the stamper lost nothing, and what the ring still kept is under it.
        assert_eq!(
            headers(frames.next().await),
            [json!({ "type": "lagged", "seq": boot + 1 + behind })]
        );
        changes.send(changed("after"));
        assert_eq!(
            headers(frames.next().await),
            [
                json!({ "type": "changed", "seq": boot + 2 + behind, "paths": [{ "path": "after" }] })
            ]
        );
    }

    /// No change reaches a receiver unstamped: the crate holds no channel
    /// of bare [`ModelEvent`]s, so every sender, on the loop or off it, is a
    /// [`Stamper`]'s. A property of the types, read here off the sources.
    #[test]
    fn no_event_is_sent_unstamped() {
        fn bare(dir: &std::path::Path, found: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    bare(&path, found);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    // Built here, so this file's own needles are not a hit.
                    let raw: Vec<String> = ["Sender<", "channel::<"]
                        .iter()
                        .flat_map(|of| {
                            ["", "taji_trading::"].map(|at| format!("{of}{at}ModelEvent>"))
                        })
                        .collect();
                    for (at, line) in text.lines().enumerate() {
                        let code = line.trim_start();
                        if !code.starts_with("//") && raw.iter().any(|raw| code.contains(raw)) {
                            found.push(format!("{}:{}", path.display(), at + 1));
                        }
                    }
                }
            }
        }
        let mut found = Vec::new();
        bare(
            &std::path::Path::new(crate::CRATE_DIR).join("src"),
            &mut found,
        );
        assert!(found.is_empty(), "an unstamped change channel: {found:?}");
    }

    #[test]
    fn seq_is_global_across_live_sockets_and_rises_per_socket() {
        let changes = Stamper::booted();
        let addr = wire(|_| Reply::json(200, &json!({})), changes.clone());
        let (mut first, boot) = begun(addr);
        let _ = changes.send(changed("desk/a"));
        through(&mut first, boot + 1);
        let (mut second, hello) = resumed(addr, boot + 1);
        assert_eq!(
            hello,
            json!({ "type": "hello", "seq": boot + 1, "paths": [] })
        );
        for path in ["desk/b", "desk/c", "desk/b"] {
            let _ = changes.send(changed(path));
        }
        for socket in [&mut first, &mut second] {
            // Where each socket's drains fall is its own; the numbers are the kernel's.
            let frames = through(socket, boot + 4);
            assert!(
                frames
                    .iter()
                    .all(|frame| frame["seq"].as_u64() > Some(boot + 1))
            );
            let mut heard: Vec<_> = paths(&frames)
                .into_iter()
                .map(|path| path["path"].clone())
                .collect();
            heard.dedup();
            assert!(
                matches!(heard.last(), Some(last) if last == "desk/b"),
                "{frames:?}"
            );
            assert!(heard.contains(&json!("desk/c")), "{frames:?}");
        }
    }

    #[test]
    fn a_reconnect_with_since_hears_the_distinct_paths_since() {
        let changes = Stamper::booted();
        let addr = wire(|_| Reply::json(200, &json!({})), changes.clone());
        let (mut socket, boot) = begun(addr);
        for path in ["desk/p", "desk/q", "desk/p", "desk/r"] {
            let _ = changes.send(changed(path));
        }
        through(&mut socket, boot + 4);
        assert_eq!(
            resumed(addr, boot + 1).1,
            json!({ "type": "hello", "seq": boot + 4, "paths": ["desk/q", "desk/p", "desk/r"] })
        );
        assert_eq!(
            resumed(addr, boot + 3).1,
            json!({ "type": "hello", "seq": boot + 4, "paths": ["desk/r"] })
        );
    }

    #[test]
    fn newest_is_a_kept_seq_no_later_frame_of_its_path_follows() {
        let changes = Stamper::booted();
        let first = changes.send(changed("desk/d1/undo"));
        let other = changes.send(changed("desk/d2/undo"));
        assert!(changes.newest(first) && changes.newest(other));
        let _ = changes.send(changed("desk/d1/undo"));
        assert!(!changes.newest(first), "a later frame of its path");
        assert!(changes.newest(other), "another path's frame does not count");
        assert!(!changes.newest(first - 1), "before the ring");
        assert!(!changes.newest(other + 10), "never stamped");
    }

    #[test]
    fn a_since_older_than_the_ring_is_a_resync() {
        let changes = Stamper::booted();
        let addr = wire(|_| Reply::json(200, &json!({})), changes.clone());
        let (mut socket, boot) = begun(addr);
        let sent = RING as u64 + 10;
        for at in 0..sent {
            let _ = changes.send(changed(&format!("desk/{at}")));
        }
        while next(&mut socket)["seq"].as_u64() < Some(boot + sent) {}
        assert_eq!(
            resumed(addr, boot + 9).1,
            json!({ "type": "hello", "seq": boot + sent, "resync": true })
        );
        let (_, kept) = resumed(addr, boot + 10);
        assert_eq!(
            kept["paths"].as_array().map(Vec::len),
            Some(RING),
            "the ring whole"
        );
    }

    #[test]
    fn a_since_newer_than_the_current_seq_is_a_resync() {
        let addr = quiet();
        let (_, boot) = begun(addr);
        let (_, hello) = resumed(addr, boot + 5);
        assert_eq!(
            hello,
            json!({ "type": "hello", "seq": boot, "resync": true })
        );
    }

    /// A client from a previous run of the kernel on the same port, whose
    /// `since` is under the counter of a run that has framed more.
    #[test]
    fn a_since_from_a_previous_run_is_a_resync() {
        let before = Stamper::booted_at(1_800_000_000_000_000);
        let (mut socket, boot) = begun(wire(|_| Reply::json(200, &json!({})), before.clone()));
        let _ = before.send(changed("desk/a"));
        through(&mut socket, boot + 1);
        let now = Stamper::booted_at(1_800_000_000_001_000);
        let addr = wire(|_| Reply::json(200, &json!({})), now.clone());
        let (mut socket, booted) = begun(addr);
        for at in 0..10 {
            let _ = now.send(changed(&format!("desk/{at}")));
        }
        through(&mut socket, booted + 10);
        assert!(booted > boot + 1, "{booted} after {boot}");
        assert_eq!(resumed(addr, boot + 1).1["resync"], true);
    }

    /// Sockets opening while changes stream each hear every change after
    /// their `hello`'s `seq` once, and none at or before it.
    #[test]
    fn an_event_sent_between_subscribe_and_hello_is_heard_exactly_once() {
        const SENT: u64 = 3000;
        const SOCKETS: u64 = 10;
        let changes = Stamper::booted();
        let addr = wire(|_| Reply::json(200, &json!({})), changes.clone());
        let (_, boot) = begun(addr);
        // Each batch streams while the next socket opens, and the next waits
        // on its hello: every socket opens mid-stream, however loaded the box.
        let (opened, hellos) = std::sync::mpsc::channel();
        let producer = std::thread::spawn({
            let changes = changes.clone();
            move || {
                for at in 1..=SENT {
                    // Path `at` is stamped `boot + at`: nothing else sends here.
                    let _ = changes.send(changed(&format!("e/{at}")));
                    if at % (SENT / SOCKETS) == 0 {
                        hellos.recv().unwrap();
                    }
                }
            }
        });
        let mut sockets = Vec::new();
        for _ in 0..SOCKETS {
            sockets.push(resumed(addr, boot));
            opened.send(()).unwrap();
        }
        producer.join().unwrap();
        for (mut socket, hello) in sockets {
            let from = hello["seq"].as_u64().unwrap() - boot;
            let mut heard = Vec::new();
            while heard.last().is_none_or(|last| *last < SENT) && from < SENT {
                for path in next(&mut socket)["paths"].as_array().unwrap() {
                    let at: u64 = path["path"].as_str().unwrap()[2..].parse().unwrap();
                    heard.push(at);
                }
            }
            let first = heard.first().copied();
            assert!(
                heard == (from + 1..=SENT).collect::<Vec<_>>(),
                "after hello seq {from}: {} heard, the first {first:?}",
                heard.len()
            );
        }
    }

    #[test]
    fn a_filled_cell_s_link_path_carries_value_and_node() {
        let changes = Stamper::booted();
        let link = json!({ "rows": [{ "id": "taji_sim", "state": "bound" }] });
        let ui = json!({ "display_tz": "exchange", "stage": null });
        let small = Arc::new(Mutex::new(Small {
            link: Some((0, link.clone())),
            ui: Some(ui.clone()),
            generation: 0,
        }));
        let live = Live::new(changes.clone(), small.clone());
        let (mut socket, boot) = begun(live_wire(live));
        for path in ["primed", "link", "ui/stage", "ui/active", "desk/d1"] {
            let _ = changes.send(changed(path));
        }
        assert_eq!(
            paths(&through(&mut socket, boot + 5)),
            [
                json!({ "path": "primed" }),
                json!({ "path": "link", "node": "link", "value": link }),
                json!({ "path": "ui/stage", "node": "ui", "value": ui }),
                json!({ "path": "ui/active" }),
                json!({ "path": "desk/d1" }),
            ]
        );
        // A writer off the loop since: the composed `link` is stale.
        small.lock().unwrap().generation = 1;
        let _ = changes.send(changed("link"));
        assert_eq!(next(&mut socket)["paths"], json!([{ "path": "link" }]));
        // Past the cut, the path alone.
        small.lock().unwrap().link = Some((1, json!({ "rows": "x".repeat(CARRY_MAX) })));
        let _ = changes.send(changed("link"));
        assert_eq!(next(&mut socket)["paths"], json!([{ "path": "link" }]));
    }

    /// A socket over a hub hears its logins' rate scopes on the first tick, a
    /// per-process set once as `process`.
    #[test]
    fn a_live_socket_hears_rate_limits_off_the_hub() {
        let cache = tempfile::tempdir().expect("a cache");
        let mut sources = taji_trading::hub::Vendors::builtin().seat().0;
        sources.push(std::sync::Arc::new(
            taji_databento::source::Databento::default(),
        ));
        let store = taji_trading::hub::store::Store::new(cache.path().to_path_buf());
        let stream: std::sync::Arc<dyn taji_brokerage::traits::LiveStream> =
            taji_trading::hub::fake::FakeStream::new();
        let streams = vec![(taji_databento::provider(), stream)];
        let hub = taji_trading::hub::Hub::sourced(streams, sources, runtime(), store);
        let live = Live::new(Stamper::booted(), Carried::default()).limits(hub);
        let (mut socket, _) = begun(live_wire(live));
        let frame = rate_limits_frame(&mut socket);
        live_conforms("kernel", &frame);
        assert_eq!(frame["type"], "rate_limits", "{frame}");
        // Not a change: the counter stands above changes not yet framed, so a `seq` here would move a client's `since` past them.
        assert!(frame.get("seq").is_none(), "{frame}");
        let databento: Vec<_> = (frame["logins"].as_array().unwrap().iter())
            .filter(|row| row["provider"] == "databento")
            .collect();
        assert_eq!(databento.len(), 1, "{frame}");
        assert_eq!(databento[0]["login"], "process");
        assert_eq!(databento[0]["limits"].as_array().unwrap().len(), 6);
    }

    /// A connected server and client socket over loopback, past any upgrade.
    async fn socket_pair() -> (Socket, WebSocketStream<tokio::net::TcpStream>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (accepted, connected) =
            tokio::join!(listener.accept(), tokio::net::TcpStream::connect(addr),);
        let (server_stream, _) = accepted.unwrap();
        let server = WebSocketStream::from_raw_socket(
            Tcp {
                tcp: server_stream,
                ending: None,
            },
            Role::Server,
            None,
        )
        .await;
        let client = WebSocketStream::from_raw_socket(connected.unwrap(), Role::Client, None).await;
        (server, client)
    }

    /// A silent `/ws/live` socket hears a `beat` with no `seq` once its beat
    /// interval passes, and subsequent changes keep their numbered sequence.
    /// Real time on a short beat: paused time would auto-advance while the
    /// socket's I/O is pending.
    #[tokio::test]
    async fn a_live_socket_hears_a_beat_with_no_seq_after_its_interval_of_silence() {
        const BEAT: Duration = Duration::from_millis(200);
        let changes = Stamper::booted();
        let live = Live::new(changes.clone(), Carried::default());
        let (mut server, mut client) = socket_pair().await;
        // Before the socket is served, so before its beat timer starts.
        let opened = std::time::Instant::now();
        let task = tokio::spawn(async move {
            serve_live(&mut server, "test", None, &live, None, &Door::Local, BEAT).await;
        });
        let read_header = |message: Option<Result<Message, tungstenite::Error>>| {
            let Message::Binary(bytes) = message.unwrap().unwrap() else {
                panic!("expected binary frame");
            };
            let (header, arrow) = unframe(&bytes).unwrap();
            assert!(arrow.is_empty(), "no Arrow on /ws/live");
            live_conforms("kernel", &header);
            header
        };

        let hello = read_header(client.next().await);
        assert_eq!(hello["type"], "hello");
        let boot = hello["seq"].as_u64().unwrap();

        let beat = read_header(
            tokio::time::timeout(HANG, client.next())
                .await
                .expect("a beat"),
        );
        assert!(
            opened.elapsed() >= BEAT,
            "no beat before its interval: {:?}",
            opened.elapsed()
        );
        assert_eq!(beat, json!({ "type": "beat" }));
        assert!(beat.get("seq").is_none(), "{beat}");

        // A change after the beat keeps the numbered run undisturbed; on a
        // short beat, more beats may come first.
        let _ = changes.send(changed("ui"));
        let change = loop {
            let frame = read_header(
                tokio::time::timeout(HANG, client.next())
                    .await
                    .expect("change frame"),
            );
            if frame != json!({ "type": "beat" }) {
                break frame;
            }
        };
        assert_eq!(
            change,
            json!({ "type": "changed", "seq": boot + 1, "paths": [{ "path": "ui" }] })
        );
        task.abort();
    }

    /// Two `link` frames in one drain are one path carrying the cell's value
    /// at the drain, the newest the loop composed, never the first's.
    #[test]
    fn a_merged_link_frame_carries_the_newest_value() {
        let mut unsent = Unsent::default();
        for seq in [7, 8, 9] {
            let path = if seq == 8 { "desk/d1" } else { "link" };
            unsent.hear(Stamped(seq, changed(path)));
        }
        let newest = json!({ "rows": [{ "id": "taji_sim", "state": "bound" }] });
        let small = Small {
            link: Some((0, newest.clone())),
            ..Small::default()
        };
        assert_eq!(
            headers(unsent.drain(&small)),
            [json!({
                "type": "changed",
                "seq": 9,
                "paths": [
                    { "path": "desk/d1" },
                    { "path": "link", "node": "link", "value": newest },
                ],
            })]
        );
    }

    /// A switch written while the loop composes `link` leaves what it stores
    /// stale: its frame goes path-only, never the value composed before the write.
    #[test]
    fn a_link_composed_across_a_settings_switch_frames_path_only() {
        let small = Carried::default();
        carry_link(&small, || {
            small.lock().unwrap().generation += 1;
            json!({ "rows": [] })
        });
        let held = small.lock().unwrap();
        assert_eq!(
            to_wire(change("link".into(), &held)),
            json!({ "path": "link" })
        );
    }

    /// A socket opening is subscribed before it waits on the ring's lock, so
    /// a change stamped once the counter is read is never missed.
    #[test]
    fn a_live_socket_subscribes_before_it_reads_the_counter() {
        let changes = Stamper::booted();
        let live = Live::new(changes.clone(), Carried::default());
        let held = live.stamper.ring.lock().unwrap();
        let opener = std::thread::spawn({
            let live = live.clone();
            move || opened(&live, "c", None).2
        });
        until("the subscribe, before the counter's lock", || {
            live.stamper.stamped.receiver_count() > 0
        });
        let seq = held.seq;
        drop(held);
        assert_eq!(opener.join().unwrap(), seq);
    }

    #[test]
    fn an_unparseable_message_closes_4400() {
        let mut socket = authed(quiet());
        socket.send(Message::text("{")).unwrap();
        assert_eq!(closed(&mut socket).0, 4400);
    }

    /// Chats are `/ws/agent`'s alone.
    #[test]
    fn a_subscribe_on_ws_live_closes_4400() {
        let mut socket = authed(quiet());
        let ask = json!({ "type": "subscribe", "id": "c1", "agent": "s1" });
        socket.send(Message::text(ask.to_string())).unwrap();
        assert_eq!(closed(&mut socket), (4400, "unparseable".into()));
    }

    #[test]
    fn an_auth_message_over_64_kib_closes_4400() {
        let mut socket = dial(quiet(), None).unwrap();
        let auth = json!({ "type": "auth", "token": "x".repeat(CLIENT_MAX) });
        socket.send(Message::text(auth.to_string())).unwrap();
        assert_eq!(closed(&mut socket), (4400, "unparseable".into()));
    }

    #[cfg(unix)]
    #[test]
    fn a_chat_is_its_kept_frames_then_live_and_an_unknown_one_is_404_on_an_open_socket() {
        let (agent, _) = answering();
        let agent = Arc::new(agent);
        let session = started(&agent, &json!({ "agent": "claude", "desk": "d1" }));
        turn(&agent, &session, "one");
        let mut socket = chat_authed(chat_wire(agent.clone(), Stamper::booted()));
        let mut ask = |id: &str, session: &str| {
            chat_says(
                &mut socket,
                &json!({ "type": "subscribe", "id": id, "agent": session }),
            );
        };
        ask("x", "gone");
        ask("c1", &session);
        assert_eq!(
            chat_next(&mut socket),
            json!({ "type": "error", "seq": 1, "id": "x", "status": 404, "error": "session" })
        );
        let mut heard = |count: u64, from: u64| -> Vec<String> {
            (from..from + count)
                .map(|seq| {
                    let header = chat_next(&mut socket);
                    assert_eq!((&header["seq"], &header["id"]), (&json!(seq), &json!("c1")));
                    header["event"].as_str().unwrap().to_string()
                })
                .collect()
        };
        assert_eq!(heard(4, 2), ["prompt", "update", "done", "turn"], "kept");
        turn(&agent, &session, "two");
        assert_eq!(heard(1, 6), ["replayed"], "the end of what was kept");
        assert_eq!(heard(3, 7), ["prompt", "update", "done"], "live");
    }

    /// A chat client's frames are closed: a member they do not declare, or a
    /// `subscribe` with no `agent`, ends the socket.
    #[cfg(unix)]
    #[test]
    fn a_chat_ask_the_types_refuse_closes_4400() {
        let addr = chat_wire(Arc::new(answering().0), Stamper::booted());
        for ask in [
            json!({ "type": "subscribe", "id": "c1", "agent": "s1", "extra": 1 }),
            json!({ "type": "subscribe", "id": "c1" }),
            json!({ "type": "unsubscribe", "id": "c1", "agent": "s1" }),
        ] {
            let mut socket = chat_authed(addr);
            socket.send(Message::text(ask.to_string())).unwrap();
            assert_eq!(closed(&mut socket), (4400, "unparseable".into()), "{ask}");
        }
    }

    /// A agent lag closes `/ws/agent` alone: `/ws/live` on the same
    /// changes never hears a chat's volume.
    #[cfg(unix)]
    #[test]
    fn a_flooding_chat_closes_ws_agent_4409_and_ws_live_hears_on() {
        let logged = crate::logged();
        let (agent, _) = answering();
        let agent = Arc::new(agent);
        let session = started(&agent, &json!({ "agent": "claude", "desk": "d1" }));
        let changes = Stamper::booted();
        let addr = chat_wire(agent.clone(), changes.clone());
        let (mut live, boot) = begun(addr);
        let mut chat = chat_authed(addr);
        let ask = json!({ "type": "subscribe", "id": "c1", "agent": session });
        chat_says(&mut chat, &ask);
        // Its first frame: the subscription is listening.
        assert_eq!(chat_next(&mut chat)["id"], "c1");
        // Past the chat's 4096-frame queue while `chat` reads nothing.
        crate::agent::tests::flood(&agent, &session, 50_000, "");
        assert_eq!(closed(&mut chat), (4409, "overflow".into()));
        assert_overflow_logged(logged, &chat);
        let _ = changes.send(ModelEvent::Changed {
            path: "trading/taji_sim/orders".into(),
        });
        assert_eq!(
            next(&mut live),
            json!({ "type": "changed", "seq": boot + 1, "paths": [{ "path": "trading/taji_sim/orders" }] })
        );
    }

    /// A lag queued by a subscription since unsubscribed closes nothing: the
    /// socket answers on.
    #[cfg(unix)]
    #[test]
    fn an_unsubscribed_chats_lag_closes_nothing() {
        // The chat's history keeps the subscription's task sending it while
        // the writer's queue and the loopback buffers stay full, so a flood
        // past the broadcast's `QUEUE` lags it unread, and the lag is queued
        // right behind the history: at a frame count the client knows, never
        // inside what it reads.
        const QUEUE: usize = 4096;
        let (agent, _) = answering();
        let agent = Arc::new(agent);
        let session = started(&agent, &json!({ "agent": "claude", "desk": "d1" }));
        let text = "x".repeat(4096);
        crate::agent::tests::flood(&agent, &session, 2 * QUEUE, &text);
        let history = agent.frames(&session).unwrap().0.len();
        let mut socket = chat_authed(chat_wire(agent.clone(), Stamper::booted()));
        let ask = |socket: &mut Client, ask: Value| chat_says(socket, &ask);
        ask(
            &mut socket,
            json!({ "type": "subscribe", "id": "c1", "agent": session }),
        );
        // Its first frame: the subscription is listening, so the flood lags it.
        assert_eq!(chat_next(&mut socket)["id"], "c1");
        // Empty frames, since a lag counts frames: the writer's send waits on
        // this client reading nothing, and past `SEND_TIMEOUT` closes 4409.
        crate::agent::tests::flood(&agent, &session, QUEUE + 64, "");
        // Read until the lag is queued, a queue's length short of it.
        for _ in 1..history - QUEUE + 64 {
            assert_eq!(chat_next(&mut socket)["id"], "c1");
        }
        ask(&mut socket, json!({ "type": "unsubscribe", "id": "c1" }));
        // Queued behind the lag, so heard only once the writer has passed it.
        ask(
            &mut socket,
            json!({ "type": "subscribe", "id": "c2", "agent": session }),
        );
        loop {
            let header = chat_next(&mut socket);
            if header["id"] == "c2" {
                break;
            }
            assert_eq!(header["id"], "c1");
        }
    }

    /// The frames a replaced subscription had queued are dropped: the chat's
    /// kept frames are heard whole once more, not twice.
    #[cfg(unix)]
    #[test]
    fn a_resubscribed_chat_never_repeats_its_queued_frames() {
        let (agent, _) = answering();
        let agent = Arc::new(agent);
        let session = started(&agent, &json!({ "agent": "claude", "desk": "d1" }));
        // Past every loopback buffer, so most of the first subscription is
        // still queued when the second is read.
        crate::agent::tests::flood(&agent, &session, 4000, &"x".repeat(2048));
        let kept = agent.frames(&session).unwrap().0.len();
        let mut socket = chat_authed(chat_wire(agent.clone(), Stamper::booted()));
        let ask = json!({ "type": "subscribe", "id": "c1", "agent": session });
        chat_says(&mut socket, &ask);
        // Its first frame: the subscription is sending, most of it still queued.
        let mut heard = vec![
            chat_next(&mut socket)["event"]
                .as_str()
                .unwrap()
                .to_string(),
        ];
        chat_says(&mut socket, &ask);
        // The second subscription's replay ends at its `replayed`.
        while heard.last().map(String::as_str) != Some("replayed") {
            let header = chat_next(&mut socket);
            assert_eq!(header["id"], "c1");
            heard.push(header["event"].as_str().unwrap().to_string());
        }
        // A third subscription, asked after, is heard through its own `replayed`: no frame of the first came meanwhile.
        chat_says(
            &mut socket,
            &json!({ "type": "subscribe", "id": "c2", "agent": session }),
        );
        loop {
            let header = chat_next(&mut socket);
            assert_eq!(header["id"], "c2", "{header}");
            if header["event"] == "replayed" {
                break;
            }
        }
        assert!(heard.len() < 2 * kept, "{} of {kept} kept", heard.len());
        let replayed = heard.iter().filter(|event| *event == "replayed");
        assert_eq!(replayed.count(), 1);
    }

    // `/ws/market`'s readers: every frame a test sends or hears is held to the contract.

    /// `header`, sent on `/ws/market` by `side`, held to the contract.
    fn market_conforms(side: &str, header: &Value) {
        super::super::answers::frame_conforms("/ws/market", side, header)
            .unwrap_or_else(|fault| panic!("{fault}"));
    }

    /// `sent` sent, held to the contract.
    fn market_ask(socket: &mut Client, sent: &Value) {
        market_conforms("client", sent);
        ask(socket, sent);
    }

    /// An auth then `hello`, each held to the contract.
    fn market_authed(addr: SocketAddr) -> Client {
        market_conforms("client", &json!({ "type": "auth", "token": TOKEN }));
        market_conforms("kernel", &json!({ "type": "hello", "seq": 0 }));
        authed_at(addr, "/ws/market")
    }

    /// The next frame's header, held to the contract, and its Arrow tail.
    fn market_next_with(socket: &mut Client) -> (Value, Vec<u8>) {
        let (header, arrow) = next_with(socket);
        market_conforms("kernel", &header);
        (header, arrow)
    }

    /// The next frame's header, held to the contract; it carries no Arrow.
    fn market_next(socket: &mut Client) -> Value {
        let (header, arrow) = market_next_with(socket);
        assert!(arrow.is_empty(), "{header}: no Arrow");
        header
    }

    /// `frame` as the socket's frame `seq` carries it, held to the contract,
    /// then its header without `seq`.
    fn header_of(frame: Market, seq: u64) -> Value {
        let mut header = to_wire(Numbered { frame, seq });
        market_conforms("kernel", &header);
        header.as_object_mut().expect("an object").remove("seq");
        header
    }

    /// [`drain`]'s frames numbered from 1, each as [`header_of`].
    fn drained(pending: &Conflated, now: i64) -> Vec<(Value, Option<Vec<u8>>)> {
        (drain(pending, now).into_iter().zip(1..))
            .map(|((frame, arrow), seq)| (header_of(frame, seq), arrow))
            .collect()
    }

    /// `ask` as a `stream`, its `type`, `id` and `product` (`bars`) filled where absent.
    fn streamed(mut ask: Value) -> Result<Stream, ReadError> {
        for (member, word) in [("type", "stream"), ("id", "s1"), ("product", "bars")] {
            if ask.get(member).is_none() {
                ask[member] = word.into();
            }
        }
        parsed(ask)
    }

    /// [`market_keys`] of `ask` as [`streamed`] parses it.
    fn keys_of(ask: Value) -> Result<Vec<SubscriptionKey>, ReadError> {
        market_keys(&taji_trading::hub::Local, &streamed(ask)?)
    }

    /// [`tick_ask`] of `ask` as [`streamed`] parses it.
    fn ticks_of(product: DataProduct, ask: Value) -> Result<(StreamAsk, Policy), ReadError> {
        let stream = streamed(ask)?;
        let step = stream.steps().expect("its fold words");
        tick_ask(&taji_trading::hub::Local, product, &stream, step.as_ref())
    }

    /// [`chart_of`] of `ask` as [`streamed`] parses it.
    fn style_of(ask: Value) -> Result<Option<ChartType>, ReadError> {
        chart_of(&streamed(ask)?)
    }

    // `/ws/market`'s readers end.

    /// A stream frame is a `get/bars` row, `closed` after.
    #[test]
    fn the_stream_schema_is_the_bars_schema_then_closed() {
        let stream = read::bars_stream_schema();
        let fields = stream.fields();
        let (closed, bars) = fields.split_last().unwrap();
        assert_eq!(bars, read::bars_schema().fields().as_ref());
        assert_eq!(
            (closed.name().as_str(), closed.is_nullable()),
            ("closed", false)
        );
        let names: Vec<_> = bars.iter().map(|f| f.name().as_str()).collect();
        assert_eq!(names[..4], ["symbol", "provider", "start_dt", "knowable"]);
        assert_eq!(names[9], "vwap");
    }

    /// A 24,401-bar reach (probe finding 9: 2.37 MB in one frame, close 1009
    /// on a 1 MiB client) drains as frames under 1 MiB, oldest first, before
    /// the live frame, even at a 64-byte symbol.
    #[test]
    fn a_reach_back_drains_as_frames_under_1_mib_oldest_first() {
        let pending = Conflated::default();
        let key = SubscriptionKey::new(
            crate::it(&format!("equity:{}", "A".repeat(64))),
            Timeframe::OneMinute,
        );
        pending
            .lock()
            .unwrap()
            .insert(1, Pending::new("b1".into(), key.clone(), None));
        let bars: Vec<_> = (0..24_401)
            .rev()
            .map(|i| crate::data::static_pipeline_tests::minute(600 + i * 60, 187.25, 100.0))
            .collect();
        let source = crate::data::BarSource::Provider(taji_alpaca::provider());
        let load = DataMessage::AtomicLoad {
            bars,
            source,
            request_id: 1,
            key: key.clone(),
        };
        assert!(conflate(&pending, 1, load, None));
        let live = DataMessage::BarUpdate {
            snapshots: vec![taji_types::BarSnapshot {
                symbol: key.symbol().to_string(),
                timeframe: key.timeframe,
                bar: crate::data::static_pipeline_tests::minute(2_000_000_000, 1.0, 1.0),
                is_closed: false,
            }],
            request_id: 1,
            key,
            provider: taji_alpaca::provider(),
        };
        assert!(conflate(&pending, 1, live, None));
        let out = drained(&pending, i64::MAX / 2);
        let kinds: Vec<bool> = out
            .iter()
            .map(|(header, _)| header["history"] == true)
            .collect();
        assert_eq!(kinds, [true, true, true, true, true, true, false]);
        let mut times = Vec::new();
        for (header, arrow) in &out {
            let arrow = arrow.as_ref().unwrap();
            assert!(
                frame(header, Some(arrow)).len() < 1 << 20,
                "a frame past 1 MiB"
            );
            if header["history"] == true {
                times.extend(ipc_bars(arrow).into_iter().map(|row| row.0));
            }
        }
        assert_eq!(times.len(), 24_401);
        assert!(times.windows(2).all(|w| w[0] < w[1]), "oldest first");
    }

    /// A bucket re-folded twice before one drain (a fill's minutes, each a
    /// `HistoricalExtension`) goes out as its last fold, not its first (SPY
    /// 15:40, 2026-11-02: one minute's 298,026 for the bucket's 1,151,798).
    #[test]
    fn a_bucket_folded_twice_before_a_drain_sends_its_last_fold() {
        let pending = Conflated::default();
        let key = SubscriptionKey::new(crate::it("equity:SPY"), Timeframe::FiveMinute);
        pending
            .lock()
            .unwrap()
            .insert(1, Pending::new("b1".into(), key.clone(), None));
        for volume in [298_026.0, 1_151_798.0] {
            let fold = DataMessage::HistoricalExtension {
                bars: vec![crate::data::static_pipeline_tests::minute(
                    1_800, 750.0, volume,
                )],
                request_id: 1,
                key: key.clone(),
            };
            assert!(conflate(&pending, 1, fold, None));
        }
        let out = drained(&pending, i64::MAX / 2);
        let [(header, Some(arrow))] = out.as_slice() else {
            panic!("one history frame: {out:?}");
        };
        assert_eq!(header["history"], true);
        let volumes: Vec<_> = ipc_bars(arrow).into_iter().map(|row| row.2).collect();
        assert_eq!(volumes, [Some(rust_decimal::Decimal::from(1_151_798))]);
    }

    /// The status says `older: "none"` once an older read found nothing,
    /// `"refused"` with the hub's words once one was refused, and neither
    /// after older rows land or a load afresh.
    #[test]
    fn the_status_says_where_older_history_ends() {
        let key = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::OneMinute);
        let source = crate::data::BarSource::Store;
        let older = |bars: Vec<taji_types::OHLCV>, exhausted, refused: Option<&str>| {
            DataMessage::DeepHistory {
                bars,
                exhausted,
                refused: refused.map(str::to_string),
                scroll: true,
                more: false,
                source,
                request_id: 1,
                key: key.clone(),
            }
        };
        let said = |record: &Provenance| {
            let status = to_wire(status(record));
            (
                status.get("older").cloned(),
                status.get("older_error").cloned(),
            )
        };
        let mut record = Provenance::default();
        assert_eq!(said(&record), (None, None));
        assert!(record.note(&older(Vec::new(), true, None), 0));
        assert_eq!(said(&record), (Some(json!("none")), None));
        let minute = crate::data::static_pipeline_tests::minute(60_000, 1.0, 1.0);
        assert!(record.note(&older(vec![minute], false, None), 0));
        assert_eq!(said(&record), (None, None));
        assert!(record.note(&older(Vec::new(), false, Some("Alpaca refused")), 0));
        assert_eq!(
            said(&record),
            (Some(json!("refused")), Some(json!("Alpaca refused")))
        );
        let load = DataMessage::AtomicLoad {
            bars: vec![minute],
            source,
            request_id: 1,
            key: key.clone(),
        };
        assert!(record.note(&load, 0));
        assert_eq!(said(&record), (None, None));
    }

    /// A load's first history frame says `load`, which a client replaces its
    /// rows on (a reload to another vendor never mixes two vendors' bars);
    /// its next frames and a reach's older chunk do not, and merge.
    #[test]
    fn a_loads_first_frame_says_load_and_a_reach_does_not() {
        let pending = Conflated::default();
        let key = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::OneMinute);
        pending
            .lock()
            .unwrap()
            .insert(1, Pending::new("b1".into(), key.clone(), None));
        let bars = |from: i64, n: i64| -> Vec<_> {
            (0..n)
                .map(|i| crate::data::static_pipeline_tests::minute(from + i * 60, 1.0, 1.0))
                .collect()
        };
        let source = crate::data::BarSource::Provider(taji_alpaca::provider());
        let loads = |out: Vec<(Value, Option<Vec<u8>>)>| -> Vec<bool> {
            out.iter()
                .map(|(header, _)| header["load"] == true)
                .collect()
        };
        let load = DataMessage::AtomicLoad {
            bars: bars(600_000, 5_000),
            source,
            request_id: 1,
            key: key.clone(),
        };
        assert!(conflate(&pending, 1, load, None));
        assert_eq!(loads(drained(&pending, i64::MAX / 2)), [true, false]);
        let reach = DataMessage::DeepHistory {
            bars: bars(60_000, 10),
            exhausted: false,
            refused: None,
            scroll: true,
            more: false,
            source,
            request_id: 1,
            key: key.clone(),
        };
        assert!(conflate(&pending, 1, reach, None));
        assert_eq!(loads(drained(&pending, i64::MAX / 2)), [false]);
        // A gap's fill: history the client merges by bucket.
        let fill = DataMessage::HistoricalExtension {
            bars: bars(300_000, 3),
            request_id: 1,
            key: key.clone(),
        };
        assert!(conflate(&pending, 1, fill, None));
        let out = drained(&pending, i64::MAX / 2);
        assert_eq!(
            out.iter()
                .map(|(header, _)| header.clone())
                .collect::<Vec<_>>(),
            [json!({ "type": "rows", "id": "b1", "history": true })]
        );
        assert_eq!(
            ipc_bars(out[0].1.as_ref().unwrap())
                .iter()
                .map(|row| row.0)
                .collect::<Vec<_>>(),
            [300_000, 300_060, 300_120]
        );
        // A load afresh drops the last load's pending live rows with its history.
        let live = DataMessage::BarUpdate {
            snapshots: vec![taji_types::BarSnapshot {
                symbol: "AAPL".into(),
                timeframe: key.timeframe,
                bar: crate::data::static_pipeline_tests::minute(2_000_000_000, 1.0, 1.0),
                is_closed: false,
            }],
            request_id: 1,
            key: key.clone(),
            provider: taji_alpaca::provider(),
        };
        assert!(conflate(&pending, 1, live, None));
        let reload = DataMessage::AtomicLoad {
            bars: bars(600_000, 3),
            source,
            request_id: 1,
            key,
        };
        assert!(conflate(&pending, 1, reload, None));
        let out = drained(&pending, i64::MAX / 2);
        assert!(
            out.iter().all(|(header, _)| header["history"] != false),
            "the last load's live row drawn after the new load: {out:?}"
        );
    }

    /// A row the Arrow cannot carry fails the drain's frame as the status's
    /// error, and the rows after it stream.
    #[test]
    fn a_row_the_batch_refuses_is_a_failed_status_not_a_frame() {
        let pending = Conflated::default();
        let key = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::FiveMinute);
        pending
            .lock()
            .unwrap()
            .insert(1, Pending::new("b1".into(), key.clone(), None));
        let update = |time: i64, volume: f64| DataMessage::BarUpdate {
            snapshots: vec![taji_types::BarSnapshot {
                symbol: "AAPL".into(),
                timeframe: key.timeframe,
                bar: crate::data::static_pipeline_tests::minute(time, 1.0, volume),
                is_closed: true,
            }],
            request_id: 1,
            key: key.clone(),
            provider: taji_alpaca::provider(),
        };
        assert!(conflate(&pending, 1, update(600, -1.0), None));
        let out = drained(&pending, 0);
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(out[0].0["type"], "status");
        assert_eq!(out[0].0["provider"], "failed");
        assert!(
            out[0].0["error"]
                .as_str()
                .is_some_and(|why| why.contains("volume"))
        );
        assert!(conflate(&pending, 1, update(900, 1.0), None));
        assert_eq!(drained(&pending, 0)[0].0["history"], false);
    }

    /// The key takes `get/bars`' four adjustment words, the provider's own
    /// when absent; any other is a `bad_ask` naming them.
    #[test]
    fn a_stream_takes_the_four_adjustment_words() {
        let key = |word: Option<&str>| {
            let mut ask = json!({ "product": "bars", "symbols": ["equity:AAPL"], "timeframe": "D", "session": "regular" });
            if let Some(word) = word {
                ask["adjustment"] = word.into();
            }
            keys_of(ask)
        };
        assert_eq!(key(None).unwrap()[0].adjustment, None);
        for word in ["raw", "split", "split-spinoff", "split-dividend-spinoff"] {
            let adjustment = key(Some(word)).unwrap()[0].adjustment;
            assert_eq!(adjustment.map(taji_brokerage::adjustment_word), Some(word));
        }
        let ReadError::BadAsk { reason } = key(Some("foo")).unwrap_err() else {
            panic!("a bad_ask");
        };
        assert_eq!(
            reason,
            "adjustment foo: one of raw split split-spinoff split-dividend-spinoff"
        );
    }

    #[test]
    fn a_folded_stream_takes_a_figure_word_and_sends_it_to_no_plugin() {
        let product = super::super::data::tests::footprint("stream");
        let ask = |word: &str| json!({ "product": product.wire(), "symbols": ["index:$TOY"], "every": 5, word: "0.5" });
        let stream = streamed(ask("row")).unwrap();
        stream.takes_its_words().unwrap();
        let step = stream
            .steps()
            .unwrap()
            .expect("a fold")
            .of(&crate::it("index:$TOY"));
        assert_eq!(
            step.figures.map(|f| f.row),
            Some(rust_decimal::Decimal::new(5, 1))
        );
        let (sent, _) = ticks_of(product, ask("row")).unwrap();
        assert!(sent.words.is_empty(), "{:?}", sent.words);
        let ReadError::BadAsk { reason } = streamed(ask("rows"))
            .unwrap()
            .takes_its_words()
            .unwrap_err()
        else {
            panic!("a bad_ask");
        };
        assert_eq!(reason, "unknown field `rows`");
    }

    #[test]
    fn a_later_row_for_a_start_replaces_the_forming_one_and_none_is_dropped() {
        let pending = Conflated::default();
        let key = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::FiveMinute);
        pending
            .lock()
            .unwrap()
            .insert(1, Pending::new("b1".into(), key.clone(), None));
        let update = |time: i64, close: f64, closed: bool| DataMessage::BarUpdate {
            snapshots: vec![taji_types::BarSnapshot {
                symbol: "AAPL".into(),
                timeframe: key.timeframe,
                bar: crate::data::static_pipeline_tests::minute(time, close, 100.0),
                is_closed: closed,
            }],
            request_id: 1,
            key: key.clone(),
            provider: taji_alpaca::provider(),
        };
        for (time, close, closed) in [
            (600, 0.1, false),
            (600, 187.25, false),
            (600, 187.5, true),
            (900, 1.0, false),
        ] {
            assert!(conflate(&pending, 1, update(time, close, closed), None));
        }
        let out = drained(&pending, 0);
        assert_eq!(out.len(), 1, "one frame");
        assert_eq!(
            out[0].0,
            json!({ "type": "rows", "id": "b1", "history": false })
        );
        let decimal = |text: &str| Some(text.parse::<rust_decimal::Decimal>().unwrap());
        assert_eq!(
            ipc_bars(out[0].1.as_ref().unwrap()),
            [
                (600, decimal("187.5"), decimal("100"), true),
                (900, decimal("1"), decimal("100"), false)
            ]
        );
        assert!(drained(&pending, 0).is_empty(), "drained once");
    }

    /// A daily equity's day off the minutes alone is `"partial": true` on the
    /// status frame; once a vendor's day lands the field is gone.
    #[test]
    fn a_partial_day_is_said_on_the_status_frame() {
        let key = SubscriptionKey::new(crate::it("equity:SPY"), Timeframe::Daily);
        let mut record = Provenance::default();
        let said = |record: &mut Provenance, partial| {
            let message = DataMessage::Partial {
                partial,
                request_id: 1,
                key: key.clone(),
            };
            assert!(record.note(&message, 0));
            to_wire(status(record)).get("partial").cloned()
        };
        assert_eq!(said(&mut record, true), Some(json!(true)));
        assert_eq!(said(&mut record, false), None);
    }

    /// A status's `session` is what the load read: an intraday stock's or
    /// future's the key's, `extended` by default (a future's `24h` its
    /// `extended`); an intraday option's `extended` its own, its `24h`
    /// `regular`; every other read the instrument's own session, `regular`,
    /// whatever session the key carried.
    #[test]
    fn a_status_says_the_session_its_load_read() {
        let said = |key: SubscriptionKey| {
            let mut record = Provenance::default();
            record.note(
                &DataMessage::AtomicLoad {
                    bars: Vec::new(),
                    source: crate::data::BarSource::Store,
                    request_id: 1,
                    key,
                },
                0,
            );
            to_wire(status(&record))["session"].clone()
        };
        let aapl = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::OneMinute);
        assert_eq!(said(aapl.clone()), "regular");
        assert_eq!(said(aapl.session(EquitySession::Extended)), "extended");
        let mnq = SubscriptionKey::new(crate::it("future:MNQZ26"), Timeframe::OneMinute);
        assert_eq!(said(mnq.clone()), "extended");
        assert_eq!(said(mnq.clone().session(EquitySession::Regular)), "regular");
        assert_eq!(said(mnq.session(EquitySession::H24)), "extended");
        assert_eq!(
            said(SubscriptionKey::new(
                crate::it("crypto:BTC/USD"),
                Timeframe::FiveMinute
            )),
            "regular"
        );
        assert_eq!(
            said(SubscriptionKey::new(
                crate::it("equity:AAPL"),
                Timeframe::Daily
            )),
            "regular"
        );
        let option = SubscriptionKey::new(
            crate::it("option:AAPL260116C00200000"),
            Timeframe::OneMinute,
        );
        assert_eq!(said(option.clone()), "regular");
        assert_eq!(
            said(option.clone().session(EquitySession::Extended)),
            "extended"
        );
        assert_eq!(said(option.session(EquitySession::H24)), "regular");
        for (symbol, tf) in [
            ("future:MNQZ26", Timeframe::Daily),
            ("crypto:BTC/USD", Timeframe::FiveMinute),
            ("equity:AAPL", Timeframe::Daily),
        ] {
            for session in [EquitySession::Extended, EquitySession::H24] {
                let key = SubscriptionKey::new(crate::it(symbol), tf).session(session);
                assert_eq!(said(key), "regular", "{symbol} {tf:?} {session:?}");
            }
        }
    }

    /// A load's tail whose bucket still runs goes out forming; the rows
    /// before it closed.
    #[test]
    fn a_history_tail_still_forming_is_not_closed() {
        let pending = Conflated::default();
        let key = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::FiveMinute);
        pending
            .lock()
            .unwrap()
            .insert(1, Pending::new("b1".into(), key.clone(), None));
        let at = 1_790_279_700; // 2026-09-24 15:55 ET, the session's last 5m bucket
        let bars = [at - 600, at - 300, at]
            .map(|time| crate::data::static_pipeline_tests::minute(time, 1.0, 1.0))
            .to_vec();
        let load = DataMessage::AtomicLoad {
            bars,
            source: crate::data::BarSource::Store,
            request_id: 1,
            key,
        };
        assert!(conflate(&pending, 1, load, None));
        let out = drained(&pending, at + 120);
        let closed: Vec<_> = ipc_bars(out[0].1.as_ref().unwrap())
            .into_iter()
            .map(|row| (row.0, row.3))
            .collect();
        assert_eq!(closed, [(at - 600, true), (at - 300, true), (at, false)]);
    }

    /// A month of ES minutes drains reading the calendar about once a
    /// session: read twice a bar, the drain holds this socket's every live
    /// frame for 6 s and more.
    #[test]
    fn a_months_history_reads_the_calendar_once_a_session() {
        use arrow::array::AsArray;
        use arrow::datatypes::TimestampMicrosecondType;
        let pending = Conflated::default();
        let key = SubscriptionKey::new(crate::it("future:ESZ26"), Timeframe::OneMinute);
        pending
            .lock()
            .unwrap()
            .insert(1, Pending::new("b1".into(), key.clone(), None));
        let open = 1_790_546_400; // Sunday 2026-09-27 18:00 ET, Globex's open
        let bars: Vec<_> = (0..30 * 1440)
            .map(|i| open + i * 60)
            .filter(|&t| {
                taji_trading::hub::chart_session("ESZ26", InstrumentClass::Future, key.session, t)
                    .is_some()
            })
            .map(|t| crate::data::static_pipeline_tests::minute(t, 1.0, 1.0))
            .collect();
        let last = bars.last().unwrap().time;
        let load = DataMessage::AtomicLoad {
            bars: bars.clone(),
            source: crate::data::BarSource::Store,
            request_id: 1,
            key: key.clone(),
        };
        assert!(conflate(&pending, 1, load, None));
        crate::data::SESSION_READS.with(|reads| reads.set(0));
        let out = drained(&pending, last + 30);
        let reads = crate::data::SESSION_READS.with(std::cell::Cell::get);
        assert!(
            reads < 100,
            "{reads} calendar reads for {} bars",
            bars.len()
        );
        let mut rows = Vec::new();
        for arrow in out.iter().filter_map(|(_, arrow)| arrow.as_ref()) {
            let batch = read::decode_ipc(arrow).unwrap();
            let knowable = batch.column(3).as_primitive::<TimestampMicrosecondType>();
            let closed = batch.column(13).as_boolean();
            rows.extend(
                (0..batch.num_rows()).map(|i| (knowable.value(i) / 1_000_000, closed.value(i))),
            );
        }
        let want: Vec<_> = bars
            .iter()
            .map(|bar| {
                (
                    knowable::bar(
                        key.timeframe,
                        "ESZ26",
                        InstrumentClass::Future,
                        key.session,
                        bar.time,
                    ),
                    bar.time != last,
                )
            })
            .collect();
        assert_eq!(rows, want);
    }

    /// A re-`stream` under one client id is a new subscription: a row the old
    /// one's heed conflates late lands nowhere, not in the new one's frames.
    #[test]
    fn a_late_row_for_a_replaced_subscription_is_dropped() {
        let pending = Conflated::default();
        let msft = SubscriptionKey::new(crate::it("equity:MSFT"), Timeframe::OneMinute);
        pending
            .lock()
            .unwrap()
            .insert(2, Pending::new("b1".into(), msft, None));
        let aapl = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::OneMinute);
        let late = DataMessage::BarUpdate {
            snapshots: vec![taji_types::BarSnapshot {
                symbol: "AAPL".into(),
                timeframe: aapl.timeframe,
                bar: crate::data::static_pipeline_tests::minute(600, 187.5, 1.0),
                is_closed: true,
            }],
            request_id: 1,
            key: aapl,
            provider: taji_alpaca::provider(),
        };
        assert!(!conflate(&pending, 1, late, None));
        assert!(drained(&pending, 0).is_empty());
    }

    /// A subscription whose sink the pipeline drops while the socket still
    /// holds it (the pipeline died) says so, rather than standing on `live`.
    #[test]
    fn a_dropped_sink_is_a_failed_status() {
        let pending = Conflated::default();
        let key = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::OneMinute);
        pending
            .lock()
            .unwrap()
            .insert(1, Pending::new("b1".into(), key.clone(), None));
        let (sink, messages) = mpsc::unbounded_channel();
        sink.send(DataMessage::LivenessUpdate {
            state: taji_types::LivenessState::Live,
            delay_s: None,
            last_event_wall_secs: 0,
            session: taji_types::Session::Open,
            request_id: 1,
            key,
        })
        .unwrap();
        drop(sink);
        runtime().block_on(heed(
            1,
            messages,
            (pending.clone(), Arc::new(Notify::new())),
            None,
            crate::data::now_secs,
        ));
        let out = drained(&pending, 0);
        let status = &out.last().unwrap().0;
        assert_eq!(
            (&status["provider"], &status["liveness"]),
            (&json!("failed"), &json!("disconnected")),
            "{status}"
        );
        assert!(status["error"].is_string(), "{status}");
    }

    /// A refused first load is a failed status whose `error` is the reason
    /// and whose `code` is the refusal's tag.
    #[test]
    fn a_refused_load_is_a_status_with_its_code() {
        let pending = Conflated::default();
        let key = SubscriptionKey::new(crate::it("equity:NOPE"), Timeframe::Daily);
        pending
            .lock()
            .unwrap()
            .insert(1, Pending::new("b1".into(), key.clone(), None));
        let (sink, messages) = mpsc::unbounded_channel();
        sink.send(DataMessage::Error {
            error: ReadError::NotServed {
                tried: Vec::new(),
                product: DataProduct::Bars,
                class: Some(InstrumentClass::Equity),
                skipped: Vec::new(),
                reason: "alpaca: not linked".into(),
            },
            request_id: 1,
            key,
        })
        .unwrap();
        drop(sink);
        runtime().block_on(heed(
            1,
            messages,
            (pending.clone(), Arc::new(Notify::new())),
            None,
            crate::data::now_secs,
        ));
        let status = &drained(&pending, 0).last().unwrap().0.clone();
        assert_eq!(
            (&status["provider"], &status["error"], &status["code"]),
            (
                &json!("failed"),
                &json!("alpaca: not linked"),
                &json!("not_served")
            ),
            "{status}"
        );
    }

    /// A drain takes its frames out under the socket's lock and encodes them
    /// after it: a long history's encode never holds a heed or a pump.
    #[test]
    fn a_drain_encodes_outside_the_sockets_lock() {
        let pending = Conflated::default();
        let key = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::OneMinute);
        let mut sub = Pending::new("b1".into(), key, None);
        if let Pending::Bars { history, .. } = &mut sub {
            *history = (0..4 * 4096_i64)
                .map(|n| Row {
                    bar: crate::data::static_pipeline_tests::minute(
                        1_700_000_040 + n * 60,
                        1.0,
                        1.0,
                    ),
                    closed: true,
                    provider: None,
                })
                .collect();
        }
        pending.lock().unwrap().insert(1, sub);
        let started = std::time::Instant::now();
        let draining = {
            let pending = pending.clone();
            std::thread::spawn(move || (drain(&pending, 0).len(), std::time::Instant::now()))
        };
        // The first instant the lock is free with the history taken.
        let taken = loop {
            if let Ok(held) = pending.try_lock()
                && matches!(held.get(&1), Some(Pending::Bars { history, .. }) if history.is_empty())
            {
                break std::time::Instant::now();
            }
            std::hint::spin_loop();
        };
        let (frames, drained) = draining.join().unwrap();
        assert_eq!(frames, 4, "four history chunks");
        let (taken, drained) = (taken - started, drained - started);
        assert!(
            taken < drained / 2,
            "the lock came free at {taken:?} of the drain's {drained:?}"
        );
    }

    /// A status only a tick moved names the hub's sources as they stand: a
    /// provider switched off while the chart ticks leaves the next one's
    /// candidates, which feed the pane's source menu.
    #[test]
    fn a_ticks_status_names_the_sources_as_they_stand() {
        use taji_trading::hub::fake::{FakeStream, hub_over, want};
        let _vendors = super::super::fixture::composed();
        let alpaca = taji_alpaca::provider();
        let hub = runtime().block_on(async { hub_over(FakeStream::new()) });
        want(&hub, vec![alpaca]);
        let key = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::OneMinute);
        let pending = Conflated::default();
        pending
            .lock()
            .unwrap()
            .insert(1, Pending::new("b1".into(), key.clone(), None));
        let ready = Arc::new(Notify::new());
        let (sink, messages) = mpsc::unbounded_channel();
        let sourced = Sourced {
            key: key.clone(),
            hub: Some(hub.clone()),
        };
        let second = Arc::new(std::sync::atomic::AtomicI64::new(1_800_000_000));
        let heard = second.clone();
        let heeding = runtime().spawn(heed(
            1,
            messages,
            (pending.clone(), ready.clone()),
            Some(sourced),
            move || heard.load(Ordering::SeqCst),
        ));
        let tick = || {
            second.fetch_add(1, Ordering::SeqCst);
            let notified = ready.notified();
            sink.send(DataMessage::BarUpdate {
                snapshots: Vec::new(),
                request_id: 1,
                key: key.clone(),
                provider: alpaca,
            })
            .unwrap();
            runtime().block_on(notified);
            let out = drained(&pending, 0);
            let status = &out.last().expect("a status").0;
            status["providers"]
                .as_array()
                .expect("providers")
                .iter()
                .find(|one| one["provider"] == json!("alpaca"))
                .cloned()
                .expect("alpaca a candidate")
        };
        let on = tick();
        hub.data_off(vec![alpaca]);
        let off = tick();
        assert_ne!(on, off, "switched off, alpaca's candidate moved");
        drop(sink);
        runtime().block_on(heeding).unwrap();
    }

    /// The subscriptions a snapshot recorded, with `store` and
    /// `not_connected` as the recording's status: AAPL 1m, with ADJ on its
    /// first bar alone, and in the regular session its second alone.
    fn recording() -> Subscriber {
        let rows = [600, 660, 720]
            .map(|time| crate::data::static_pipeline_tests::minute(time, 1.0, 1.0))
            .to_vec();
        let key = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::OneMinute)
            .session(EquitySession::Extended);
        Subscriber::none().recorded(HashMap::from([
            (key.clone().adj(true), rows[..1].to_vec()),
            (
                key.clone().session(EquitySession::Regular),
                rows[1..2].to_vec(),
            ),
            (key, rows),
        ]))
    }

    /// The next `n` indicators frames, by binding: each one's header and batch.
    fn bindings(
        socket: &mut Client,
        n: usize,
    ) -> HashMap<String, (Value, arrow::array::RecordBatch)> {
        (0..n)
            .map(|_| {
                let (header, arrow) = market_next_with(socket);
                assert_eq!(
                    (&header["type"], &header["id"]),
                    (&json!("rows"), &json!("i1")),
                    "{header}"
                );
                let batch = read::decode_ipc(&arrow).unwrap();
                (
                    header["binding"].as_str().unwrap().to_string(),
                    (header, batch),
                )
            })
            .collect()
    }

    /// The next `n` bindings resent whole: each a `dropped`, then its rows.
    fn resent(socket: &mut Client, n: usize) -> HashMap<String, arrow::array::RecordBatch> {
        (0..n)
            .map(|_| {
                let (dropped, _) = market_next_with(socket);
                assert_eq!(dropped["type"], "dropped", "{dropped}");
                let (binding, (_, batch)) = bindings(socket, 1).into_iter().next().unwrap();
                assert_eq!(dropped["binding"], binding.as_str(), "its own rows next");
                (binding, batch)
            })
            .collect()
    }

    /// The agent's token is refused the `indicators` stream, 403 `scope`
    /// naming `GET /get/indicators`, and watches no chart; a page's subscribes.
    #[test]
    fn the_agents_indicators_stream_is_refused_and_a_pages_is_not() {
        let views = views::Host::new(
            Vec::new,
            crate::views::tests::unlinked(),
            Stamper::booted(),
            runtime(),
        );
        let sinks = views.indicators().clone();
        let socket = |scope: Scope| {
            let addr = market_wire_over(Subscriber::none(), views.clone(), |_| {
                Reply::refusal(Code::Internal, "no read")
            });
            let mut socket = dial_at(addr, "/ws/market", None).unwrap();
            ask(
                &mut socket,
                &json!({ "type": "auth", "token": tokens().of(scope) }),
            );
            assert_eq!(market_next(&mut socket)["type"], "hello");
            market_ask(
                &mut socket,
                &json!({ "type": "stream", "id": "i1", "product": "indicators", "chart": "desk/d/chart" }),
            );
            socket
        };

        let refused = market_next(&mut socket(Scope::Agent));
        assert_eq!(
            (
                &refused["type"],
                &refused["status"],
                &refused["error"]["error"]
            ),
            (&json!("error"), &json!(403), &json!("scope")),
            "{refused}"
        );
        assert!(
            refused["error"]["reason"]
                .as_str()
                .unwrap()
                .contains("GET /get/indicators"),
            "{refused}"
        );
        assert_eq!(sinks.len(), 0, "the agent's stream watched a chart");

        let _page = socket(Scope::Page);
        until("the page's stream watched a chart", || sinks.len() > 0);
    }

    /// The agent's token is refused a written plugin's product on this
    /// socket, `get` and `stream` alike, 403 `scope` naming `GET /get/<id>.<name>`
    /// where its read is marked, and asks nothing; a built plugin's product is
    /// its to read here, and the page's token reads the written one.
    #[test]
    fn the_agents_socket_read_of_a_written_product_is_refused_and_a_pages_is_not() {
        use crate::plugin::tests::{levels, of, written_at_two};
        let (wake, _) = crate::data::wake_lanes();
        let registry = crate::plugin::Registry::new(&wake, None);
        for (id, row) in [
            ("socket-mine", written_at_two()),
            ("socket-built", crate::plugin::listing::Origin::default()),
        ] {
            let manifest = levels(id);
            taji_host::register_products(&taji_plugin::Manifest::parse(&manifest))
                .expect("its product");
            (registry.seat(of(&manifest), None, None, row)).expect("seated");
        }
        let plugins = Arc::new(registry);
        let asked = Arc::new(Mutex::new(Vec::<String>::new()));
        let socket = |scope: Scope| {
            let asked = asked.clone();
            let (addr, _) = market_wire_at(
                TcpListener::bind("127.0.0.1:0").unwrap(),
                Subscriber::none(),
                unviewed(),
                plugins.clone(),
                move |request| {
                    asked.lock().unwrap().push(request.path.clone());
                    Reply::json(200, &json!({ "path": request.path }))
                },
            );
            let mut socket = dial_at(addr, "/ws/market", None).unwrap();
            ask(
                &mut socket,
                &json!({ "type": "auth", "token": tokens().of(scope) }),
            );
            assert_eq!(market_next(&mut socket)["type"], "hello");
            socket
        };
        let query = "symbols=equity:RKLB";
        let get = |socket: &mut Client, product: &str| {
            market_ask(
                socket,
                &json!({ "type": "get", "id": "g", "product": product, "query": query }),
            );
            market_next(socket)
        };
        let stream = |socket: &mut Client, product: &str| {
            market_ask(
                socket,
                &json!({ "type": "stream", "id": "s", "product": product, "symbols": ["equity:RKLB"] }),
            );
            market_next(socket)
        };
        let scoped = |frame: &Value| {
            (frame["type"] == "error"
                && frame["status"] == 403
                && frame["error"]["error"] == "scope")
                .then(|| frame["error"]["reason"].as_str().unwrap().to_string())
        };

        let mut agent = socket(Scope::Agent);
        for refused in [
            get(&mut agent, "socket-mine.levels"),
            stream(&mut agent, "socket-mine.levels"),
        ] {
            let reason = scoped(&refused).unwrap_or_else(|| panic!("not 403 scope: {refused}"));
            assert!(reason.contains("GET /get/socket-mine.levels"), "{refused}");
        }
        assert!(asked.lock().unwrap().is_empty(), "the agent's get asked");
        let built = get(&mut agent, "socket-built.levels");
        assert_eq!(
            built["body"]["path"],
            format!("/get/socket-built.levels?{query}"),
            "{built}"
        );
        let built = stream(&mut agent, "socket-built.levels");
        assert_eq!(scoped(&built), None, "{built}");

        let mut page = socket(Scope::Page);
        let read = get(&mut page, "socket-mine.levels");
        assert_eq!(
            read["body"]["path"],
            format!("/get/socket-mine.levels?{query}"),
            "{read}"
        );
        let read = stream(&mut page, "socket-mine.levels");
        assert_eq!(scoped(&read), None, "{read}");
    }

    /// A sum's reads are judged as the asker's own gets are: the agent's
    /// token is refused a written product under one, and a pane every product
    /// its plugin was not granted and any refresh, itself or in a bracket's sum.
    #[test]
    fn a_read_under_a_sockets_sum_is_refused_whom_it_is_refused_alone() {
        use crate::plugin::tests::{levels, of, windowed, written_at_two};
        let (wake, _) = crate::data::wake_lanes();
        let registry = crate::plugin::Registry::new(&wake, None);
        let manifest = levels("sum-mine");
        taji_host::register_products(&taji_plugin::Manifest::parse(&manifest))
            .expect("its product");
        // With no icon, whose file a package directory would hold.
        let paned = |id: &str, reads: &str| {
            windowed(id, &format!("[grants]\nreads = [{reads}]\n"))
                .replace("icon = \"ui/levels.svg\"\n", "")
        };
        for manifest in [
            manifest,
            paned("some", r#""calc", "bars", "details""#),
            paned("one", r#""bars""#),
            paned("all", r#""calc", "bars", "quotes""#),
        ] {
            (registry.seat(of(&manifest), None, None, written_at_two())).expect("seated");
        }
        let plugins = Arc::new(registry);
        let asked = Arc::new(AtomicUsize::new(0));
        let socket = |scope: Scope| {
            let asked = asked.clone();
            let (addr, _) = market_wire_at(
                TcpListener::bind("127.0.0.1:0").unwrap(),
                Subscriber::none(),
                unviewed(),
                plugins.clone(),
                move |request| {
                    asked.fetch_add(1, Ordering::SeqCst);
                    Reply::json(200, &json!({ "path": request.path }))
                },
            );
            let mut socket = dial_at(addr, "/ws/market", None).unwrap();
            ask(
                &mut socket,
                &json!({ "type": "auth", "token": tokens().of(scope) }),
            );
            assert_eq!(market_next(&mut socket)["type"], "hello");
            socket
        };
        // The frame's status and reason, 200 where the read went on.
        let get = |socket: &mut Client, product: &str, calc: &str, pane: Option<&str>| {
            let query = format!(
                "calc={}",
                percent_encoding::utf8_percent_encode(calc, percent_encoding::NON_ALPHANUMERIC)
            );
            let mut sent = json!({ "type": "get", "id": "g", "product": product, "query": query });
            if let Some(pane) = pane {
                sent["pane"] = json!(pane);
            }
            market_ask(socket, &sent);
            let (frame, _) = market_next_with(socket);
            let reason = frame["error"]["reason"].as_str().unwrap_or_default();
            (frame["status"].as_u64().unwrap_or(200), reason.to_owned())
        };
        let went = || (200, String::new());
        let mut agent = socket(Scope::Agent);
        for calc in [
            "x = sum-mine.levels[symbols=equity:SPY].v",
            "x = bars[symbols=equity:SPY&calc=y = sum-mine.levels.v].y",
        ] {
            let (status, reason) = get(&mut agent, "calc", calc, None);
            assert_eq!(status, 403, "{calc}");
            assert!(reason.contains("GET /get/sum-mine.levels"), "{reason}");
        }
        assert_eq!(get(&mut agent, "calc", "x = 1", None), went());
        assert_eq!(
            get(&mut agent, "calc", "x = 1", Some("all")),
            (403, "a get's pane is the window's to name".to_owned())
        );

        let mut page = socket(Scope::Page);
        let quotes = "x = quotes[symbols=equity:SPY].last";
        let deep = "x = bars[symbols=equity:SPY&calc=y = close / quotes.last].y";
        let refresh = "x = bars[symbols=equity:SPY&refresh=1].close";
        for (product, calc, pane, refused) in [
            ("calc", quotes, "some", "the pane may not read quotes"),
            ("calc", deep, "some", "the pane may not read quotes"),
            (
                "details",
                "x = quotes.last",
                "some",
                "the pane may not read quotes",
            ),
            ("calc", "x = 1", "one", "the pane may not read calc"),
            ("quotes", "x = last", "some", "the pane may not read quotes"),
            ("calc", refresh, "some", "the pane may not refresh bars"),
            (
                "calc",
                "x = 1",
                "gone",
                "no seated plugin gone has a [ui] table",
            ),
            (
                "calc",
                "x = 1",
                "sum-mine",
                "no seated plugin sum-mine has a [ui] table",
            ),
        ] {
            assert_eq!(
                get(&mut page, product, calc, Some(pane)),
                (403, refused.to_owned()),
                "{product} {calc}"
            );
        }
        assert_eq!(
            asked.load(Ordering::SeqCst),
            1,
            "a refused get asks nothing"
        );
        assert_eq!(
            get(&mut page, "calc", quotes, None),
            went(),
            "the window's own"
        );
        assert_eq!(get(&mut page, "calc", deep, Some("all")), went());
        assert_eq!(
            get(&mut page, "calc", "x = ", Some("all")).0,
            400,
            "a sum off the language is refused before it is read"
        );
    }

    /// An `indicators` stream hears each binding whole, then one row per
    /// changed binding a tick, a new binding whole, a `dropped` for a gone one,
    /// and a 404 once its chart names no pane.
    #[test]
    fn an_indicators_stream_is_each_binding_whole_then_its_changed_rows() {
        use crate::indicators::Event;
        use crate::indicators::Store;
        use crate::indicators::tests::{EMA, RSI, VOLUME, binding, engine, key, live, ohlcv, pass};
        use arrow::array::AsArray;
        use arrow::datatypes::{DataType, TimeUnit, TimestampMicrosecondType};

        let views = views::Host::new(
            Vec::new,
            crate::views::tests::unlinked(),
            Stamper::booted(),
            runtime(),
        );
        let sinks = views.indicators().clone();
        let mut socket = market_authed(market_wire_over(Subscriber::none(), views, |_| {
            Reply::refusal(Code::Internal, "no read")
        }));
        let bars = ohlcv(40);
        let (mut engine, ids) = engine(&bars[..39], &[EMA, VOLUME]);
        let mut store = Store::new(taji_indicators_host::IndicatorHost::of(
            taji_indicators::defs::DEFS,
        ));
        pass(&mut store, &[(1, &engine)], std::time::Instant::now());
        market_ask(
            &mut socket,
            &json!({ "type": "stream", "id": "i1", "product": "indicators", "chart": "desk/d/chart" }),
        );
        until("the stream watched a chart", || sinks.len() > 0);
        let pane = |_: &str| Some(Some(1));
        sinks.push(&mut store, pane);
        let whole = bindings(&mut socket, 2);
        let (_, ema) = &whole[&ids[0].0.to_string()];
        assert_eq!(ema.num_rows(), 39);
        let schema = ema.schema();
        assert_eq!(
            schema.field(0).data_type(),
            &DataType::Timestamp(TimeUnit::Microsecond, Some("UTC".into()))
        );
        assert_eq!(
            (
                schema.field(1).name().as_str(),
                schema.field(1).metadata()["kind"].as_str()
            ),
            ("ema", "line")
        );
        assert_eq!(
            (
                schema.metadata()["name"].as_str(),
                schema.metadata()["pane"].as_str()
            ),
            ("EMA", "overlay")
        );
        let (_, volume) = &whole[&ids[1].0.to_string()];
        assert_eq!(volume.schema().field(1).metadata()["kind"], "columns");

        live(&mut store, &mut engine, bars[39], true);
        pass(&mut store, &[(1, &engine)], std::time::Instant::now());
        sinks.push(&mut store, pane);
        let at = bars[39].time * 1_000_000;
        for (_, batch) in bindings(&mut socket, 2).values() {
            let start = batch.column(0).as_primitive::<TimestampMicrosecondType>();
            assert_eq!(start.values().to_vec(), [at], "one row per changed binding");
        }

        let rsi = binding(RSI);
        let rsi_id = rsi.id;
        engine.chart_objects_mut().add(Box::new(rsi)).unwrap();
        pass(&mut store, &[(1, &engine)], std::time::Instant::now());
        sinks.push(&mut store, pane);
        let relisted = resent(&mut socket, 3);
        assert_eq!(
            relisted[&rsi_id.0.to_string()].num_rows(),
            40,
            "its full slice"
        );

        engine.chart_objects_mut().remove(rsi_id);
        pass(&mut store, &[(1, &engine)], std::time::Instant::now());
        sinks.push(&mut store, pane);
        let (header, _) = market_next_with(&mut socket);
        assert_eq!(
            (&header["type"], &header["binding"]),
            (&json!("dropped"), &json!(rsi_id.0.to_string())),
            "{header}"
        );
        resent(&mut socket, 2);

        // A reload from a later first bar, then to none: the client's older
        // rows go with the `dropped` before each binding's.
        for (from, rows) in [(20, 20), (40, 0)] {
            engine.set_data(bars[from..].to_vec());
            store.event(&key(), &Event::Reload, engine.bars(), false);
            pass(&mut store, &[(1, &engine)], std::time::Instant::now());
            sinks.push(&mut store, pane);
            for batch in resent(&mut socket, 2).values() {
                assert_eq!(batch.num_rows(), rows);
            }
        }

        sinks.push(&mut store, |_| None);
        let (header, _) = market_next_with(&mut socket);
        assert_eq!(
            (
                &header["type"],
                &header["status"],
                &header["error"]["error"]
            ),
            (&json!("error"), &json!(404), &json!("not_listed")),
            "{header}"
        );
        assert_eq!(sinks.len(), 0);
    }

    /// A plane that records each symbol whose chain it is asked to read
    /// ahead, then waits on a gate no one opens.
    #[derive(Default)]
    struct Prefetching(Mutex<Vec<String>>, Notify);

    #[async_trait::async_trait]
    impl HistoryPlane for Prefetching {
        async fn prefetch_chain(&self, underlying: &taji_brokerage::Subject) {
            self.0.lock().unwrap().push(underlying.to_string());
            self.1.notified().await;
        }
    }

    /// A bars stream asks its plane to read its symbol's chain ahead, and its
    /// history arrives though that read never ends (the socket's read
    /// timeout fails a blocked handler rather than hanging).
    #[test]
    fn a_bars_stream_prefetches_its_symbols_chain() {
        let plane = Arc::new(Prefetching::default());
        let views = views::Host::new(
            Vec::new,
            plane.clone() as Arc<dyn HistoryPlane>,
            Stamper::booted(),
            runtime(),
        );
        let mut socket = market_authed(market_wire_over(recording(), views, |_| {
            Reply::refusal(Code::Internal, "no read")
        }));
        market_ask(
            &mut socket,
            &json!({ "type": "stream", "id": "b1", "product": "bars", "symbols": ["equity:aapl"], "timeframe": "1m", "session": "extended" }),
        );
        let (header, _) = market_next_with(&mut socket);
        assert_eq!(header["type"], "rows", "{header}");
        // The prefetch is a task of its own: wait for it to have started.
        until("the prefetch began", || !plane.0.lock().unwrap().is_empty());
        assert_eq!(*plane.0.lock().unwrap(), ["equity:AAPL"]);
    }

    #[test]
    fn a_snapshot_boots_stream_is_the_recording_then_its_status() {
        let mut socket = market_authed(market_wire(recording(), |_| {
            Reply::refusal(Code::Internal, "no read")
        }));
        market_ask(
            &mut socket,
            &json!({ "type": "stream", "id": "b1", "product": "bars", "symbols": ["equity:aapl"], "timeframe": "1m", "session": "extended" }),
        );
        let (mut history, mut status) = (Vec::new(), Value::Null);
        while status["provider"] != "store" || status["liveness"] != "not_connected" {
            let (header, arrow) = market_next_with(&mut socket);
            match header["type"].as_str() {
                Some("rows") => {
                    assert_eq!(header["history"], true, "{header}");
                    history.extend(ipc_bars(&arrow).into_iter().map(|row| (row.0, row.3)));
                }
                Some("status") => status = header,
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(history, [(600, true), (660, true), (720, true)]);
        assert!(status["error"].is_null(), "{status}");
    }

    /// A stream with ADJ on hears the recording of the pane that had it on.
    #[test]
    fn a_snapshot_boots_stream_keeps_its_adjustment() {
        let mut socket = market_authed(market_wire(recording(), |_| {
            Reply::refusal(Code::Internal, "no read")
        }));
        market_ask(
            &mut socket,
            &json!({ "type": "stream", "id": "b1", "product": "bars", "symbols": ["equity:AAPL"], "timeframe": "1m", "session": "extended", "adjustment": "split-dividend-spinoff" }),
        );
        // The recording's status may come first.
        let arrow = loop {
            let (header, arrow) = market_next_with(&mut socket);
            if header["type"] == "rows" {
                break arrow;
            }
            assert_eq!(header["type"], "status", "{header}");
        };
        let times: Vec<_> = ipc_bars(&arrow).into_iter().map(|row| row.0).collect();
        assert_eq!(times, [600]);
    }

    #[test]
    fn a_snapshot_boots_get_is_the_recording_in_the_span() {
        let mut socket = market_authed(market_wire(recording(), |_| {
            Reply::refusal(Code::Internal, "no read")
        }));
        market_ask(
            &mut socket,
            &json!({ "type": "get", "id": "g1", "product": "bars", "query": "symbols=equity:aapl&timeframe=1m&from=660&to=780&limit=10000&store_only=1&session=extended" }),
        );
        let (header, arrow) = market_next_with(&mut socket);
        assert_eq!(
            header,
            json!({ "type": "rows", "id": "g1", "cursor": null, "seq": 1 })
        );
        let times: Vec<_> = ipc_bars(&arrow).into_iter().map(|row| row.0).collect();
        assert_eq!(times, [660, 720]);
    }

    /// A recorded `get` keeps `at`, `limit` and every word beside its span, so
    /// `at=T` never answers bars closing after T. Each word is the wire's:
    /// honoured, else a 400 naming it.
    #[test]
    fn a_snapshot_boots_get_honours_or_refuses_each_word() {
        let mut socket = market_authed(market_wire(recording(), |_| {
            Reply::refusal(Code::Internal, "no read")
        }));
        let mut get = |query: &str| {
            // A get naming no session reads the equity's default, regular: the recording's extended rows are asked for.
            let session = if query.contains("session=") {
                ""
            } else {
                "&session=extended"
            };
            market_ask(
                &mut socket,
                &json!({ "type": "get", "id": "g", "product": "bars", "query": format!("symbols=equity:AAPL&timeframe=1m&{query}{session}") }),
            );
            market_next_with(&mut socket)
        };
        for (query, times) in [
            ("from=0&at=721", vec![600, 660]),
            ("limit=2", vec![660, 720]),
            ("limit=2&to=720", vec![600, 660]),
            ("from=1970-01-01", vec![]),
            ("from=1969-12-31&to=1969-12-31", vec![600, 660, 720]),
            ("from=0&to=780&adjustment=split-dividend-spinoff", vec![600]),
            ("from=0&to=780&session=extended", vec![600, 660, 720]),
            ("from=0&to=780&session=regular", vec![660]),
        ] {
            let (header, arrow) = get(query);
            assert_eq!(header["type"], "rows", "{query}: {header}");
            let got: Vec<_> = ipc_bars(&arrow).into_iter().map(|row| row.0).collect();
            assert_eq!(got, times, "{query}");
        }
        for (query, word) in [
            ("from=0&to=780&provider=alpaca", "provider"),
            ("from=0&to=780&refresh=1", "refresh"),
            ("from=0&to=780&class=crypto", "class"),
            ("from=bogus&to=780", "from"),
            ("from=0&to=780&at=700", "at"),
            ("limit=2&at=700", "at"),
            ("from=0&to=780&limit=2", "limit"),
            ("from=0&to=780&bogus=1", "bogus"),
        ] {
            let (header, arrow) = get(query);
            assert_eq!(
                (&header["type"], &header["status"]),
                (&json!("error"), &json!(400)),
                "{query}: {header}"
            );
            assert!(
                header["error"]["reason"]
                    .as_str()
                    .is_some_and(|why| why.contains(word)),
                "{query}: {header}"
            );
            assert!(arrow.is_empty(), "{query}");
        }
    }

    #[test]
    fn a_subscription_on_an_uncharted_pair_is_history_then_live_then_status() {
        use crate::data::static_pipeline_tests::{Rig, T0};
        let rig = Rig::new();
        let mut socket = market_authed(market_wire(rig.pipeline.subscriber(), |_| {
            Reply::refusal(Code::Internal, "no read")
        }));
        market_ask(
            &mut socket,
            &json!({ "type": "stream", "id": "b1", "product": "bars", "symbols": ["equity:aapl"], "timeframe": "1m", "session": "extended" }),
        );
        let (header, arrow) = market_next_with(&mut socket);
        assert_eq!(
            (&header["type"], &header["id"], &header["history"]),
            (&json!("rows"), &json!("b1"), &json!(true)),
            "{header}"
        );
        let history = ipc_bars(&arrow);
        assert!(
            !history.is_empty() && history.iter().all(|row| row.3),
            "{history:?}"
        );
        let (mut live, mut status) = (false, Value::Null);
        socket
            .get_mut()
            .set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap();
        rig.streams(1);
        rig.at(T0 + 61);
        let deadline = std::time::Instant::now() + HANG;
        while !(live && status["provider"] == "alpaca") && std::time::Instant::now() < deadline {
            rig.vendor
                .publish(taji_trading::hub::fake::FakeStream::closed_bar(T0, 187.5));
            while let Ok(Message::Binary(bytes)) = socket.read() {
                let length = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
                let header: Value = serde_json::from_slice(&bytes[4..4 + length]).unwrap();
                market_conforms("kernel", &header);
                match header["type"].as_str() {
                    Some("rows") => {
                        assert_eq!(header["history"], false, "{header}");
                        live |= ipc_bars(&bytes[4 + length..]).iter().any(|row| row.0 == T0);
                    }
                    Some("status") => status = header,
                    other => panic!("{other:?}"),
                }
            }
        }
        assert!(live, "no live row");
        assert_eq!(status["id"], "b1", "{status}");
        assert_eq!(status["provider"], "alpaca", "{status}");
        assert!(status["last_tick_utc"].is_i64(), "{status}");
    }

    #[test]
    fn a_get_takes_the_products_the_http_route_takes() {
        let mut socket = market_authed(market_wire(Subscriber::none(), |request| {
            Reply::json(200, &json!({ "path": request.path }))
        }));
        for (seq, product) in ["economic", "ipos", "series"].into_iter().enumerate() {
            market_ask(
                &mut socket,
                &json!({ "type": "get", "id": product, "product": product, "query": "from=1" }),
            );
            let (frame, _) = market_next_with(&mut socket);
            assert_eq!(
                frame,
                json!({ "type": "json", "seq": seq + 1, "id": product, "body": { "path": format!("/get/{product}?from=1") } })
            );
        }
    }

    #[test]
    fn a_get_is_the_reads_arrow_page_and_a_refusal_its_body() {
        let page = {
            let schema = Arc::new(arrow::datatypes::Schema::new_with_metadata(
                read::bars_stream_schema().fields().clone(),
                HashMap::from([("cursor".to_string(), "abc".to_string())]),
            ));
            let batch = arrow::array::RecordBatch::new_empty(schema);
            read::encode_ipc(&batch)
        };
        let body = page.clone();
        let mut socket = market_authed(market_wire(Subscriber::none(), move |request| {
            assert_eq!(request.token.as_deref(), Some(TOKEN));
            if request.path == "/get/bars?symbols=equity:AAPL&timeframe=1m"
                || request.path == "/get/chains?symbols=equity:AAPL"
                || request.path == "/get/trades?symbols=equity:AAPL"
            {
                Reply {
                    status: 200,
                    content_type: crate::wire::data::ARROW,
                    body: body.clone(),
                    pending: None,
                    served: Vec::new(),
                    data_origin: Vec::new(),
                }
            } else if request.path == "/get/statistics?symbols=equity:AAPL" {
                Reply::json(200, &json!({ "rows": [{ "kind": "high" }] }))
            } else {
                Reply::json(
                    409,
                    &json!({ "error": "fetch_first", "reason": "fetch it first" }),
                )
            }
        }));
        market_ask(
            &mut socket,
            &json!({ "type": "get", "id": "g1", "product": "bars", "query": "symbols=equity:AAPL&timeframe=1m" }),
        );
        let (header, arrow) = market_next_with(&mut socket);
        assert_eq!(
            header,
            json!({ "type": "rows", "seq": 1, "id": "g1", "cursor": "abc" })
        );
        assert_eq!(arrow, page, "the read's bytes, unchanged");
        market_ask(
            &mut socket,
            &json!({ "type": "get", "id": "g2", "product": "bars", "query": "symbols=equity:MSFT" }),
        );
        assert_eq!(
            market_next_with(&mut socket),
            (
                json!({ "type": "error", "seq": 2, "id": "g2", "status": 409, "error": { "error": "fetch_first", "reason": "fetch it first" } }),
                Vec::new()
            )
        );
        market_ask(
            &mut socket,
            &json!({ "type": "get", "id": "c1", "product": "chains", "query": "symbols=equity:AAPL" }),
        );
        assert_eq!(
            market_next_with(&mut socket),
            (
                json!({ "type": "rows", "seq": 3, "id": "c1", "cursor": "abc" }),
                page.clone()
            ),
            "a chains get is GET /get/chains"
        );
        for (seq, (product, status, error)) in
            [("depth", 400, "bad_ask"), ("bogus", 400, "bad_ask")]
                .into_iter()
                .enumerate()
        {
            market_ask(
                &mut socket,
                &json!({ "type": "stream", "id": "q1", "product": product, "symbols": ["AAPL"], "timeframe": "1m" }),
            );
            let (frame, _) = market_next_with(&mut socket);
            assert_eq!(
                (
                    &frame["type"],
                    &frame["seq"],
                    &frame["status"],
                    &frame["error"]["error"]
                ),
                (
                    &json!("error"),
                    &json!(seq + 4),
                    &json!(status),
                    &json!(error)
                ),
                "{product}: {frame}"
            );
        }
        market_ask(
            &mut socket,
            &json!({ "type": "get", "id": "g3", "product": "trades", "query": "symbols=equity:AAPL" }),
        );
        assert_eq!(
            market_next_with(&mut socket),
            (
                json!({ "type": "rows", "seq": 6, "id": "g3", "cursor": "abc" }),
                page.clone()
            ),
            "an Arrow product other than bars is its rows frame"
        );
        market_ask(
            &mut socket,
            &json!({ "type": "get", "id": "g4", "product": "statistics", "query": "symbols=equity:AAPL" }),
        );
        assert_eq!(
            market_next_with(&mut socket),
            (
                json!({ "type": "json", "seq": 7, "id": "g4", "body": { "rows": [{ "kind": "high" }] } }),
                Vec::new()
            ),
            "a JSON product is its parsed body in a json frame"
        );
        market_ask(
            &mut socket,
            &json!({ "type": "get", "id": "g5", "product": "bogus", "query": "" }),
        );
        let (frame, _) = market_next_with(&mut socket);
        assert_eq!(
            (&frame["status"], &frame["error"]["error"]),
            (&json!(400), &json!("bad_ask")),
            "{frame}"
        );
        assert!(
            frame["error"]["reason"]
                .as_str()
                .is_some_and(|why| why.contains("statistics") && why.contains("bars")),
            "{frame}"
        );
    }

    /// A plane whose tick streams are the feeds it holds, the last first; then
    /// `not_served`.
    struct Ticking(Mutex<Vec<Feed>>);

    #[async_trait::async_trait]
    impl taji_trading::hub::HistoryPlane for Ticking {
        fn stream(&self, ask: &StreamAsk, _policy: &Policy) -> Result<Feed, ReadError> {
            self.0.lock().unwrap().pop().ok_or(ReadError::NotServed {
                tried: Vec::new(),
                product: ask.product,
                class: Some(InstrumentClass::Equity),
                skipped: Vec::new(),
                reason: "nothing streams it".into(),
            })
        }
    }

    /// The next frame of subscription `id`, header and Arrow, held to the
    /// contract, within [`HANG`]: past it, a panic naming every header
    /// seen meanwhile. The socket's read timeout is left as it was.
    fn next_of(socket: &mut Client, id: &str) -> (Value, Vec<u8>) {
        let deadline = std::time::Instant::now() + HANG;
        let before = socket.get_ref().read_timeout().unwrap();
        let mut seen = Vec::new();
        let found = loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                break Err("the deadline passed".to_string());
            }
            socket.get_mut().set_read_timeout(Some(left)).unwrap();
            match socket.read() {
                Ok(Message::Binary(bytes)) => {
                    let (header, arrow) = split(&bytes);
                    market_conforms("kernel", &header);
                    if header["id"] == id {
                        break Ok((header, arrow));
                    }
                    seen.push(header);
                }
                Ok(Message::Ping(_)) => {}
                Ok(other) => break Err(format!("a {other:?}")),
                Err(error) => break Err(error.to_string()),
            }
        };
        socket.get_mut().set_read_timeout(before).unwrap();
        found.unwrap_or_else(|why| panic!("no frame of {id} ({why}); seen: {seen:?}"))
    }

    /// A depth, trades and status stream each answer an Arrow `rows` frame on
    /// its product's schema, a book keeping its newest, then its symbol's live
    /// status; a stream nothing serves is its refusal.
    #[test]
    fn a_tick_stream_is_arrow_rows_on_its_schema_then_its_status() {
        use arrow::array::AsArray;
        use arrow::datatypes::Int64Type;
        use taji_brokerage::reference::{depth, status as halts};
        use taji_trading::hub::{TickEvent, stream_schema};
        let feed = |product| {
            Feed::fed(
                product,
                &crate::it("equity:AAPL"),
                EquitySession::H24,
                taji_databento::provider(),
            )
        };
        let ((books, depth_feed), (prints, trades_feed), (halted, status_feed)) = (
            feed(DataProduct::Depth),
            feed(DataProduct::Trades),
            feed(DataProduct::Status),
        );
        for at in [1, 2] {
            let book = depth::to_batch(&[depth::Row {
                symbol: "AAPL".into(),
                ts_event: at,
                ts_init: at,
                side: Some("bid".into()),
                ..depth::Row::default()
            }]);
            books.send(TickEvent::Batch(book.unwrap())).unwrap();
        }
        prints
            .send(TickEvent::Trade(taji_brokerage::TradeTick {
                symbol: "AAPL".into(),
                class: InstrumentClass::Equity,
                provider: taji_databento::provider(),
                price: rust_decimal::Decimal::new(2135, 1),
                size: None,
                exchange: None,
                conditions: Vec::new(),
                ts_event: Some(3),
                ts_init: 3,
                delayed: Some(false),
                last_eligible: None,
                aggressor: None,
                off_exchange: None,
                bid: None,
                ask: None,
                side: None,
            }))
            .unwrap();
        let halt = halts::to_batch(&[halts::Row {
            symbol: "AAPL".into(),
            ts_event: 4,
            ts_init: 4,
            action: Some("halted".into()),
            ..halts::Row::default()
        }]);
        halted.send(TickEvent::Batch(halt.unwrap())).unwrap();
        let plane = Arc::new(Ticking(Mutex::new(vec![
            status_feed,
            trades_feed,
            depth_feed,
        ])));
        let views = views::Host::new(Vec::new, plane, Stamper::booted(), runtime());
        let mut socket = market_authed(market_wire_over(Subscriber::none(), views, |_| {
            Reply::json(200, &json!({}))
        }));
        for (id, product, init) in [("d1", "depth", 2), ("t1", "trades", 3), ("s1", "status", 4)] {
            market_ask(
                &mut socket,
                &json!({ "type": "stream", "id": id, "product": product, "symbols": ["equity:aapl", "equity:AAPL"], "session": "24h" }),
            );
            let (header, arrow) = next_of(&mut socket, id);
            assert_eq!(
                (&header["type"], &header["history"]),
                (&json!("rows"), &json!(false)),
                "{header}"
            );
            let rows = read::decode_ipc(&arrow).unwrap();
            let schema = stream_schema(DataProduct::of_wire(product).unwrap()).unwrap();
            assert_eq!(rows.schema().fields(), schema.fields(), "{product}");
            let inits = rows
                .column_by_name("ts_init")
                .unwrap()
                .as_primitive::<Int64Type>();
            assert_eq!(
                inits.values().to_vec(),
                [init],
                "{product}: the newest book alone"
            );
            let (said, _) = next_of(&mut socket, id);
            assert_eq!(
                (
                    &said["type"],
                    &said["symbol"],
                    &said["provider"],
                    &said["liveness"],
                    &said["error"]
                ),
                (
                    &json!("status"),
                    &json!("equity:AAPL"),
                    &json!("databento"),
                    &json!("live"),
                    &Value::Null
                ),
                "{said}"
            );
        }
        market_ask(
            &mut socket,
            &json!({ "type": "stream", "id": "x1", "product": "statistics", "symbols": ["equity:AAPL"] }),
        );
        let (refused, _) = next_of(&mut socket, "x1");
        assert_eq!(
            (
                &refused["type"],
                &refused["status"],
                &refused["error"]["error"]
            ),
            (&json!("error"), &json!(501), &json!("not_served")),
            "{refused}"
        );
        drop((books, prints, halted));
    }

    /// An `option_flow` stream frames each print the hub classed on the `option_flow` schema.
    #[test]
    fn an_option_flow_stream_frames_its_classed_prints() {
        use arrow::array::AsArray;
        use taji_brokerage::reference::option_flow;
        use taji_trading::hub::TickEvent;
        use taji_trading::hub::fake::{FakeStream, hub_over_many, want};
        let _vendors = super::super::fixture::composed();
        let uw = taji_unusual_whales::provider();
        let (hub, (sender, _)) = runtime().block_on(async {
            let hub = hub_over_many(vec![(uw, FakeStream::new())]);
            let served = hub.serve_ticks_asked();
            (hub, served)
        });
        want(&hub, vec![uw]);
        let views = views::Host::new(Vec::new, hub, Stamper::booted(), runtime());
        let mut socket = market_authed(market_wire_over(Subscriber::none(), views, |_| {
            Reply::json(200, &json!({}))
        }));
        market_ask(
            &mut socket,
            &json!({ "type": "stream", "id": "f1", "product": "option_flow", "symbols": ["equity:SPY"] }),
        );
        until("an upstream opened", || sender.lock().unwrap().is_some());
        let tx = sender.lock().unwrap().clone().unwrap();
        let d = |s: &str| s.parse::<rust_decimal::Decimal>().unwrap();
        tx.send(TickEvent::OptionPrint(read::OptionPrint {
            symbol: "SPY".into(),
            contract: "SPY261218C00600000".into(),
            price: d("10.07"),
            size: Some(d("2")),
            bid: Some(d("10")),
            ask: Some(d("10.10")),
            multiplier: None,
            exchange: None,
            conditions: None,
            ts_event: 1,
            ts_init: 1,
            delayed: None,
        }))
        .unwrap();
        let (header, arrow) = loop {
            let (header, arrow) = next_of(&mut socket, "f1");
            if header["type"] == "rows" {
                break (header, arrow);
            }
        };
        assert_eq!(header["history"], json!(false), "{header}");
        let rows = read::decode_ipc(&arrow).unwrap();
        assert_eq!(rows.schema().fields(), option_flow::schema().fields());
        let side_by = rows.column_by_name("side_by").unwrap().as_string::<i32>();
        assert_eq!(side_by.value(0), "quote");
    }

    /// A `chains` stream takes a live chain's words onto the hub's one upstream and frames its
    /// rows on `chains_schema`; a chain's word on another product is refused by name.
    #[test]
    fn a_chains_stream_opens_its_expiry_and_frames_the_chain() {
        use taji_trading::hub::TickEvent;
        use taji_trading::hub::fake::{FakeStream, hub_over_many, want};
        let _vendors = super::super::fixture::composed();
        let tradestation = taji_tradestation::provider();
        let (hub, (sender, asked)) = runtime().block_on(async {
            let hub = hub_over_many(vec![(tradestation, FakeStream::new())]);
            let served = hub.serve_ticks_asked();
            (hub, served)
        });
        want(&hub, vec![tradestation]);
        let views = views::Host::new(Vec::new, hub, Stamper::booted(), runtime());
        let mut socket = market_authed(market_wire_over(Subscriber::none(), views, |_| {
            Reply::json(200, &json!({}))
        }));
        market_ask(
            &mut socket,
            &json!({ "type": "stream", "id": "c1", "product": "chains", "symbols": ["equity:AAPL"], "expiry": "2026-12-18" }),
        );
        until("an upstream opened", || sender.lock().unwrap().is_some());
        let tx = sender.lock().unwrap().clone().unwrap();
        let expiries: Vec<_> = asked.lock().unwrap().iter().map(|ask| ask.expiry).collect();
        assert_eq!(expiries, [Some(jiff::civil::date(2026, 12, 18))]);
        tx.send(TickEvent::Batch(arrow::array::RecordBatch::new_empty(
            taji_brokerage::read::chains_schema(),
        )))
        .unwrap();
        let (header, arrow) = loop {
            let (header, arrow) = next_of(&mut socket, "c1");
            if header["type"] == "rows" {
                break (header, arrow);
            }
        };
        assert_eq!(header["history"], json!(false), "{header}");
        let rows = read::decode_ipc(&arrow).unwrap();
        assert_eq!(
            rows.schema().fields(),
            taji_brokerage::read::chains_schema().fields()
        );
        market_ask(
            &mut socket,
            &json!({ "type": "stream", "id": "q1", "product": "quotes", "symbols": ["equity:AAPL"], "session": "24h", "expiry": "2026-12-18" }),
        );
        let (refused, _) = next_of(&mut socket, "q1");
        assert_eq!(
            (
                &refused["type"],
                &refused["status"],
                &refused["error"]["error"],
                &refused["error"]["reason"]
            ),
            (
                &json!("error"),
                &json!(400),
                &json!("bad_ask"),
                &json!("a quotes stream does not take expiry")
            ),
            "{refused}"
        );
    }

    /// A depth stream with `ticks` frames its book summed onto rows of that many ticks, each row
    /// stating its `step`; `levels` keeps that many rows a side. A word out of range, or on another
    /// product's stream, is its refusal.
    #[test]
    fn a_depth_stream_with_ticks_frames_folded_rows() {
        use arrow::array::AsArray;
        use taji_brokerage::reference::depth;
        use taji_trading::hub::TickEvent;
        let (books, feed) = Feed::fed(
            DataProduct::Depth,
            &crate::it("equity:AAPL"),
            EquitySession::H24,
            taji_databento::provider(),
        );
        let level = |side: &str, level, price: i64, size: i64| depth::Row {
            symbol: "AAPL".into(),
            ts_event: 1,
            ts_init: 1,
            side: Some(side.into()),
            level,
            price: Some(rust_decimal::Decimal::new(price, 2)),
            size: Some(rust_decimal::Decimal::from(size)),
            count: None,
            ..depth::Row::default()
        };
        let book = depth::to_batch(&[
            level("bid", 0, 10004, 1),
            level("bid", 1, 10001, 2),
            level("bid", 2, 9996, 4),
            level("ask", 0, 10006, 8),
            level("ask", 1, 10011, 16),
        ])
        .unwrap();
        books.send(TickEvent::Batch(book)).unwrap();
        let plane = Arc::new(Ticking(Mutex::new(vec![feed])));
        let views = views::Host::new(Vec::new, plane, Stamper::booted(), runtime());
        let mut socket = market_authed(market_wire_over(Subscriber::none(), views, |_| {
            Reply::json(200, &json!({}))
        }));
        market_ask(
            &mut socket,
            &json!({ "type": "stream", "id": "d1", "product": "depth", "symbols": ["equity:AAPL"], "session": "24h", "ticks": 5, "levels": 2 }),
        );
        let (header, arrow) = next_of(&mut socket, "d1");
        assert_eq!(header["type"], "rows", "{header}");
        let rows = read::decode_ipc(&arrow).unwrap();
        let cell = |name: &str| rows.column_by_name(name).unwrap();
        let sides: Vec<&str> = cell("side").as_string::<i32>().iter().flatten().collect();
        let prices: Vec<_> = (0..rows.num_rows())
            .map(|i| {
                read::dec_at(cell("price").as_primitive(), i)
                    .unwrap()
                    .to_string()
            })
            .collect();
        let steps: Vec<_> = (0..rows.num_rows())
            .map(|i| {
                read::dec_at(cell("step").as_primitive(), i)
                    .unwrap()
                    .to_string()
            })
            .collect();
        assert_eq!(sides, ["bid", "bid", "ask", "ask"]);
        assert_eq!(prices, ["100", "99.95", "100.05", "100.1"]);
        assert_eq!(steps, ["0.05"; 4]);
        for (id, product, word, value, why) in [
            (
                "r1",
                "depth",
                "ticks",
                0,
                "ticks is a whole number 1 to 1000: not 0",
            ),
            (
                "r2",
                "depth",
                "ticks",
                1001,
                "ticks is a whole number 1 to 1000: not 1001",
            ),
            (
                "r3",
                "depth",
                "levels",
                0,
                "levels is a whole number 1 to 1000: not 0",
            ),
            (
                "r4",
                "trades",
                "ticks",
                5,
                "ticks: only a depth stream takes it",
            ),
        ] {
            market_ask(
                &mut socket,
                &json!({ "type": "stream", "id": id, "product": product, "symbols": ["equity:AAPL"], "session": "24h", word: value }),
            );
            let (refused, _) = next_of(&mut socket, id);
            assert_eq!(
                (
                    &refused["type"],
                    &refused["status"],
                    &refused["error"]["error"],
                    &refused["error"]["reason"]
                ),
                (&json!("error"), &json!(400), &json!("bad_ask"), &json!(why)),
                "{refused}"
            );
        }
        drop(books);
    }

    /// The Ladder's book, a `/ws/market` depth stream, never opens a composite: a `composite`
    /// member is a word no depth stream takes, refused before any hub ask.
    #[test]
    fn a_market_depth_stream_opens_no_composite() {
        struct Asked(Mutex<Vec<Policy>>);
        #[async_trait::async_trait]
        impl taji_trading::hub::HistoryPlane for Asked {
            fn stream(&self, ask: &StreamAsk, policy: &Policy) -> Result<Feed, ReadError> {
                self.0.lock().unwrap().push(*policy);
                Err(ReadError::NotServed {
                    tried: Vec::new(),
                    product: ask.product,
                    class: Some(InstrumentClass::Crypto),
                    skipped: Vec::new(),
                    reason: "nothing streams it".into(),
                })
            }
        }
        let plane = Arc::new(Asked(Mutex::new(Vec::new())));
        let views = views::Host::new(Vec::new, plane.clone(), Stamper::booted(), runtime());
        let mut socket = market_authed(market_wire_over(Subscriber::none(), views, |_| {
            Reply::json(200, &json!({}))
        }));
        market_ask(
            &mut socket,
            &json!({ "type": "stream", "id": "c1", "product": "depth", "symbols": ["crypto:BTC/USD"], "composite": "1" }),
        );
        let (refused, _) = next_of(&mut socket, "c1");
        assert_eq!(
            (&refused["status"], &refused["error"]["error"]),
            (&json!(400), &json!("bad_ask")),
            "{refused}"
        );
        assert!(
            plane.0.lock().unwrap().iter().all(|p| !p.composite),
            "no composite asked"
        );
    }

    /// A depth book no asked item owns cannot be folded: the stream ends with its `error` frame.
    #[test]
    fn a_depth_stream_that_cannot_fold_ends_with_an_error_frame() {
        use taji_brokerage::reference::depth;
        use taji_trading::hub::TickEvent;
        let (books, feed) = Feed::fed(
            DataProduct::Depth,
            &crate::it("equity:AAPL"),
            EquitySession::H24,
            taji_databento::provider(),
        );
        let stray = depth::to_batch(&[depth::Row {
            symbol: "MSFT".into(),
            ts_event: 1,
            ts_init: 1,
            side: Some("bid".into()),
            ..depth::Row::default()
        }])
        .unwrap();
        books.send(TickEvent::Batch(stray)).unwrap();
        let plane = Arc::new(Ticking(Mutex::new(vec![feed])));
        let views = views::Host::new(Vec::new, plane, Stamper::booted(), runtime());
        let mut socket = market_authed(market_wire_over(Subscriber::none(), views, |_| {
            Reply::json(200, &json!({}))
        }));
        market_ask(
            &mut socket,
            &json!({ "type": "stream", "id": "d1", "product": "depth", "symbols": ["equity:AAPL"], "session": "24h", "ticks": 5 }),
        );
        let (ended, _) = loop {
            let (header, arrow) = next_of(&mut socket, "d1");
            if header["type"] != "status" {
                break (header, arrow);
            }
        };
        assert_eq!(
            (&ended["type"], &ended["status"], &ended["error"]["error"]),
            (&json!("error"), &json!(500), &json!("internal")),
            "{ended}"
        );
        drop(books);
    }

    /// [`Ticking`], every UTC date of the last fortnight a daily bar closing at 100.
    struct Dated(Ticking);

    #[async_trait::async_trait]
    impl taji_trading::hub::HistoryPlane for Dated {
        fn stream(&self, ask: &StreamAsk, policy: &Policy) -> Result<Feed, ReadError> {
            self.0.stream(ask, policy)
        }

        async fn fetch(
            &self,
            ask: &taji_brokerage::Get,
            _: &Policy,
            _: &taji_trading::hub::store::Paid,
        ) -> Result<taji_brokerage::Answer, ReadError> {
            if ask.timeframe != Some(taji_types::Timeframe::Daily) {
                return Err(ReadError::NotServed {
                    tried: Vec::new(),
                    product: ask.product,
                    class: Some(InstrumentClass::Equity),
                    skipped: Vec::new(),
                    reason: "daily bars alone".into(),
                });
            }
            let today = taji_types::clock::now().as_second().div_euclid(86_400) * 86_400;
            let bars: Vec<OHLCV> = (0..15)
                .map(|k| OHLCV {
                    time: today - k * 86_400,
                    close: rust_decimal::Decimal::ONE_HUNDRED,
                    ..OHLCV::default()
                })
                .filter(|bar| ask.from.is_none_or(|from| bar.time >= from) && bar.time < ask.to)
                .rev()
                .collect();
            Ok(taji_trading::hub::bars_answer(ask, None, &bars))
        }
    }

    /// A tick stream's status carries its symbol's previous close, as
    /// `get/quotes`' `prev_close` states it.
    #[test]
    fn a_tick_streams_status_carries_its_previous_close() {
        use taji_trading::hub::TickEvent;
        let (prints, feed) = Feed::fed(
            DataProduct::Trades,
            &crate::it("equity:AAPL"),
            EquitySession::H24,
            taji_databento::provider(),
        );
        let plane = Arc::new(Dated(Ticking(Mutex::new(vec![feed]))));
        let views = views::Host::new(Vec::new, plane, Stamper::booted(), runtime());
        let mut socket = market_authed(market_wire_over(Subscriber::none(), views, |_| {
            Reply::json(200, &json!({}))
        }));
        market_ask(
            &mut socket,
            &json!({ "type": "stream", "id": "t1", "product": "trades", "symbols": ["equity:AAPL"], "session": "24h" }),
        );
        prints
            .send(TickEvent::Trade(taji_brokerage::TradeTick {
                symbol: "AAPL".into(),
                class: InstrumentClass::Equity,
                provider: taji_databento::provider(),
                price: rust_decimal::Decimal::new(2135, 1),
                size: None,
                exchange: None,
                conditions: Vec::new(),
                ts_event: Some(3),
                ts_init: 3,
                delayed: Some(false),
                last_eligible: None,
                aggressor: None,
                off_exchange: None,
                bid: None,
                ask: None,
                side: None,
            }))
            .unwrap();
        let said = loop {
            let (header, _) = next_of(&mut socket, "t1");
            if header["type"] == "status" && !header["prev_close"].is_null() {
                break header;
            }
        };
        assert_eq!(
            (&said["prev_close"], &said["liveness"]),
            (&json!("100"), &json!("live")),
            "{said}"
        );
        drop(prints);
    }

    /// [`Ticking`], every read pending forever.
    struct Unanswered(Ticking);

    #[async_trait::async_trait]
    impl taji_trading::hub::HistoryPlane for Unanswered {
        fn stream(&self, ask: &StreamAsk, policy: &Policy) -> Result<Feed, ReadError> {
            self.0.stream(ask, policy)
        }

        async fn fetch(
            &self,
            _: &taji_brokerage::Get,
            _: &Policy,
            _: &taji_trading::hub::store::Paid,
        ) -> Result<taji_brokerage::Answer, ReadError> {
            std::future::pending().await
        }
    }

    /// A tick stream's ticks flow while its previous close's read is
    /// pending: the tape never waits on it.
    #[test]
    fn a_tick_stream_never_waits_on_its_previous_close() {
        use taji_trading::hub::TickEvent;
        let (prints, feed) = Feed::fed(
            DataProduct::Trades,
            &crate::it("equity:AAPL"),
            EquitySession::H24,
            taji_databento::provider(),
        );
        let plane = Arc::new(Unanswered(Ticking(Mutex::new(vec![feed]))));
        let views = views::Host::new(Vec::new, plane, Stamper::booted(), runtime());
        let mut socket = market_authed(market_wire_over(Subscriber::none(), views, |_| {
            Reply::json(200, &json!({}))
        }));
        market_ask(
            &mut socket,
            &json!({ "type": "stream", "id": "t1", "product": "trades", "symbols": ["equity:AAPL"], "session": "24h" }),
        );
        let (opened, _) = next_of(&mut socket, "t1");
        assert_eq!(opened["type"], "status", "{opened}");
        prints
            .send(TickEvent::Trade(taji_brokerage::TradeTick {
                symbol: "AAPL".into(),
                class: InstrumentClass::Equity,
                provider: taji_databento::provider(),
                price: rust_decimal::Decimal::new(2135, 1),
                size: None,
                exchange: None,
                conditions: Vec::new(),
                ts_event: Some(3),
                ts_init: 3,
                delayed: Some(false),
                last_eligible: None,
                aggressor: None,
                off_exchange: None,
                bid: None,
                ask: None,
                side: None,
            }))
            .unwrap();
        let rows = loop {
            let (header, _) = next_of(&mut socket, "t1");
            if header["type"] == "rows" {
                break header;
            }
            assert_eq!(header["prev_close"], Value::Null, "{header}");
        };
        assert_eq!(rows["history"], json!(false), "{rows}");
        drop(prints);
    }

    /// A tick stream that fell behind its upstream sends the rows the ring
    /// kept, with no word of the rest.
    #[test]
    fn a_lagged_tick_stream_sends_the_rows_kept_untold() {
        use taji_trading::hub::TickEvent;
        let (prints, feed) = Feed::fed(
            DataProduct::Trades,
            &crate::it("equity:AAPL"),
            EquitySession::H24,
            taji_databento::provider(),
        );
        let sent = 2000;
        for n in 1..=sent {
            prints
                .send(TickEvent::Trade(taji_brokerage::TradeTick {
                    symbol: "AAPL".into(),
                    class: InstrumentClass::Equity,
                    provider: taji_databento::provider(),
                    price: rust_decimal::Decimal::new(2135, 1),
                    size: None,
                    exchange: None,
                    conditions: Vec::new(),
                    ts_event: Some(n),
                    ts_init: n,
                    delayed: Some(false),
                    last_eligible: None,
                    aggressor: None,
                    off_exchange: None,
                    bid: None,
                    ask: None,
                    side: None,
                }))
                .unwrap();
        }
        let plane = Arc::new(Ticking(Mutex::new(vec![feed])));
        let views = views::Host::new(Vec::new, plane, Stamper::booted(), runtime());
        let mut socket = market_authed(market_wire_over(Subscriber::none(), views, |_| {
            Reply::json(200, &json!({}))
        }));
        market_ask(
            &mut socket,
            &json!({ "type": "stream", "id": "t1", "product": "trades", "symbols": ["equity:AAPL"], "session": "24h" }),
        );
        let (rows, arrow) = next_of(&mut socket, "t1");
        assert_eq!(rows["type"], "rows", "{rows}");
        let kept = read::decode_ipc(&arrow).unwrap().num_rows();
        assert!(kept < sent as usize, "{kept}");
        drop(prints);
    }

    /// A tick stream whose source is shut for its hours frames it
    /// disconnected in the source's words, and live again on its next row.
    #[test]
    fn a_shut_tick_stream_says_so_then_live_on_its_next_row() {
        use taji_trading::hub::TickEvent;
        let (prints, feed) = Feed::fed(
            DataProduct::Trades,
            &crate::it("equity:AAPL"),
            EquitySession::H24,
            taji_databento::provider(),
        );
        let said = "databento: equity trades publish 04:00 to 20:00 ET";
        prints.send(TickEvent::Shut(said.into())).unwrap();
        let plane = Arc::new(Ticking(Mutex::new(vec![feed])));
        let views = views::Host::new(Vec::new, plane, Stamper::booted(), runtime());
        let mut socket = market_authed(market_wire_over(Subscriber::none(), views, |_| {
            Reply::json(200, &json!({}))
        }));
        market_ask(
            &mut socket,
            &json!({ "type": "stream", "id": "t1", "product": "trades", "symbols": ["equity:AAPL"], "session": "24h" }),
        );
        let (shut, _) = next_of(&mut socket, "t1");
        assert_eq!(
            (
                &shut["type"],
                &shut["provider"],
                &shut["liveness"],
                &shut["error"]
            ),
            (
                &json!("status"),
                &json!("databento"),
                &json!("disconnected"),
                &json!(said)
            ),
            "{shut}"
        );
        prints
            .send(TickEvent::Trade(taji_brokerage::TradeTick {
                symbol: "AAPL".into(),
                class: InstrumentClass::Equity,
                provider: taji_databento::provider(),
                price: rust_decimal::Decimal::new(2135, 1),
                size: None,
                exchange: None,
                conditions: Vec::new(),
                ts_event: Some(1),
                ts_init: 1,
                delayed: Some(false),
                last_eligible: None,
                aggressor: None,
                off_exchange: None,
                bid: None,
                ask: None,
                side: None,
            }))
            .unwrap();
        let (rows, _) = next_of(&mut socket, "t1");
        assert_eq!(rows["type"], "rows", "{rows}");
        let (live, _) = next_of(&mut socket, "t1");
        assert_eq!(
            (&live["type"], &live["liveness"], &live["error"]),
            (&json!("status"), &json!("live"), &Value::Null),
            "{live}"
        );
        drop(prints);
    }

    /// [`Heat`](super::super::data::tests::Heat)'s store under [`Ticking`]'s streams.
    struct Heated(super::super::data::tests::Heat, Ticking);

    #[async_trait::async_trait]
    impl taji_trading::hub::HistoryPlane for Heated {
        async fn get(
            &self,
            g: &taji_brokerage::Get,
            policy: &Policy,
            now: i64,
        ) -> Result<Result<taji_brokerage::Answer, taji_brokerage::Miss>, ReadError> {
            self.0.get(g, policy, now).await
        }

        fn stream(&self, ask: &StreamAsk, policy: &Policy) -> Result<Feed, ReadError> {
            self.1.stream(ask, policy)
        }
    }

    /// A socket streaming `product` of `item` over `stored`, the feed's sender.
    fn fold_socket(
        product: DataProduct,
        stored: arrow::array::RecordBatch,
        item: &str,
    ) -> (taji_trading::hub::TickTx, Client) {
        use super::super::data::tests::Heat;
        let (tx, feed) = Feed::fed(
            product,
            &crate::it(item),
            EquitySession::H24,
            ProviderId::register("toy-heat").unwrap(),
        );
        let plane = Heated(Heat(stored), Ticking(Mutex::new(vec![feed])));
        let views = views::Host::new(Vec::new, Arc::new(plane), Stamper::booted(), runtime());
        let socket = market_authed(market_wire_over(Subscriber::none(), views, |_| {
            Reply::json(200, &json!({}))
        }));
        (tx, socket)
    }

    /// A socket streaming `toy-heat.<name>` over `stored`, the feed's sender, and the product.
    fn heat_socket(
        name: &str,
        stored: &[super::super::data::tests::HeatRow],
    ) -> (DataProduct, taji_trading::hub::TickTx, Client) {
        use super::super::data::tests::{heat, heat_rows};
        let product = heat(name);
        let (tx, socket) = fold_socket(product, heat_rows(product, stored), "index:$TOY");
        (product, tx, socket)
    }

    /// `every` streamed on `product` under id `h1`.
    fn ask_every(socket: &mut Client, product: &str, every: Value) {
        market_ask(
            socket,
            &json!({ "type": "stream", "id": "h1", "product": product, "symbols": ["index:$TOY"], "every": every }),
        );
    }

    /// Subscription `h1`'s next rows frame.
    fn next_rows(socket: &mut Client) -> arrow::array::RecordBatch {
        let arrow = loop {
            let (header, arrow) = next_of(socket, "h1");
            if header["type"] == "rows" {
                break arrow;
            }
            assert_eq!(header["type"], "status", "{header}");
        };
        read::decode_ipc(&arrow).unwrap()
    }

    /// Subscription `h1`'s next rows frame as each row's `ts_utc`, `value` and `forming`.
    fn next_folded(socket: &mut Client) -> Vec<(i64, Vec<f64>, bool)> {
        use arrow::array::AsArray;
        use arrow::datatypes::{Float64Type, Int64Type};
        let rows = next_rows(socket);
        let ts = rows
            .column_by_name("ts_utc")
            .unwrap()
            .as_primitive::<Int64Type>();
        let value = rows.column_by_name("value").unwrap().as_list::<i32>();
        let forming = rows.column_by_name("forming").unwrap().as_boolean();
        (0..rows.num_rows())
            .map(|i| {
                let cells = value.value(i);
                let cells = cells.as_primitive::<Float64Type>().values().to_vec();
                (ts.value(i), cells, forming.value(i))
            })
            .collect()
    }

    /// The UTC second of a slice of `every` s an hour past the clock's: however slow the test, the
    /// seed, which opens the clock's slice, holds none of its rows and the clock closes none.
    fn next_slice(every: i64) -> i64 {
        let now = taji_types::clock::now().as_second();
        now - now.rem_euclid(every) + 3600
    }

    #[test]
    fn a_cells_stream_with_every_frames_its_open_slice_then_each_it_closes() {
        use super::super::data::tests::heat_rows;
        use taji_trading::hub::TickEvent;
        let (product, tx, mut socket) = heat_socket("ws-every", &[]);
        ask_every(&mut socket, product.wire(), json!(5));
        let push = |rows: &[super::super::data::tests::HeatRow]| {
            tx.send(TickEvent::Batch(heat_rows(product, rows))).unwrap();
        };
        let t0 = next_slice(5);
        push(&[(t0 * 1000, 1000, vec![(100.0, 1.0), (100.25, 4.0)])]);
        assert_eq!(next_folded(&mut socket), [(t0, vec![1.0, 4.0], true)]);
        push(&[((t0 + 1) * 1000, 1000, vec![(100.25, 2.0), (100.5, 7.0)])]);
        assert_eq!(next_folded(&mut socket), [(t0, vec![1.0, 4.0, 7.0], true)]);
        push(&[((t0 + 5) * 1000, 1000, vec![(100.0, 3.0)])]);
        assert_eq!(
            next_folded(&mut socket),
            [(t0, vec![1.0, 4.0, 7.0], false), (t0 + 5, vec![3.0], true)]
        );
        drop(tx);
    }

    #[test]
    fn a_cells_stream_with_timeframe_sums_each_bar_and_frames_the_newest_forming() {
        use super::super::data::tests::{heat, heat_rows};
        use taji_trading::hub::TickEvent;
        let product = heat("ws-bars");
        crate::plugin::declare_fold(product.wire(), taji_trading::fold::Fold::Cells, &["value"]);
        let item = "crypto:BTC/USD";
        let (tx, mut socket) = fold_socket(product, heat_rows(product, &[]), item);
        market_ask(
            &mut socket,
            &json!({ "type": "stream", "id": "h1", "product": product.wire(), "symbols": [item], "timeframe": "1m" }),
        );
        let push = |rows: &[super::super::data::tests::HeatRow]| {
            tx.send(TickEvent::Batch(heat_rows(product, rows))).unwrap();
        };
        // A crypto pair's 1m bars open on UTC minutes.
        let t0 = next_slice(60);
        push(&[(t0 * 1000, 1000, vec![(100.0, 1.0), (100.25, 4.0)])]);
        assert_eq!(next_folded(&mut socket), [(t0, vec![1.0, 4.0], true)]);
        push(&[((t0 + 1) * 1000, 1000, vec![(100.25, 2.0), (100.5, 7.0)])]);
        assert_eq!(next_folded(&mut socket), [(t0, vec![1.0, 6.0, 7.0], true)]);
        push(&[((t0 + 60) * 1000, 1000, vec![(100.0, 3.0)])]);
        assert_eq!(
            next_folded(&mut socket),
            [(t0, vec![1.0, 6.0, 7.0], false), (t0 + 60, vec![3.0], true)]
        );
        drop(tx);
    }

    /// A process source's product, live and read on futures with no session declared, is served
    /// through the hub for a chart's asks of its footprint: a get and a stream at 1m extended,
    /// whose fold consumes `timeframe` and `session`.
    #[test]
    fn a_plugin_product_folded_onto_a_futures_extended_bars_is_served_through_the_hub() {
        use taji_plugin::Cx;
        use taji_plugin::vendor::{Facts, Plan, Seated, Span, TickAsk, Unit, VendorError};
        struct Footprint(&'static Facts);
        #[async_trait::async_trait]
        impl taji_plugin::vendor::Source for Footprint {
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
            async fn probe(&self, _: &Cx) -> Option<Plan> {
                None
            }
            async fn read(&self, _: &Cx, _: &Unit) -> Result<Value, VendorError> {
                Ok(json!({ "rows": [] }))
            }
            fn open_ticks(
                &self,
                cx: &Cx,
                _: &TickAsk,
                tx: taji_trading::hub::TickTx,
            ) -> Result<tokio::task::AbortHandle, VendorError> {
                Ok(cx.spawn(async move {
                    let _held = tx;
                    std::future::pending::<()>().await;
                }))
            }
        }
        let product = super::super::data::tests::heat("ws-hub-fold");
        let reads =
            [Span::History, Span::Live].map(|span| (InstrumentClass::Future, product, span));
        let facts: &'static Facts = Box::leak(Box::new(Facts {
            id: "fold-src",
            reads: Box::leak(Box::new(reads)),
            process: true,
            ..Facts::NONE
        }));
        let cache = tempfile::tempdir().unwrap();
        let store = taji_trading::hub::store::Store::new(cache.path().to_path_buf());
        let hub = runtime().block_on(async {
            taji_trading::hub::Hub::sourced(
                Vec::new(),
                vec![Arc::new(Footprint(facts))],
                runtime(),
                store.clone(),
            )
        });
        let provider = ProviderId::from_wire("fold-src").unwrap();
        taji_trading::hub::fake::reseat(&hub, provider);
        let plane: Arc<dyn HistoryPlane> = hub;

        let now = taji_types::clock::now().as_second();
        let (from, to) = (now - 7200, now - 3600);
        let path = format!(
            "/get/{}?symbols=future:ESZ26&timeframe=1m&session=extended&from={from}&to={to}",
            product.wire()
        );
        let got = super::super::data::intercept(
            &super::super::data::tests::get(&path),
            &store,
            &plane,
            now,
            &|_| None,
        )
        .unwrap();
        assert_eq!(got.status, 200, "{}", String::from_utf8_lossy(&got.body));

        let views = views::Host::new(Vec::new, plane, Stamper::booted(), runtime());
        let mut socket = market_authed(market_wire_over(Subscriber::none(), views, |_| {
            Reply::json(200, &json!({}))
        }));
        market_ask(
            &mut socket,
            &json!({ "type": "stream", "id": "h1", "product": product.wire(), "symbols": ["future:ESZ26"], "timeframe": "1m", "session": "extended" }),
        );
        let (first, _) = next_of(&mut socket, "h1");
        assert_ne!(first["type"], "error", "{first}");
    }

    #[test]
    fn a_values_stream_with_every_frames_a_slice_forming_then_final() {
        use super::super::data::tests::quotes_of;
        use arrow::array::AsArray;
        use arrow::datatypes::{Float64Type, Int64Type};
        use taji_trading::hub::TickEvent;
        let t0 = next_slice(5);
        let bids = [(t0, 1.0), (t0 + 1, 2.0), (t0 + 5, 3.0)];
        let (product, stored) = quotes_of("ws-last", &bids);
        let (tx, mut socket) = fold_socket(product, stored.clone(), "index:$TOY");
        ask_every(&mut socket, product.wire(), json!(5));
        let mut next_bids = |row: usize| {
            tx.send(TickEvent::Batch(stored.slice(row, 1))).unwrap();
            let rows = next_rows(&mut socket);
            let col = |name: &str| rows.column_by_name(name).unwrap().clone();
            let (ts, bid, forming) = (col("ts_utc"), col("bid"), col("forming"));
            (0..rows.num_rows())
                .map(|i| {
                    (
                        ts.as_primitive::<Int64Type>().value(i),
                        bid.as_primitive::<Float64Type>().value(i),
                        forming.as_boolean().value(i),
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(next_bids(0), [(t0, 1.0, true)]);
        assert_eq!(next_bids(1), [(t0, 2.0, true)]);
        assert_eq!(next_bids(2), [(t0, 2.0, false), (t0 + 5, 3.0, true)]);
    }

    /// Each frame's rows as `ts_ms`, `price` (10 places), `side`, `size` and `forming`.
    fn next_marks(socket: &mut Client) -> Vec<(i64, i128, i64, f64, bool)> {
        use arrow::array::AsArray;
        use arrow::datatypes::{Decimal128Type, Float64Type, Int64Type};
        let rows = next_rows(socket);
        let col = |name: &str| rows.column_by_name(name).unwrap().clone();
        let (ts, price, side, size) = (col("ts_ms"), col("price"), col("side"), col("size"));
        let forming = col("forming");
        (0..rows.num_rows())
            .map(|i| {
                (
                    ts.as_primitive::<Int64Type>().value(i),
                    price.as_primitive::<Decimal128Type>().value(i),
                    side.as_primitive::<Int64Type>().value(i),
                    size.as_primitive::<Float64Type>().value(i),
                    forming.as_boolean().value(i),
                )
            })
            .collect()
    }

    #[test]
    fn a_marks_stream_with_every_frames_each_closed_slice_once_and_never_the_open_one() {
        use super::super::data::tests::prints_of;
        use taji_trading::hub::TickEvent;
        let (a, b) = (100 * 10_000_000_000, 101 * 10_000_000_000);
        let t0 = next_slice(5) * 1000;
        let prints = [
            (t0 + 1_000, a, 2.0, 1),
            (t0 + 2_000, a, 3.0, 1),
            (t0 + 3_000, b, 1.0, -1),
            (t0 + 5_000, a, 4.0, 1),
            (t0 + 10_000, a, 8.0, 1),
        ];
        let stored = prints_of("ws-sum", &prints);
        let product = DataProduct::of_wire("toy-heat.ws-sum").unwrap();
        let (tx, mut socket) = fold_socket(product, stored.clone(), "index:$TOY");
        ask_every(&mut socket, product.wire(), json!(5));
        let push = |rows: std::ops::Range<usize>| {
            let rows = stored.slice(rows.start, rows.len());
            tx.send(TickEvent::Batch(rows)).unwrap();
        };
        push(0..3);
        push(3..4);
        assert_eq!(
            next_marks(&mut socket),
            [(t0, a, 1, 5.0, false), (t0, b, -1, 1.0, false)]
        );
        push(4..5);
        assert_eq!(next_marks(&mut socket), [(t0 + 5_000, a, 1, 4.0, false)]);
    }

    #[test]
    fn a_marks_stream_frames_a_slice_once_its_end_has_passed_with_no_row_after_it() {
        use super::super::data::tests::prints_of;
        use taji_trading::hub::TickEvent;
        let a = 100 * 10_000_000_000;
        let none = prints_of("ws-sum-clock", &[]);
        let product = DataProduct::of_wire("toy-heat.ws-sum-clock").unwrap();
        let (tx, mut socket) = fold_socket(product, none, "index:$TOY");
        ask_every(&mut socket, product.wire(), json!("0.25"));
        // Timed off the ask, not the socket's setup, so the seed's slice is not yet past it.
        let at = (taji_types::clock::now().as_millisecond().div_euclid(250) + 4) * 250;
        let pushed = prints_of("ws-sum-clock", &[(at, a, 2.0, 1), (at + 10, a, 3.0, 1)]);
        tx.send(TickEvent::Batch(pushed)).unwrap();
        assert_eq!(next_marks(&mut socket), [(at, a, 1, 5.0, false)]);
    }

    #[test]
    fn a_cells_streams_first_frame_holds_the_stored_rows_of_its_open_slice() {
        let now = taji_types::clock::now().as_second();
        let hour = now - now.rem_euclid(3600);
        let stored = [
            ((hour - 1) * 1000, 1000, vec![(100.0, 9.0)]),
            (hour * 1000, 1000, vec![(100.0, 1.0), (100.25, 4.0)]),
        ];
        let (product, tx, mut socket) = heat_socket("ws-seed", &stored);
        ask_every(&mut socket, product.wire(), json!("3600"));
        assert_eq!(next_folded(&mut socket), [(hour, vec![1.0, 4.0], true)]);
        drop(tx);
    }

    /// A push is typed off its JSON rows as a plugin's are ([`DataProduct::batch`]), not as the
    /// store's answer is.
    #[test]
    fn a_seeded_cells_stream_folds_the_next_push_into_its_open_slice() {
        use taji_trading::hub::TickEvent;
        let now = taji_types::clock::now().as_second();
        let hour = now - now.rem_euclid(3600);
        let stored = [(hour * 1000, 1000, vec![(100.0, 1.0), (100.25, 4.0)])];
        let (product, tx, mut socket) = heat_socket("ws-seed-push", &stored);
        ask_every(&mut socket, product.wire(), json!(3600));
        assert_eq!(next_folded(&mut socket), [(hour, vec![1.0, 4.0], true)]);
        let push = |ts: i64, prices: Value, values: Value| {
            let rows = json!([{
                "ts_utc": ts, "ts_ms": ts * 1000, "span_ms": 1000, "step": "0.25",
                "price": prices, "value": values,
                "knowable_utc": ts + 1, "recorded": false, "version": "0.1.0",
            }]);
            tx.send(TickEvent::Batch(product.batch(&rows).unwrap()))
                .unwrap();
        };
        push(hour + 1, json!(["100.25", "100.5"]), json!([2.0, 7.0]));
        assert_eq!(
            next_folded(&mut socket),
            [(hour, vec![1.0, 4.0, 7.0], true)]
        );
        push(hour + 3600, json!(["100.0"]), json!([3.0]));
        assert_eq!(
            next_folded(&mut socket),
            [
                (hour, vec![1.0, 4.0, 7.0], false),
                (hour + 3600, vec![3.0], true)
            ]
        );
        drop(tx);
    }

    /// The seed opens the clock's slice before the last row of the slice before it is pushed:
    /// that row, stored before it is framed, frames its slice final as the read folds it.
    #[test]
    fn a_row_of_the_slice_before_the_seeds_frames_that_slice_final_as_the_read_folds_it() {
        use super::super::data::tests::{heat_answer, heat_read, heat_rows};
        use taji_trading::hub::TickEvent;
        let now = taji_types::clock::now().as_second();
        let before = now - now.rem_euclid(5) - 5;
        let stored: Vec<_> = (0..5_i32)
            .map(|s| {
                let cells = vec![(100.0, f64::from(s)), (100.25, f64::from(9 - s))];
                ((before + i64::from(s)) * 1000, 1000, cells)
            })
            .collect();
        let (product, tx, mut socket) = heat_socket("ws-late", &stored);
        let read = heat_answer(&heat_read(
            heat_rows(product, &stored),
            &format!(
                "/get/{}?symbols=index:$TOY&every=5&from={before}&to={}",
                product.wire(),
                before + 5
            ),
        ));
        let read: Vec<_> = read.into_iter().map(|(ts, _, v, _)| (ts, v)).collect();
        assert_eq!(read, [(before, vec![4.0, 9.0])]);
        ask_every(&mut socket, product.wire(), json!(5));
        tx.send(TickEvent::Batch(heat_rows(product, &stored[4..])))
            .unwrap();
        assert_eq!(next_folded(&mut socket), [(before, vec![4.0, 9.0], false)]);
        drop(tx);
    }

    /// A halt mid-slice leaves the slice open: the rows after it fold into the same slice,
    /// framed final once a later slice's row closes it, as the read folds it.
    #[test]
    fn a_shut_mid_slice_keeps_the_slice_open_and_its_final_row_is_the_reads() {
        use super::super::data::tests::{heat_answer, heat_read, heat_rows};
        use taji_trading::hub::TickEvent;
        let t0 = next_slice(900);
        let rows = [
            ((t0 + 137) * 1000, 1000, vec![(100.0, 5.0), (100.25, 1.0)]),
            ((t0 + 437) * 1000, 1000, vec![(100.0, 2.0), (100.5, 3.0)]),
            ((t0 + 900) * 1000, 1000, vec![(100.0, 7.0)]),
        ];
        let (product, tx, mut socket) = heat_socket("ws-shut", &rows);
        ask_every(&mut socket, product.wire(), json!(900));
        let push = |row: &super::super::data::tests::HeatRow| {
            tx.send(TickEvent::Batch(heat_rows(
                product,
                std::slice::from_ref(row),
            )))
            .unwrap();
        };
        push(&rows[0]);
        assert_eq!(next_folded(&mut socket), [(t0, vec![5.0, 1.0], true)]);
        tx.send(TickEvent::Shut("halted".into())).unwrap();
        push(&rows[1]);
        assert_eq!(next_folded(&mut socket), [(t0, vec![5.0, 1.0, 3.0], true)]);
        push(&rows[2]);
        let framed = next_folded(&mut socket);
        assert_eq!(
            framed,
            [
                (t0, vec![5.0, 1.0, 3.0], false),
                (t0 + 900, vec![7.0], true)
            ]
        );
        let read = heat_answer(&heat_read(
            heat_rows(product, &rows),
            &format!(
                "/get/{}?symbols=index:$TOY&every=900&from={t0}&to={}",
                product.wire(),
                t0 + 901
            ),
        ));
        let read: Vec<_> = read.into_iter().map(|(ts, _, v, f)| (ts, v, f)).collect();
        assert_eq!(read[0], framed[0]);
        drop(tx);
    }

    /// A late slice is read to its own end: a session (CME's over a holiday, 47 h) is no day.
    #[test]
    fn a_late_slice_is_read_to_its_grids_end() {
        use taji_trading::fold::Grid;
        let open = 1_800_000_000_000;
        let close = open + 47 * 3_600_000 + 500;
        let session = Grid::Spans {
            bounds: Arc::new(move |ms| (open..close).contains(&ms).then_some((open, close))),
        };
        assert_eq!(
            slice_seconds(&session, open),
            (open / 1000, close / 1000 + 1)
        );
        assert_eq!(slice_seconds(&Grid::Every(5000), 5000), (5, 10));
    }

    #[test]
    fn every_on_a_stream_is_refused_as_the_read_refuses_it() {
        use super::super::data::tests::heat_rows;
        use taji_trading::hub::TickEvent;
        let (product, tx, mut socket) = heat_socket("ws-refused", &[]);
        let refusal = |socket: &mut Client| {
            let (frame, _) = next_of(socket, "h1");
            assert_eq!(frame["type"], "error", "{frame}");
            (
                frame["status"].clone(),
                frame["error"]["error"].clone(),
                frame["error"]["reason"].clone(),
            )
        };
        market_ask(
            &mut socket,
            &json!({ "type": "stream", "id": "h1", "product": "trades", "symbols": ["equity:AAPL"], "session": "24h", "every": 5 }),
        );
        assert_eq!(
            refusal(&mut socket),
            (
                json!(400),
                json!("bad_ask"),
                json!("`every` folds a feature product's rows: `trades` has no shape")
            )
        );
        market_ask(
            &mut socket,
            &json!({ "type": "stream", "id": "h1", "product": product.wire(), "symbols": ["index:$TOY"], "grid": "range" }),
        );
        assert_eq!(
            refusal(&mut socket),
            (
                json!(400),
                json!("bad_ask"),
                json!(
                    "grid=range folds a read's from and to: a stream takes every, timeframe or grid=session"
                )
            )
        );
        ask_every(&mut socket, product.wire(), json!(3601));
        assert_eq!(
            refusal(&mut socket),
            (
                json!(400),
                json!("bad_ask"),
                json!("every is seconds to the millisecond, 0.1 to 3600: not `3601`")
            )
        );
        ask_every(&mut socket, product.wire(), json!("0.5"));
        // A batch pushed before the seed lands fails the stream unopened; after, its opening
        // status is said first. Waiting on that status fixes the order.
        let (opened, _) = next_of(&mut socket, "h1");
        assert_eq!(
            (&opened["type"], &opened["liveness"]),
            (&json!("status"), &json!("live")),
            "{opened}"
        );
        let row = (next_slice(1) * 1000, 1000, vec![(100.0, 2.0)]);
        tx.send(TickEvent::Batch(heat_rows(product, &[row])))
            .unwrap();
        assert_eq!(
            refusal(&mut socket),
            (
                json!(400),
                json!("bad_ask"),
                json!(
                    "a fold's step of 500 ms is under `toy-heat.ws-refused`'s column span of 1000 ms"
                )
            )
        );
        drop(tx);
    }

    /// A two-symbol tick stream opens each symbol's status on its own provider.
    #[test]
    fn a_tick_streams_opening_status_names_each_symbols_provider() {
        let (aapl, aapl_feed) = Feed::fed(
            DataProduct::Trades,
            &crate::it("equity:AAPL"),
            EquitySession::H24,
            taji_databento::provider(),
        );
        let (msft, msft_feed) = Feed::fed(
            DataProduct::Trades,
            &crate::it("equity:MSFT"),
            EquitySession::H24,
            taji_alpaca::provider(),
        );
        let plane = Arc::new(Ticking(Mutex::new(vec![aapl_feed.and(msft_feed)])));
        let views = views::Host::new(Vec::new, plane, Stamper::booted(), runtime());
        let mut socket = market_authed(market_wire_over(Subscriber::none(), views, |_| {
            Reply::json(200, &json!({}))
        }));
        market_ask(
            &mut socket,
            &json!({ "type": "stream", "id": "t1", "product": "trades", "symbols": ["equity:AAPL", "equity:MSFT"], "session": "24h" }),
        );
        let said: Vec<(Value, Value)> = (0..2)
            .map(|_| {
                let (status, _) = next_of(&mut socket, "t1");
                assert_eq!(status["type"], "status", "{status}");
                (status["symbol"].clone(), status["provider"].clone())
            })
            .collect();
        assert_eq!(
            said,
            [
                (json!("equity:AAPL"), json!("databento")),
                (json!("equity:MSFT"), json!("alpaca"))
            ]
        );
        drop((aapl, msft));
    }

    /// A `stream` is one key per symbol, each once after canonicalising, over
    /// the session asked: required of an equity, a future's `extended` when
    /// absent, another class's ignored.
    #[test]
    fn a_stream_is_one_key_per_symbol_canonical_and_once() {
        let keys = keys_of(json!({
            "product": "bars", "symbols": ["equity:aapl", "equity:AAPL", "equity:MSFT"], "timeframe": "1m", "session": "extended",
        }))
        .unwrap();
        assert_eq!(
            keys.iter()
                .map(|key| (key.symbol().to_string(), key.session))
                .collect::<Vec<_>>(),
            [
                ("equity:AAPL".to_string(), EquitySession::Extended),
                ("equity:MSFT".to_string(), EquitySession::Extended)
            ]
        );
        let regular = keys_of(json!({
            "product": "bars", "symbols": ["equity:AAPL"], "timeframe": "1m", "session": "regular",
        }))
        .unwrap();
        assert_eq!(regular[0].session, EquitySession::Regular);
        let future =
            keys_of(json!({ "product": "bars", "symbols": ["future:ESZ26"], "timeframe": "1m" }))
                .unwrap();
        assert_eq!(
            future[0].session,
            EquitySession::Extended,
            "its Globex tape"
        );
        for (ask, word) in [
            (
                json!({ "product": "bars", "symbols": ["equity:AAPL"], "timeframe": "1m", "session": "night" }),
                "session night",
            ),
            (
                json!({ "product": "bars", "symbols": ["equity:AAPL"], "timeframe": "1m" }),
                "session: required",
            ),
            (
                json!({ "product": "bars", "symbols": ["equity:AAPL"], "timeframe": "D", "session": "extended" }),
                "session applies",
            ),
            (
                json!({ "product": "bars", "symbols": ["future:ESZ26"], "timeframe": "D", "session": "extended" }),
                "session applies",
            ),
            (
                json!({ "product": "bars", "symbols": ["future:ESZ26"], "timeframe": "1m", "session": "24h" }),
                "future:ESZ26: a future's bars take regular (RTH) or extended",
            ),
            (
                json!({ "product": "bars", "symbol": "equity:AAPL", "timeframe": "1m" }),
                "symbols",
            ),
            (
                json!({ "product": "bars", "symbols": [], "timeframe": "1m" }),
                "symbols",
            ),
        ] {
            let error = keys_of(ask.clone()).unwrap_err();
            assert_eq!(error.status(), 400, "{ask}");
            assert!(
                matches!(&error, ReadError::BadAsk { reason } if reason.starts_with(word)),
                "{ask}: {error:?}"
            );
        }
    }

    /// A bars `stream`'s `provider` pins every key, as a read's: one not
    /// linked here is 422 `not_linked`, a word off the providers 400.
    #[test]
    fn a_bars_stream_takes_a_pin_as_a_read_does() {
        let _vendors = crate::wire::fixture::composed();
        let ask = |provider: Value| {
            keys_of(json!({
                "product": "bars", "symbols": ["equity:AAPL", "equity:MSFT"], "timeframe": "5m", "session": "extended", "provider": provider,
            }))
        };
        let pins =
            |keys: Vec<SubscriptionKey>| keys.iter().map(|key| key.provider).collect::<Vec<_>>();
        assert_eq!(pins(ask(Value::Null).unwrap()), [None, None]);
        let edgar = Some(taji_edgar::provider());
        assert_eq!(pins(ask(json!("edgar")).unwrap()), [edgar, edgar]);
        let refused = ask(json!("synthetic")).unwrap_err();
        assert_eq!((refused.status(), refused.code()), (422, "not_linked"));
        assert_eq!(ask(json!("nope")).unwrap_err().status(), 400);
    }

    /// A bars status names each provider that answered in `draws`, the
    /// hub's candidates (none without a hub) and the key's pin.
    #[test]
    fn a_bars_status_names_its_sources_and_pin() {
        use crate::data::BarSource;
        let key = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::OneMinute)
            .pin(Some(taji_alpaca::provider()));
        let mut record = Provenance::default();
        for message in [
            DataMessage::AtomicLoad {
                bars: Vec::new(),
                source: BarSource::Provider(taji_tradestation::provider()),
                request_id: 1,
                key: key.clone(),
            },
            DataMessage::Segments {
                segments: vec![taji_brokerage::Segment {
                    provider: taji_alpaca::provider(),
                    from_utc: 0,
                    to_utc: 60,
                }],
                request_id: 1,
                key: key.clone(),
            },
        ] {
            record.note(&message, 0);
        }
        assert_eq!(
            record.spent,
            [taji_tradestation::provider(), taji_alpaca::provider()]
        );
        let status = to_wire(Sourced { key, hub: None }.status(&record));
        assert_eq!(
            (&status["pin"], &status["providers"]),
            (&json!("alpaca"), &json!([]))
        );
        let drawn = status["draws"].as_array().expect("draws");
        assert!(
            drawn.iter().all(|row| ["tradestation", "alpaca"]
                .contains(&row["provider"].as_str().unwrap_or_default())),
            "{status}"
        );
    }

    /// A bars status names the finer interval its bars are built from, and
    /// nothing where they are the provider's own.
    #[test]
    fn a_bars_status_names_the_interval_its_bars_are_built_from() {
        use taji_types::{BaseUnit, Timeframe};
        let of = |timeframe| {
            let sourced = Sourced {
                key: SubscriptionKey::new(crate::it("equity:SPY"), timeframe),
                hub: None,
            };
            to_wire(sourced.status(&Provenance::default()))
                .get("built_from")
                .cloned()
        };
        assert_eq!(of(Timeframe::FifteenMinute), Some(json!("5m")));
        assert_eq!(of(Timeframe::multi(2, BaseUnit::Hour)), Some(json!("1h")));
        assert_eq!(of(Timeframe::Weekly), Some(json!("D")));
        assert_eq!(of(Timeframe::FiveMinute), None);
        assert_eq!(of(Timeframe::Daily), None);
    }

    /// A bars status carries each down provider as the hub names it,
    /// `reopen` false where the provider does not reopen.
    #[test]
    fn a_bars_status_carries_each_down_provider() {
        let row = |provider, reopen| taji_trading::hub::source::Down {
            provider,
            state: taji_plugin::vendor::DownState::Retrying,
            reason: "its window closed".into(),
            reopen,
            products: None,
        };
        let bars = to_wire(sourced(
            status(&Provenance::default()),
            Vec::new(),
            Vec::new(),
            [
                row(taji_alpaca::provider(), true),
                row(taji_tradestation::provider(), false),
            ]
            .iter()
            .map(down)
            .collect(),
            None,
        ));
        assert_eq!(
            bars["down"],
            json!([
                {"provider": "alpaca", "state": "retrying", "reason": "its window closed", "reopen": true},
                {"provider": "tradestation", "state": "retrying", "reason": "its window closed", "reopen": false},
            ])
        );
        assert!(
            to_wire(status(&Provenance::default()))
                .get("down")
                .is_none()
        );
    }

    /// A tick `stream`'s `session` is the hub's ask's: required of an
    /// equity's quotes, prints and book, every session another class trades
    /// absent one.
    #[test]
    fn a_tick_stream_carries_its_session() {
        let session =
            |product: DataProduct, ask: Value| ticks_of(product, ask).map(|(ask, _)| ask.session);
        let quotes = DataProduct::Quotes;
        let spy = json!({ "symbols": ["equity:SPY"] });
        let mut extended = spy.clone();
        extended["session"] = json!("extended");
        assert_eq!(
            session(quotes, extended).unwrap(),
            Some(EquitySession::Extended)
        );
        for product in [quotes, DataProduct::Trades, DataProduct::Depth] {
            let ReadError::BadAsk { reason } = session(product, spy.clone()).unwrap_err() else {
                panic!("a bad_ask");
            };
            assert!(
                reason.starts_with("session: required"),
                "{product:?}: {reason}"
            );
        }
        assert_eq!(
            session(quotes, json!({ "symbols": ["future:ESZ26"] })).unwrap(),
            None
        );
        let mut bad = spy;
        bad["session"] = json!(1);
        assert_eq!(session(quotes, bad).unwrap_err().status(), 400);
    }

    /// An unknown session's refusal names every word a session takes.
    #[test]
    fn a_bad_session_names_every_session_word() {
        let ReadError::BadAsk { reason: error } = keys_of(json!({
            "product": "bars", "symbols": ["equity:AAPL"], "timeframe": "1m", "session": "rth",
        }))
        .unwrap_err() else {
            panic!("a bad_ask");
        };
        let words: Vec<&str> = error
            .split_once("one of ")
            .map(|(_, words)| words.split(' ').collect())
            .unwrap_or_default();
        assert_eq!(
            words,
            ["regular", "extended", "24h", "pre", "post"],
            "{error}"
        );
        assert!(
            words
                .iter()
                .all(|word| EquitySession::of_wire(word).is_some())
        );
    }

    /// Two symbols under one id: a subscription each, every frame naming its
    /// symbol, the status saying the session asked.
    #[test]
    fn a_stream_of_two_symbols_is_two_subscriptions_under_one_id() {
        let rows = [600, 660]
            .map(|time| crate::data::static_pipeline_tests::minute(time, 1.0, 1.0))
            .to_vec();
        let pipeline = Subscriber::none().recorded(HashMap::from([
            (
                SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::OneMinute)
                    .session(EquitySession::Extended),
                rows.clone(),
            ),
            (
                SubscriptionKey::new(crate::it("equity:MSFT"), Timeframe::OneMinute)
                    .session(EquitySession::Extended),
                rows,
            ),
        ]));
        let mut socket = market_authed(market_wire(pipeline, |_| {
            Reply::refusal(Code::Internal, "no read")
        }));
        market_ask(
            &mut socket,
            &json!({ "type": "stream", "id": "b1", "product": "bars", "symbols": ["equity:aapl", "equity:MSFT", "equity:AAPL"], "timeframe": "1m", "session": "extended" }),
        );
        let (mut history, mut statuses) = (Vec::new(), HashMap::new());
        while history.len() < 2 || statuses.len() < 2 {
            let (header, arrow) = market_next_with(&mut socket);
            assert_eq!(header["id"], "b1", "{header}");
            match header["type"].as_str() {
                Some("rows") => history.push(read::decode_ipc(&arrow).unwrap().num_rows()),
                Some("status") if header["provider"] == "store" => {
                    let symbol = header["symbol"].as_str().unwrap().to_string();
                    statuses.insert(symbol, header);
                }
                Some("status") => {}
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(history, [2, 2], "one history a symbol");
        let mut symbols: Vec<_> = statuses.keys().cloned().collect();
        symbols.sort();
        assert_eq!(symbols, ["equity:AAPL", "equity:MSFT"]);
        for status in statuses.values() {
            assert_eq!(status["session"], "extended", "{status}");
        }
    }

    /// A peer that stops reading loses its socket at the send timeout, its
    /// close given [`CLOSE_WAIT`], not a second send timeout.
    #[test]
    fn a_peer_that_stops_reading_loses_its_socket_at_the_send_timeout() {
        use std::io::Read;
        let logged = crate::logged();
        // 64 KiB buffers make the frame's send wait on the reader; Windows takes any one send whole
        // while under its SO_SNDBUF quota (KB 214397), so there the unanswered ping ends the socket.
        let small = 64 << 10;
        let size = 12 << 20;
        let listener = {
            let _entered = runtime().enter();
            let socket = tokio::net::TcpSocket::new_v4().unwrap();
            socket.set_send_buffer_size(small).unwrap();
            socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
            socket.listen(1).unwrap().into_std().unwrap()
        };
        listener.set_nonblocking(false).unwrap();
        let (addr, ended) = market_wire_at(
            listener,
            Subscriber::none(),
            unviewed(),
            Arc::default(),
            move |_| Reply {
                status: 200,
                content_type: crate::wire::data::ARROW,
                body: vec![0; size],
                pending: None,
                served: Vec::new(),
                data_origin: Vec::new(),
            },
        );
        let stream = {
            let socket = tokio::net::TcpSocket::new_v4().unwrap();
            socket.set_recv_buffer_size(small).unwrap();
            let stream = runtime().block_on(socket.connect(addr)).unwrap();
            stream.into_std().unwrap()
        };
        stream.set_nonblocking(false).unwrap();
        market_conforms("client", &json!({ "type": "auth", "token": TOKEN }));
        market_conforms("kernel", &json!({ "type": "hello", "seq": 0 }));
        let mut socket = hello(
            dial_on(stream, addr, "/ws/market", None, None).unwrap(),
            "/ws/market",
        );
        market_ask(
            &mut socket,
            &json!({ "type": "get", "id": "g1", "product": "bars", "query": "" }),
        );
        until("the socket let go", || ended.load(Ordering::SeqCst));
        assert_overflow_logged(logged, &socket);
        let stream = socket.get_mut();
        stream.set_read_timeout(Some(HANG)).unwrap();
        let (mut read, mut buffer) = (0, vec![0; 1 << 16]);
        loop {
            match stream.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => read += n,
                Err(error) => panic!("{error} after {read} bytes: the connection was held"),
            }
        }
    }

    /// A hop to `kernel` that reads it at once, as a slow link's buffers do,
    /// and hands the client `rate` bytes a second (`usize::MAX`: all, at once).
    struct Slow {
        addr: SocketAddr,
        rate: Arc<AtomicUsize>,
        /// The most bytes the hop has held for the client.
        peak: Arc<AtomicUsize>,
        /// The kernel hung up.
        gone: Arc<std::sync::atomic::AtomicBool>,
    }

    fn slow(kernel: SocketAddr) -> Slow {
        use std::io::Read;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let hop = Slow {
            addr: listener.local_addr().unwrap(),
            rate: Arc::new(AtomicUsize::new(usize::MAX)),
            peak: Arc::new(AtomicUsize::new(0)),
            gone: Arc::default(),
        };
        let (rate, peak, gone) = (hop.rate.clone(), hop.peak.clone(), hop.gone.clone());
        std::thread::spawn(move || {
            let (mut client, _) = listener.accept().unwrap();
            let mut kernel = TcpStream::connect(kernel).unwrap();
            let mut up = client.try_clone().unwrap();
            let mut to_kernel = kernel.try_clone().unwrap();
            std::thread::spawn(move || {
                let _ = std::io::copy(&mut up, &mut to_kernel);
            });
            let held = Arc::new(Mutex::new(VecDeque::<u8>::new()));
            let (queue, hung_up) = (held.clone(), gone.clone());
            std::thread::spawn(move || {
                let mut buffer = vec![0; 1 << 16];
                while let Ok(n @ 1..) = kernel.read(&mut buffer) {
                    let mut queue = queue.lock().unwrap();
                    queue.extend(&buffer[..n]);
                    peak.fetch_max(queue.len(), Ordering::Relaxed);
                }
                hung_up.store(true, Ordering::Relaxed);
            });
            loop {
                std::thread::sleep(Duration::from_millis(10));
                let over = gone.load(Ordering::Relaxed);
                let chunk: Vec<u8> = {
                    let mut held = held.lock().unwrap();
                    let n = (rate.load(Ordering::Relaxed) / 100).min(held.len());
                    held.drain(..n).collect()
                };
                if client.write_all(&chunk).is_err() || (over && held.lock().unwrap().is_empty()) {
                    return;
                }
            }
        });
        hop
    }

    /// Each symbol of one quotes stream states its own provider's delay: a
    /// delayed future beside a real-time equity leaves the equity `live`.
    #[test]
    fn a_tick_streams_symbols_each_state_their_own_delay() {
        let (_aapl, aapl) = Feed::fed(
            DataProduct::Quotes,
            &crate::it("equity:AAPL"),
            EquitySession::H24,
            taji_tradestation::provider(),
        );
        let (_es, es) = Feed::fed(
            DataProduct::Quotes,
            &crate::it("future:ESZ26"),
            EquitySession::H24,
            taji_yahoo::provider(),
        );
        let views = views::Host::new(
            Vec::new,
            Arc::new(Ticking(Mutex::new(vec![aapl.beside_late(es, 600)]))),
            Stamper::booted(),
            runtime(),
        );
        let addr = market_wire_over(Subscriber::none(), views, |_| Reply::json(200, &json!({})));
        let mut socket = market_authed(addr);
        market_ask(
            &mut socket,
            &json!({ "type": "stream", "id": "q1", "product": "quotes", "symbols": ["equity:AAPL", "future:ESZ26"], "session": "24h" }),
        );
        let mut said = BTreeMap::new();
        while said.len() < 2 {
            let (header, _) = next_of(&mut socket, "q1");
            if header["type"] == "status" {
                said.insert(
                    header["symbol"].as_str().unwrap().to_string(),
                    (header["liveness"].clone(), header["delay_s"].clone()),
                );
            }
        }
        assert_eq!(
            said,
            BTreeMap::from([
                ("equity:AAPL".to_string(), (json!("live"), Value::Null)),
                ("future:ESZ26".to_string(), (json!("delayed"), json!(600))),
            ])
        );
    }

    /// A delayed print's row says how late, as the stream's status does: a
    /// client reading the row alone (the agent's) can say "delayed 10 min".
    #[test]
    fn a_delayed_print_frames_its_delay() {
        use arrow::array::AsArray;
        use taji_trading::hub::TickEvent;
        let (prints, es) = Feed::fed(
            DataProduct::Trades,
            &crate::it("future:ESZ26"),
            EquitySession::H24,
            taji_yahoo::provider(),
        );
        let (_none, quiet) = Feed::fed(
            DataProduct::Trades,
            &crate::it("equity:AAPL"),
            EquitySession::H24,
            taji_tradestation::provider(),
        );
        prints
            .send(TickEvent::Trade(taji_brokerage::TradeTick {
                symbol: "ESZ26".into(),
                class: InstrumentClass::Future,
                provider: taji_yahoo::provider(),
                price: rust_decimal::Decimal::new(669_975, 2),
                size: None,
                exchange: None,
                conditions: Vec::new(),
                ts_event: Some(3),
                ts_init: 3,
                delayed: Some(true),
                last_eligible: None,
                aggressor: None,
                off_exchange: None,
                bid: None,
                ask: None,
                side: None,
            }))
            .unwrap();
        let views = views::Host::new(
            Vec::new,
            Arc::new(Ticking(Mutex::new(vec![quiet.beside_late(es, 600)]))),
            Stamper::booted(),
            runtime(),
        );
        let mut socket = market_authed(market_wire_over(Subscriber::none(), views, |_| {
            Reply::json(200, &json!({}))
        }));
        market_ask(
            &mut socket,
            &json!({ "type": "stream", "id": "t1", "product": "trades", "symbols": ["equity:AAPL", "future:ESZ26"], "session": "24h" }),
        );
        let arrow = loop {
            let (header, arrow) = next_of(&mut socket, "t1");
            if header["type"] == "rows" {
                break arrow;
            }
        };
        let rows = read::decode_ipc(&arrow).unwrap();
        let late = rows
            .column_by_name("delay_s")
            .expect("a delay_s column")
            .as_primitive::<arrow::datatypes::Int32Type>();
        assert_eq!(late.iter().collect::<Vec<_>>(), [Some(600)]);
    }

    /// A reader the link serves at a twentieth of what the kernel writes keeps
    /// no more than a second of frames in the link's buffers: the kernel stops
    /// draining while its ping is unanswered, and past [`SEND_TIMEOUT`] of it
    /// closes the socket 4409, though its writes never block.
    #[test]
    fn a_slow_reader_holds_no_more_than_a_second_of_frames_then_loses_its_socket() {
        use std::sync::atomic::AtomicBool;
        use taji_trading::hub::TickEvent;
        let d = rust_decimal::Decimal::new;
        let (feed, held) = Feed::fed(
            DataProduct::Quotes,
            &crate::it("equity:AAPL"),
            EquitySession::H24,
            taji_tradestation::provider(),
        );
        let views = views::Host::new(
            Vec::new,
            Arc::new(Ticking(Mutex::new(vec![held]))),
            Stamper::booted(),
            runtime(),
        );
        let hop = slow(market_wire_over(Subscriber::none(), views, |_| {
            Reply::json(200, &json!({}))
        }));
        let mut socket = market_authed(hop.addr);
        market_ask(
            &mut socket,
            &json!({ "type": "stream", "id": "q1", "product": "quotes", "symbols": ["equity:AAPL"], "session": "24h" }),
        );
        let stop = Arc::new(AtomicBool::new(false));
        let pushing = {
            let stop = stop.clone();
            std::thread::spawn(move || {
                let mut n = 0;
                while !stop.load(Ordering::Relaxed) {
                    n += 1;
                    let book = taji_brokerage::QuoteTick {
                        volume: None,
                        day: None,
                        symbol: "AAPL".into(),
                        class: InstrumentClass::Equity,
                        provider: taji_tradestation::provider(),
                        bid_price: Some(d(n, 2)),
                        ask_price: None,
                        bid_size: None,
                        ask_size: None,
                        ts_event: None,
                        ts_init: n,
                        delayed: Some(false),
                        halted: Some(false),
                        session: None,
                    };
                    let _ = feed.send(TickEvent::Quote(book));
                    std::thread::sleep(Duration::from_millis(20));
                }
            })
        };
        let (header, arrow) = loop {
            let (header, arrow) = next_of(&mut socket, "q1");
            if header["type"] == "rows" {
                break (header, arrow);
            }
        };
        // One tick, so one frame, every 20 ms.
        let second = (4 + header.to_string().len() + arrow.len()) * 50;
        hop.rate.store(second / 20, Ordering::Relaxed);
        until("the kernel closed the slow link", || {
            hop.gone.load(Ordering::Relaxed)
        });
        stop.store(true, Ordering::Relaxed);
        pushing.join().unwrap();
        let peak = hop.peak.load(Ordering::Relaxed);
        assert!(
            peak < second,
            "the link held {peak} bytes, over a second of frames ({second})"
        );
        assert!(
            hop.gone.load(Ordering::Relaxed),
            "the kernel held the socket"
        );
        hop.rate.store(usize::MAX, Ordering::Relaxed);
        assert_eq!(closed(&mut socket), (4409, "overflow".to_string()));
    }

    /// A sim book holding AMD and RKLB behind a `/ws/market` socket.
    fn positions_wire() -> (
        tempfile::TempDir,
        taji_trading::TradingModel,
        Stamper,
        Client,
    ) {
        let changes = Stamper::booted();
        let (dir, model, host) = runtime().block_on(async {
            let (dir, model) = crate::views::tests::held().await;
            let host = crate::views::tests::host_over(&model, &changes);
            (dir, model, host)
        });
        let socket = market_authed(market_wire_over(Subscriber::none(), host, |_| {
            Reply::refusal(Code::Internal, "no read")
        }));
        (dir, model, changes, socket)
    }

    /// The snapshot is one frame; a burst of marks frames the account's row
    /// and the marked one, each at its latest, through the last tick's, and
    /// nothing after it.
    #[test]
    fn a_positions_burst_frames_its_rows_through_the_last_tick() {
        use crate::tree::tests::ACCOUNT;
        let (_dir, model, _changes, mut socket) = positions_wire();
        market_ask(
            &mut socket,
            &json!({ "type": "stream", "id": "p1", "product": "positions", "accounts": [ACCOUNT, ACCOUNT] }),
        );
        let (snapshot, arrow) = market_next_with(&mut socket);
        assert!(arrow.is_empty(), "a view's rows are JSON");
        assert_eq!(snapshot["type"], "rows", "{snapshot}");
        assert_eq!(snapshot["id"], "p1", "{snapshot}");
        assert_eq!(snapshot["view"], "positions", "{snapshot}");
        assert_eq!(
            snapshot["rows"].as_array().map(Vec::len),
            Some(3),
            "one account, once: {snapshot}"
        );

        for cents in 22_001..=22_100 {
            model
                .marks()
                .tick("AMD", rust_decimal::Decimal::new(cents, 2), 1);
        }
        // How many frames the burst spans is the drain's pace
        // (`rows_inside_one_frame_drain_as_one`).
        let mut marks = Vec::new();
        while marks.last() != Some(&json!("221.00")) {
            let frame = market_next(&mut socket);
            let rows = frame["rows"].as_array().unwrap();
            let ids: Vec<&str> = rows.iter().filter_map(|row| row["id"].as_str()).collect();
            assert_eq!(
                ids,
                [format!("{ACCOUNT}/*"), format!("{ACCOUNT}/AMD")],
                "{frame}"
            );
            marks.push(rows[1]["body"]["mark"].clone());
        }
        assert!(
            marks.is_sorted_by_key(|mark| mark.as_str().unwrap().parse::<f64>().unwrap()),
            "{marks:?}"
        );
        // A later mark is the next frame: nothing of the burst came after its last tick.
        model
            .marks()
            .tick("AMD", rust_decimal::Decimal::new(30_000, 2), 1);
        let frame = market_next(&mut socket);
        assert_eq!(
            frame["rows"][1]["body"]["mark"],
            json!("300.00"),
            "nothing after the last tick's rows: {frame}"
        );
    }

    /// What is heard inside one [`FRAME`] of the last drain (rows at t, t+2 ms
    /// and t+4 ms) drains as one, at `drained + FRAME`; a row heard after that
    /// drain waits for the next; the first after a quiet frame goes at once.
    #[test]
    fn rows_inside_one_frame_drain_as_one() {
        let ms = Duration::from_millis;
        let t = tokio::time::Instant::now();
        let mut pace = Pace::new(t);
        pace.drained(t);
        for at in [t, t + ms(2), t + ms(4)] {
            let due = pace.heard();
            assert!(at < due, "{at:?} heard before its drain");
            assert_eq!(due, t + FRAME);
        }
        pace.drained(t + FRAME);
        assert_eq!(pace.heard(), t + FRAME * 2, "the next frame's");
        pace.drained(t + FRAME * 2);
        let quiet = t + ms(500);
        assert!(pace.heard() <= quiet, "due at once");
    }

    /// A socket's open is no drain: what it first hears goes at once, so a
    /// tick stream's opening status is not held a frame for its first rows
    /// to overtake.
    #[test]
    fn a_new_sockets_first_change_goes_at_once() {
        let t = tokio::time::Instant::now();
        assert!(Pace::new(t).heard() <= t, "due at once");
    }

    /// An account's change refires every row of its view, in order.
    #[test]
    fn an_account_change_refires_its_rows() {
        use crate::tree::tests::ACCOUNT;
        let (_dir, _model, changes, mut socket) = positions_wire();
        market_ask(
            &mut socket,
            &json!({ "type": "stream", "id": "p1", "product": "positions", "accounts": [ACCOUNT] }),
        );
        let snapshot = market_next(&mut socket);
        for _ in 0..3 {
            let _ = changes.send(ModelEvent::Changed {
                path: format!("trading/{ACCOUNT}/account"),
            });
        }
        let ids = |frame: &Value| -> Vec<Value> {
            frame["rows"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| row["id"].clone())
                .collect()
        };
        let fired = market_next(&mut socket);
        assert_eq!(ids(&fired), ids(&snapshot), "{fired}");
        assert_eq!(ids(&fired).len(), 3, "{fired}");
    }

    /// A `quotes` stream says each symbol's status as it opens, before any
    /// quote: a symbol that never quotes reads live on its provider, as a
    /// `trades` or `depth` symbol does, not silent. Its first quote's rows
    /// come after.
    #[test]
    fn a_quotes_stream_says_its_status_before_its_first_quote() {
        use taji_trading::hub::TickEvent;
        let (aapl, feed) = Feed::fed(
            DataProduct::Quotes,
            &crate::it("equity:AAPL"),
            EquitySession::H24,
            taji_tradestation::provider(),
        );
        let plane = Arc::new(Ticking(Mutex::new(vec![feed])));
        let views = views::Host::new(Vec::new, plane, Stamper::booted(), runtime());
        let mut socket = market_authed(market_wire_over(Subscriber::none(), views, |_| {
            Reply::json(200, &json!({}))
        }));
        market_ask(
            &mut socket,
            &json!({ "type": "stream", "id": "q1", "product": "quotes", "symbols": ["equity:AAPL"], "session": "24h" }),
        );
        let (opened, _) = next_of(&mut socket, "q1");
        assert_eq!(
            (&opened["type"], &opened["provider"], &opened["liveness"]),
            (&json!("status"), &json!("tradestation"), &json!("live")),
            "{opened}"
        );
        aapl.send(TickEvent::Quote(taji_brokerage::QuoteTick {
            volume: None,
            day: None,
            symbol: "AAPL".into(),
            class: InstrumentClass::Equity,
            provider: taji_tradestation::provider(),
            bid_price: Some(rust_decimal::Decimal::new(2134, 1)),
            ask_price: None,
            bid_size: None,
            ask_size: None,
            ts_event: None,
            ts_init: 1,
            delayed: Some(false),
            halted: Some(false),
            session: None,
        }))
        .unwrap();
        assert_eq!(next_of(&mut socket, "q1").0["type"], "rows");
    }

    /// A `quotes` stream is the symbol's status, then Arrow `rows` on
    /// `quotes_schema`, its newest book beside its newest print (an option's
    /// alike); no symbols, or an item naming no kind, is 400.
    #[test]
    fn a_quotes_stream_is_its_status_then_arrow_rows_of_its_book_and_print() {
        use taji_trading::hub::TickEvent;
        const CALL: &str = "AAPL261218C00200000";
        let d = rust_decimal::Decimal::new;
        let book = |symbol: &str, class| taji_brokerage::QuoteTick {
            volume: None,
            day: None,
            symbol: symbol.into(),
            class,
            provider: taji_tradestation::provider(),
            bid_price: Some(d(2134, 1)),
            ask_price: Some(d(2136, 1)),
            bid_size: None,
            ask_size: None,
            ts_event: None,
            ts_init: 2,
            delayed: Some(false),
            halted: Some(false),
            session: None,
        };
        let (aapl, aapl_feed) = Feed::fed(
            DataProduct::Quotes,
            &crate::it("equity:AAPL"),
            EquitySession::H24,
            taji_tradestation::provider(),
        );
        let (call, call_feed) = Feed::fed(
            DataProduct::Quotes,
            &crate::it(&format!("option:{CALL}")),
            EquitySession::H24,
            taji_tradestation::provider(),
        );
        aapl.send(TickEvent::Trade(taji_brokerage::TradeTick {
            symbol: "AAPL".into(),
            class: InstrumentClass::Equity,
            provider: taji_tradestation::provider(),
            price: d(2135, 1),
            size: None,
            exchange: None,
            conditions: Vec::new(),
            ts_event: Some(1),
            ts_init: 1,
            delayed: Some(false),
            last_eligible: None,
            aggressor: None,
            off_exchange: None,
            bid: None,
            ask: None,
            side: None,
        }))
        .unwrap();
        aapl.send(TickEvent::Quote(book("AAPL", InstrumentClass::Equity)))
            .unwrap();
        call.send(TickEvent::Quote(book(CALL, InstrumentClass::Option)))
            .unwrap();
        let plane = Arc::new(Ticking(Mutex::new(vec![call_feed, aapl_feed])));
        let views = views::Host::new(Vec::new, plane, Stamper::booted(), runtime());
        let mut socket = market_authed(market_wire_over(Subscriber::none(), views, |_| {
            Reply::json(200, &json!({}))
        }));
        for (id, symbol, class, last) in [
            ("q1", "AAPL", "equity", Some(d(2135, 1))),
            ("q2", CALL, "option", None),
        ] {
            market_ask(
                &mut socket,
                &json!({ "type": "stream", "id": id, "product": "quotes", "symbols": [format!("{class}:{symbol}")], "session": "24h" }),
            );
            let (said, _) = next_of(&mut socket, id);
            assert_eq!(
                (
                    &said["type"],
                    &said["symbol"],
                    &said["provider"],
                    &said["liveness"]
                ),
                (
                    &json!("status"),
                    &json!(format!("{class}:{symbol}")),
                    &json!("tradestation"),
                    &json!("live")
                ),
                "{said}"
            );
            let (header, arrow) = next_of(&mut socket, id);
            assert_eq!(
                (&header["type"], &header["history"]),
                (&json!("rows"), &json!(false)),
                "{header}"
            );
            let rows = read::decode_ipc(&arrow).unwrap();
            assert_eq!(rows.schema().fields(), read::quotes_schema().fields());
            let row = read::QuoteRow::of(&rows, 0).unwrap();
            assert_eq!(
                (
                    rows.num_rows(),
                    row.symbol.as_str(),
                    row.bid,
                    row.ask,
                    row.last,
                    row.halted
                ),
                (
                    1,
                    symbol,
                    Some(d(2134, 1)),
                    Some(d(2136, 1)),
                    last,
                    Some(false)
                ),
                "the newest book beside the newest print"
            );
        }
        for (asked, reason) in [
            (
                json!({ "symbols": [] }),
                "symbols: a non-empty list of symbols",
            ),
            (
                json!({ "symbols": ["AAPL"] }),
                "AAPL: name its kind, as equity:AAPL",
            ),
            (
                json!({ "symbols": ["equity:AAPL"] }),
                "session: required, one of regular extended 24h pre post",
            ),
        ] {
            let mut asked = asked;
            asked["type"] = json!("stream");
            asked["id"] = json!("q3");
            asked["product"] = json!("quotes");
            market_ask(&mut socket, &asked);
            let (refused, _) = next_of(&mut socket, "q3");
            assert_eq!(
                (
                    refused["status"].as_u64(),
                    refused["error"]["error"].as_str()
                ),
                (Some(400), Some("bad_ask")),
                "{refused}"
            );
            assert!(
                refused["error"]["reason"]
                    .as_str()
                    .is_some_and(|said| said.starts_with(reason)),
                "{refused}"
            );
        }
        drop((aapl, call));
    }

    #[test]
    fn a_positions_stream_names_its_accounts() {
        let (_dir, _model, _changes, mut socket) = positions_wire();
        for (ask_for, status, code, reason) in [
            (
                json!([]),
                400,
                "bad_ask",
                "accounts: a non-empty list of account handles",
            ),
            (json!(["nobody"]), 404, "not_listed", "no account nobody"),
        ] {
            market_ask(
                &mut socket,
                &json!({ "type": "stream", "id": "p1", "product": "positions", "accounts": ask_for }),
            );
            let refused = market_next(&mut socket);
            assert_eq!(
                (
                    refused["status"].as_u64(),
                    refused["error"]["error"].as_str(),
                    refused["error"]["reason"].as_str()
                ),
                (Some(status), Some(code), Some(reason)),
                "{refused}"
            );
        }
    }

    /// A plane whose every bars read answers `bars`.
    struct Fixed(Vec<OHLCV>);

    #[async_trait::async_trait]
    impl taji_trading::hub::HistoryPlane for Fixed {
        async fn fetch(
            &self,
            ask: &taji_brokerage::Get,
            _policy: &taji_brokerage::Policy,
            _: &taji_trading::hub::store::Paid,
        ) -> Result<taji_brokerage::Answer, ReadError> {
            Ok(taji_trading::hub::bars_answer(ask, None, &self.0))
        }

        async fn get(
            &self,
            g: &taji_brokerage::Get,
            _policy: &taji_brokerage::Policy,
            _now: i64,
        ) -> Result<Result<taji_brokerage::Answer, taji_brokerage::Miss>, ReadError> {
            let ask = taji_brokerage::Get {
                class: g.class,
                timeframe: g.timeframe,
                from: Some(g.from.unwrap_or(0)),
                ..taji_brokerage::Get::new(g.product, g.symbols.clone(), g.to)
            };
            // Clamped at `limit`, as the store's answer is.
            let limit = g.limit.unwrap_or(usize::MAX);
            let held = &self.0[..self.0.len().min(limit)];
            let mut answer = taji_trading::hub::bars_answer(&ask, None, held);
            for part in &mut answer.parts {
                part.clamped = self.0.len() > limit;
                part.through_utc = held.last().map(|bar| bar.time);
            }
            Ok(Ok(answer))
        }
    }

    const STYLED_NOW: i64 = 1_900_000_000;

    /// `GET /get/bars?<query>` over `bars`.
    fn styled_get(bars: &[OHLCV], query: &str) -> Reply {
        let cache = tempfile::tempdir().unwrap();
        let store = taji_trading::hub::store::Store::new(cache.path().to_path_buf());
        super::super::data::intercept(
            &asked(format!("/get/bars?{query}"), None, Scope::Local),
            &store,
            &(std::sync::Arc::new(Fixed(bars.to_vec()))
                as std::sync::Arc<dyn taji_trading::hub::HistoryPlane>),
            STYLED_NOW,
            &|_| None,
        )
        .expect("a data route")
    }

    /// `bytes`' one batch, held to [`bricks_schema`]: `(n, start, open, close, closed)` per row.
    fn ipc_bricks(
        bytes: &[u8],
    ) -> Vec<(u64, i64, rust_decimal::Decimal, rust_decimal::Decimal, bool)> {
        use arrow::array::AsArray;
        use arrow::datatypes::{Decimal128Type, TimestampMicrosecondType, UInt64Type};
        let batch = read::decode_ipc(bytes).unwrap();
        assert_eq!(batch.schema().fields(), bricks_schema().fields());
        let n = batch.column(1).as_primitive::<UInt64Type>();
        let start = batch.column(2).as_primitive::<TimestampMicrosecondType>();
        let (open, close) = (
            batch.column(3).as_primitive::<Decimal128Type>(),
            batch.column(6).as_primitive::<Decimal128Type>(),
        );
        let closed = batch.column(8).as_boolean();
        (0..batch.num_rows())
            .map(|i| {
                (
                    n.value(i),
                    start.value(i) / 1_000_000,
                    read::dec_at(open, i).unwrap(),
                    read::dec_at(close, i).unwrap(),
                    closed.value(i),
                )
            })
            .collect()
    }

    fn renko_minutes() -> Vec<OHLCV> {
        [10.2, 11.1, 12.3, 11.9, 10.4, 9.8]
            .iter()
            .zip(0..)
            .map(|(close, i)| {
                crate::data::static_pipeline_tests::minute(1_800_000_000 + 60 * i, *close, 1.0)
            })
            .collect()
    }

    /// A Renko stream: its load is the whole series; a forming bar a `from` frame of its projection; that
    /// bar closing short of a box a `from` frame with no rows; an older chunk the whole series again,
    /// numbered from 0. Every history frame is what `get/bars?style=renko` answers over the same bars.
    #[test]
    fn a_renko_stream_is_whole_series_then_from_frames_and_rebuilds_on_an_older_chunk() {
        let bars = renko_minutes();
        let pending = Conflated::default();
        let key = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::OneMinute);
        pending.lock().unwrap().insert(
            1,
            Pending::new(
                "b1".into(),
                key.clone(),
                Some(ChartType::Renko(rust_decimal::Decimal::ONE)),
            ),
        );
        let source = crate::data::BarSource::Store;
        let get = |held: &[OHLCV]| {
            let reply = styled_get(
                held,
                "symbols=equity:AAPL&timeframe=1m&limit=100&style=renko&box=1",
            );
            assert_eq!(
                reply.status,
                200,
                "{}",
                String::from_utf8_lossy(&reply.body)
            );
            ipc_bricks(&reply.body)
        };
        let load = DataMessage::AtomicLoad {
            bars: bars[2..].to_vec(),
            source,
            request_id: 1,
            key: key.clone(),
        };
        assert!(conflate(&pending, 1, load, None));
        let out = drained(&pending, STYLED_NOW);
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(
            out[0].0,
            json!({ "type": "rows", "id": "b1", "history": true })
        );
        let loaded = ipc_bricks(out[0].1.as_ref().unwrap());
        assert_eq!(loaded, get(&bars[2..]));
        assert_eq!(loaded.len(), 2);

        let next = 1_800_000_000 + 60 * 6;
        let update = |close: f64, closed: bool| DataMessage::BarUpdate {
            snapshots: vec![taji_types::BarSnapshot {
                symbol: "AAPL".into(),
                timeframe: key.timeframe,
                bar: crate::data::static_pipeline_tests::minute(next, close, 1.0),
                is_closed: closed,
            }],
            request_id: 1,
            key: key.clone(),
            provider: taji_alpaca::provider(),
        };
        let d = |text: &str| text.parse::<rust_decimal::Decimal>().unwrap();
        assert!(conflate(&pending, 1, update(12.5, false), None));
        let out = drained(&pending, STYLED_NOW);
        assert_eq!(out[0].0, json!({ "type": "rows", "id": "b1", "from": 2 }));
        assert_eq!(
            ipc_bricks(out[0].1.as_ref().unwrap()),
            [(2, next, d("11"), d("12"), false)]
        );

        assert!(conflate(&pending, 1, update(10.5, true), None));
        let out = drained(&pending, STYLED_NOW);
        assert_eq!(out[0].0, json!({ "type": "rows", "id": "b1", "from": 2 }));
        assert!(ipc_bricks(out[0].1.as_ref().unwrap()).is_empty());

        let deep = DataMessage::DeepHistory {
            bars: bars[..2].to_vec(),
            exhausted: false,
            refused: None,
            scroll: true,
            more: false,
            source,
            request_id: 1,
            key: key.clone(),
        };
        assert!(conflate(&pending, 1, deep, None));
        let out = drained(&pending, STYLED_NOW);
        assert_eq!(
            out[0].0,
            json!({ "type": "rows", "id": "b1", "history": true })
        );
        let rebuilt = ipc_bricks(out[0].1.as_ref().unwrap());
        let mut every = bars.clone();
        every.push(crate::data::static_pipeline_tests::minute(next, 10.5, 1.0));
        assert_eq!(rebuilt, get(&every));
        assert_eq!(
            rebuilt.iter().map(|row| row.0).collect::<Vec<_>>(),
            [0, 1, 2]
        );
    }

    /// A styled stream's load afresh (a reload to another vendor) is folded alone: the last load's
    /// bars never stay in the series.
    #[test]
    fn a_styled_reload_folds_the_new_load_alone() {
        let bars = renko_minutes();
        let pending = Conflated::default();
        let key = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::OneMinute);
        pending.lock().unwrap().insert(
            1,
            Pending::new(
                "b1".into(),
                key.clone(),
                Some(ChartType::Renko(rust_decimal::Decimal::ONE)),
            ),
        );
        let source = crate::data::BarSource::Store;
        let load = |held: &[OHLCV]| DataMessage::AtomicLoad {
            bars: held.to_vec(),
            source,
            request_id: 1,
            key: key.clone(),
        };
        assert!(conflate(&pending, 1, load(&bars[2..]), None));
        drained(&pending, STYLED_NOW);
        assert!(conflate(&pending, 1, load(&bars[..2]), None));
        let out = drained(&pending, STYLED_NOW);
        let reply = styled_get(
            &bars[..2],
            "symbols=equity:AAPL&timeframe=1m&limit=100&style=renko&box=1",
        );
        assert_eq!(
            ipc_bricks(out[0].1.as_ref().unwrap()),
            ipc_bricks(&reply.body)
        );
    }

    /// A styled history past 4,096 rows goes in frames of at most 4,096, each under 1 MiB, oldest
    /// first: the first from `n` 0, each next one on from the last.
    #[test]
    fn a_long_styled_history_drains_in_frames_under_1_mib() {
        let pending = Conflated::default();
        let key = SubscriptionKey::new(
            crate::it(&format!("equity:{}", "A".repeat(64))),
            Timeframe::OneMinute,
        );
        pending.lock().unwrap().insert(
            1,
            Pending::new(
                "b1".into(),
                key.clone(),
                Some(ChartType::Renko(rust_decimal::Decimal::ONE)),
            ),
        );
        let load = DataMessage::AtomicLoad {
            bars: (0..5_000)
                .map(|i| {
                    crate::data::static_pipeline_tests::minute(
                        1_800_000_000 + 60 * i,
                        100.0 + i as f64,
                        1.0,
                    )
                })
                .collect(),
            source: crate::data::BarSource::Store,
            request_id: 1,
            key,
        };
        assert!(conflate(&pending, 1, load, None));
        let out = drained(&pending, STYLED_NOW);
        let mut n = Vec::new();
        for (header, arrow) in &out {
            assert_eq!(
                *header,
                json!({ "type": "rows", "id": "b1", "history": true })
            );
            let arrow = arrow.as_ref().unwrap();
            assert!(
                frame(header, Some(arrow)).len() < 1 << 20,
                "a frame past 1 MiB"
            );
            let rows = ipc_bricks(arrow);
            assert!(rows.len() <= HISTORY_ROWS);
            n.extend(rows.into_iter().map(|row| row.0));
        }
        assert_eq!(out.len(), 2);
        assert_eq!(n, (0..4_999).collect::<Vec<u64>>());
    }

    /// A style past its cap is a 422 frame and the subscription goes.
    #[test]
    fn a_stream_past_the_cap_is_422_and_dropped() {
        let pending = Conflated::default();
        let key = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::OneMinute);
        let tiny = "0.0001".parse().unwrap();
        pending.lock().unwrap().insert(
            1,
            Pending::new("b1".into(), key.clone(), Some(ChartType::Renko(tiny))),
        );
        let load = DataMessage::AtomicLoad {
            bars: [100.0, 200.0]
                .iter()
                .zip(0..)
                .map(|(c, i)| {
                    crate::data::static_pipeline_tests::minute(1_800_000_000 + 60 * i, *c, 1.0)
                })
                .collect(),
            source: crate::data::BarSource::Store,
            request_id: 1,
            key,
        };
        assert!(conflate(&pending, 1, load, None));
        let out = drained(&pending, STYLED_NOW);
        assert_eq!(out.len(), 1);
        assert_eq!(
            out[0].0,
            json!({ "type": "error", "id": "b1", "status": 422,
                    "error": { "error": "too_many_rows", "reason": "box too small for this span: over 50000 rows" } })
        );
        assert!(pending.lock().unwrap().is_empty(), "dropped");
    }

    /// `get/bars`' style words: each bad one a 400 naming it, a box too small 422; Heikin Ashi the bars'
    /// schema, a stream's style a 400 naming its word.
    #[test]
    fn get_bars_style_words_refuse_by_name() {
        let bars = renko_minutes();
        let base = "symbols=equity:AAPL&timeframe=1m&limit=100";
        for (words, named) in [
            ("box=1", "box"),
            ("style=candles", "style"),
            ("style=renko", "box"),
            ("style=renko&box=-1", "box"),
            ("style=renko&box=1&lines=2", "lines"),
            ("style=kagi&box=1&reversal=2", "reversal"),
            ("style=line_break&lines=0", "lines"),
            (
                "style=point_figure&box=1&one_step_back=yes",
                "one_step_back",
            ),
        ] {
            let reply = styled_get(&bars, &format!("{base}&{words}"));
            let body: Value = serde_json::from_slice(&reply.body).unwrap();
            assert_eq!(reply.status, 400, "{words}: {body}");
            assert!(body.to_string().contains(named), "{words}: {body}");
        }
        let too_small = styled_get(&bars, &format!("{base}&style=renko&box=0.00001"));
        let body: Value = serde_json::from_slice(&too_small.body).unwrap();
        assert_eq!(
            (too_small.status, &body["error"]),
            (422, &json!("too_many_rows"))
        );
        let paged = styled_get(
            &bars,
            "symbols=equity:AAPL&timeframe=1m&from=1800000000&to=1800000360&limit=3&style=renko&box=1",
        );
        let body: Value = serde_json::from_slice(&paged.body).unwrap();
        assert_eq!(
            (paged.status, body),
            (
                422,
                json!({ "error": "too_many_rows", "reason": "too many bars to style; narrow from/to" })
            )
        );
        let heikin = styled_get(&bars, &format!("{base}&style=heikin"));
        assert_eq!(heikin.status, 200);
        let batch = read::decode_ipc(&heikin.body).unwrap();
        assert_eq!(batch.schema().fields(), read::bars_schema().fields());
        assert_eq!(batch.num_rows(), bars.len());
        let ReadError::BadAsk { reason } =
            style_of(json!({ "style": "renko", "box": "1", "lines": 3 })).unwrap_err()
        else {
            panic!("a bad_ask");
        };
        assert!(reason.starts_with("lines"), "{reason}");
        assert_eq!(
            style_of(
                json!({ "style": "point_figure", "box": 0.5, "reversal": 1, "one_step_back": true })
            ),
            Ok(Some(ChartType::PointFigure {
                size: "0.5".parse().unwrap(),
                reversal: 1,
                one_step_back: true
            }))
        );
    }

    /// `/ws/agent` answers the window's tokens alone: the agent's and the
    /// sheet's close 4403 `scope` after the auth, the wire and page tokens'
    /// say `hello`.
    #[cfg(unix)]
    #[test]
    fn the_agent_socket_closes_on_the_agents_token() {
        let agent = Arc::new(Agent::new("/nonexistent/taji-wire-tests".into(), 0));
        let addr = chat_wire(agent, Stamper::booted());
        let tokens = tokens();
        let auth = |scope: Scope| {
            let mut socket = dial_at(addr, "/ws/agent", None).unwrap();
            chat_says(
                &mut socket,
                &json!({ "type": "auth", "token": tokens.of(scope) }),
            );
            socket
        };
        for scope in [Scope::Agent, Scope::Sheet] {
            assert_eq!(closed(&mut auth(scope)), (4403, "scope".into()), "{scope}");
        }
        for scope in [Scope::Local, Scope::Page] {
            assert_eq!(
                chat_next(&mut auth(scope)),
                json!({ "type": "hello", "seq": 0 }),
                "{scope}"
            );
        }
    }

    /// `path`'s socket, past its `hello`, on a runtime whose clock then moves
    /// only while the socket waits, so its pings and its deadline pass at once;
    /// the client answers nothing more. The receiver hears the socket end.
    /// A client gone without a close: once `gone`, what it writes (tungstenite's
    /// own pong to each ping) never reaches the socket; `written` counts what does.
    #[derive(Debug)]
    struct Silent {
        stream: TcpStream,
        gone: bool,
        written: usize,
    }

    impl std::io::Read for Silent {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.stream.read(buf)
        }
    }

    impl Write for Silent {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            if self.gone {
                return Ok(buf.len());
            }
            let n = self.stream.write(buf)?;
            self.written += n;
            Ok(n)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            self.stream.flush()
        }
    }

    fn on_a_paused_clock(path: &'static str) -> (WebSocket<Silent>, std::sync::mpsc::Receiver<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (pause, paused) = tokio::sync::oneshot::channel::<()>();
        let (ended, end) = std::sync::mpsc::channel();
        let handle = runtime();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let request = read_request(&mut std::io::BufReader::new(&stream), &Door::Local, |_| {
                true
            })
            .unwrap()
            .unwrap();
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let token = Arc::new(tokens());
            let views = views::Host::new(
                Vec::new,
                crate::views::tests::unlinked(),
                Stamper::booted(),
                handle,
            );
            let (done, served) = tokio::sync::oneshot::channel();
            upgrade(
                stream,
                &request.ws_key.unwrap(),
                rt.handle(),
                None,
                move |socket| {
                    Box::pin(async move {
                        if path == "/ws/live" {
                            let live = Live::new(Stamper::booted(), Carried::default());
                            super::live(socket, token, Door::Local, live, Arc::new(|_, _| {}))
                                .await;
                        } else {
                            let answer: Arc<dyn Fn(Request) -> Reply + Send + Sync> =
                                Arc::new(|_| Reply::json(200, &json!({})));
                            let wire = (token, Door::Local, None);
                            market(
                                socket,
                                wire,
                                Subscriber::none(),
                                views,
                                Arc::default(),
                                answer,
                                Arc::default(),
                            )
                            .await;
                        }
                        let _ = done.send(());
                    })
                },
            );
            let served = rt.block_on(async {
                paused.await.unwrap();
                tokio::time::pause();
                served.await
            });
            if served.is_ok() {
                let _ = ended.send(());
            }
        });
        let stream = TcpStream::connect(addr).unwrap();
        stream.set_read_timeout(Some(HANG)).unwrap();
        let silent = Silent {
            stream,
            gone: false,
            written: 0,
        };
        let dial = format!("ws://{addr}{path}").into_client_request().unwrap();
        let (mut socket, _) = tungstenite::client(dial, silent).unwrap();
        ask(&mut socket, &json!({ "type": "auth", "token": TOKEN }));
        assert_eq!(next(&mut socket)["type"], "hello");
        let silent = socket.get_mut();
        (silent.gone, silent.written) = (true, 0);
        // The clock stops only now: frozen earlier, its auto-advance could pass the auth's wait before the auth is read.
        pause.send(()).unwrap();
        (socket, end)
    }

    /// A client gone without a close, which answers no ping, is closed 4408
    /// once unheard for [`UNHEARD`], however quiet its socket; on `/ws/market`
    /// it is closed 4409 once a ping has gone unanswered for [`SEND_TIMEOUT`].
    #[test]
    fn a_client_that_answers_no_ping_is_closed() {
        for (path, code, reason) in [
            ("/ws/live", 4408, "timeout"),
            ("/ws/market", 4409, "overflow"),
        ] {
            let (mut socket, ended) = on_a_paused_clock(path);
            ended
                .recv_timeout(HANG)
                .unwrap_or_else(|_| panic!("{path}: the socket was held"));
            assert_eq!(closed(&mut socket), (code, reason.into()), "{path}");
            assert_eq!(socket.get_ref().written, 0, "{path}: the client answered");
        }
    }

    /// A frame no WebSocket allows closes 1002 (RFC 6455 section 7.4.1), and a
    /// message past [`CLIENT_MAX`] closes 4400 in fragments as sent whole.
    #[test]
    fn a_protocol_violation_closes_1002_and_a_fragmented_long_message_4400() {
        // A client frame masked with the zero key, so its payload goes as is.
        let masked = |head: u8, payload: &[u8]| {
            let mut frame = vec![head];
            match u8::try_from(payload.len()) {
                Ok(n) if n < 126 => frame.push(0x80 | n),
                _ => {
                    frame.push(0x80 | 126);
                    frame.extend(u16::try_from(payload.len()).unwrap().to_be_bytes());
                }
            }
            frame.extend([0; 4]);
            frame.extend(payload);
            frame
        };
        let fragments: Vec<u8> = (0..100)
            .flat_map(|n| {
                let head = match n {
                    0 => 0x01,
                    99 => 0x80,
                    _ => 0x00,
                };
                masked(head, &[b'x'; 1024])
            })
            .collect();
        let addr = quiet();
        for (said, sent, code) in [
            ("unmasked", vec![0x81, 0x02, b'h', b'i'], 1002),
            ("reserved opcode", masked(0x83, b""), 1002),
            ("continuation with no start", masked(0x80, b"x"), 1002),
            (
                "close naming 1005",
                masked(0x88, &1005u16.to_be_bytes()),
                1002,
            ),
            ("100 KiB in fragments", fragments, 4400),
        ] {
            let mut socket = authed(addr);
            socket.get_mut().write_all(&sent).unwrap();
            assert_eq!(closed(&mut socket).0, code, "{said}");
        }
    }

    /// A trade print as `n`.
    fn print(n: i64) -> taji_brokerage::TradeTick {
        taji_brokerage::TradeTick {
            symbol: "AAPL".into(),
            class: InstrumentClass::Equity,
            provider: taji_databento::provider(),
            price: rust_decimal::Decimal::new(2135, 1),
            size: None,
            exchange: None,
            conditions: Vec::new(),
            ts_event: Some(n),
            ts_init: n,
            delayed: Some(false),
            last_eligible: None,
            aggressor: None,
            off_exchange: None,
            bid: None,
            ask: None,
            side: None,
        }
    }

    /// A re-`stream` refused under an open id ends the subscription it
    /// replaced: past the refusal nothing more is framed under that id.
    #[test]
    fn a_refused_restream_ends_the_open_subscription() {
        use taji_trading::hub::TickEvent;
        let (prints, feed) = Feed::fed(
            DataProduct::Trades,
            &crate::it("equity:AAPL"),
            EquitySession::H24,
            taji_databento::provider(),
        );
        let plane = Arc::new(Ticking(Mutex::new(vec![feed])));
        let views = views::Host::new(Vec::new, plane, Stamper::booted(), runtime());
        let mut socket = market_authed(market_wire_over(Subscriber::none(), views, |_| {
            Reply::json(200, &json!({}))
        }));
        let stream = json!({ "type": "stream", "id": "t1", "product": "trades", "symbols": ["equity:AAPL"], "session": "24h" });
        market_ask(&mut socket, &stream);
        prints.send(TickEvent::Trade(print(1))).unwrap();
        while next_of(&mut socket, "t1").0["type"] != "rows" {}
        let mut refused = stream;
        refused["session"] = "7x".into();
        ask(&mut socket, &refused);
        while next_of(&mut socket, "t1").0["type"] != "error" {}
        // The subscription's feed is gone once its last send is refused.
        until("the subscription ended", || {
            prints.send(TickEvent::Trade(print(2))).is_err()
        });
        market_ask(
            &mut socket,
            &json!({ "type": "get", "id": "g1", "product": "quotes", "query": "symbols=equity:AAPL" }),
        );
        loop {
            let (header, _) = market_next_with(&mut socket);
            assert_ne!(header["id"], "t1", "{header}");
            if header["id"] == "g1" {
                break;
            }
        }
    }

    /// A trades stream behind its writer holds each symbol's newest
    /// [`TICK_DEPTH`] prints, as the hub's upstream does, not every print.
    #[test]
    fn a_stalled_trades_stream_holds_its_newest_prints_alone() {
        use arrow::array::AsArray;
        use arrow::datatypes::Int64Type;
        let pending = Conflated::default();
        pending.lock().unwrap().insert(
            1,
            Pending::Ticks {
                id: "t1".into(),
                product: DataProduct::Trades,
                providers: BTreeMap::from([(crate::it("equity:AAPL"), taji_databento::provider())]),
                frames: BTreeMap::new(),
                statuses: Said::default(),
                quiet: BTreeSet::new(),
                fold: None,
                folded: None,
                failed: None,
            },
        );
        let (sent, spelled) = (1000, spelled(&[crate::it("equity:AAPL")]));
        for n in 1..=sent {
            tick(&pending, 1, Update::Trade(print(n)), &spelled, &|_| {
                (None, None)
            });
        }
        let rows: Vec<_> = (drain(&pending, 0).into_iter())
            .filter_map(|(_, arrow)| arrow)
            .collect();
        assert_eq!(rows.len(), 1);
        let batch = read::decode_ipc(&rows[0]).unwrap();
        let kept = batch.column(2).as_primitive::<Int64Type>();
        assert_eq!(kept.len(), TICK_DEPTH);
        assert_eq!(kept.value(TICK_DEPTH - 1), sent, "the newest kept");
    }

    /// A depth stream's rows header states the scope its frames' metadata
    /// carries, as `get/depth`'s Arrow does.
    #[test]
    fn a_depth_streams_rows_state_their_books_scope() {
        let aapl = crate::it("equity:AAPL");
        let pending = Conflated::default();
        pending.lock().unwrap().insert(
            1,
            Pending::Ticks {
                id: "d1".into(),
                product: DataProduct::Depth,
                providers: BTreeMap::from([(aapl.clone(), taji_alpaca::provider())]),
                frames: BTreeMap::new(),
                statuses: Said::default(),
                quiet: BTreeSet::new(),
                fold: None,
                folded: None,
                failed: None,
            },
        );
        let batch =
            taji_brokerage::reference::depth::to_batch(&[taji_brokerage::reference::depth::Row {
                symbol: "AAPL".into(),
                ts_event: 1,
                ts_init: 1,
                level: 0,
                ..Default::default()
            }])
            .unwrap();
        let mut metadata = batch.schema().metadata().clone();
        metadata.insert(
            read::meta::SCOPE.to_string(),
            r#"{"levels":10,"venues":["XNAS"]}"#.to_string(),
        );
        let schema = batch.schema().as_ref().clone().with_metadata(metadata);
        let batch = batch.with_schema(Arc::new(schema)).unwrap();
        let update = Update::Batch {
            product: DataProduct::Depth,
            symbol: aapl.clone(),
            provider: taji_alpaca::provider(),
            batch,
        };
        tick(&pending, 1, update, &spelled(&[aapl]), &|_| (None, None));
        let rows: Vec<Value> = (drained(&pending, 0).into_iter())
            .filter(|(header, _)| header["type"] == "rows")
            .map(|(header, _)| header)
            .collect();
        assert_eq!(
            rows.iter().map(|h| h["scope"].clone()).collect::<Vec<_>>(),
            [json!({"levels": 10, "venues": ["XNAS"]})]
        );
    }

    /// The `get` reads a market socket has begun, each held until `open`.
    #[derive(Default)]
    struct Reads {
        running: usize,
        peak: usize,
        began: usize,
        open: bool,
    }

    type HeldReads = Arc<(Mutex<Reads>, std::sync::Condvar)>;

    /// A market socket asked `3 * GETS` `get`s, once every one asked its turn
    /// and [`GETS`] of them are read and held; and whether its socket has ended.
    fn held_gets() -> (HeldReads, Client, Arc<AtomicBool>) {
        let reads: HeldReads = Arc::default();
        let held = reads.clone();
        let asked = Arc::new(AtomicUsize::new(0));
        let (addr, ended) = market_wire_asked(
            TcpListener::bind("127.0.0.1:0").unwrap(),
            Subscriber::none(),
            unviewed(),
            Arc::default(),
            move |_| {
                let (reads, opened) = &*held;
                let mut reads = reads.lock().unwrap();
                reads.running += 1;
                reads.began += 1;
                reads.peak = reads.peak.max(reads.running);
                while !reads.open {
                    reads = opened.wait(reads).unwrap();
                }
                reads.running -= 1;
                Reply::json(200, &json!({}))
            },
            asked.clone(),
        );
        let mut socket = market_authed(addr);
        for n in 0..3 * GETS {
            market_ask(
                &mut socket,
                &json!({ "type": "get", "id": format!("g{n}"), "product": "quotes", "query": "symbols=equity:AAPL" }),
            );
        }
        until(&format!("read {GETS}"), || {
            reads.0.lock().unwrap().began >= GETS
        });
        until("every get at its turn", || {
            asked.load(Ordering::SeqCst) == 3 * GETS
        });
        (reads, socket, ended)
    }

    fn open(reads: &HeldReads) {
        reads.0.lock().unwrap().open = true;
        reads.1.notify_all();
    }

    /// Reads `raw` to the kernel's end of it closing, which drops the socket's
    /// task and its `get`s; its pings outpace any read timeout.
    fn kernel_closes(mut raw: TcpStream) {
        let deadline = std::time::Instant::now() + HANG;
        let mut frames = [0; 4096];
        while std::io::Read::read(&mut raw, &mut frames).expect("the kernel closes its end") > 0 {
            assert!(
                std::time::Instant::now() < deadline,
                "the kernel's end stays open"
            );
        }
    }

    /// The code of the next close frame on `raw`, read beneath `tungstenite`
    /// so no close echo goes back: the kernel waits out its close handshake.
    fn close_code(raw: &mut TcpStream) -> u16 {
        let mut read = |n: usize| {
            let mut bytes = vec![0; n];
            std::io::Read::read_exact(raw, &mut bytes).expect("a frame");
            bytes
        };
        loop {
            let head = read(2);
            let length = match head[1] & 0x7f {
                126 => usize::from(u16::from_be_bytes(read(2).try_into().unwrap())),
                127 => usize::try_from(u64::from_be_bytes(read(8).try_into().unwrap())).unwrap(),
                n => usize::from(n),
            };
            let payload = read(length);
            if head[0] & 0x0f == 0x8 {
                return u16::from_be_bytes([payload[0], payload[1]]);
            }
        }
    }

    /// A socket reads at most [`GETS`] `get`s at once, the rest waiting their
    /// turn, and those still waiting when it closes are never read.
    #[test]
    fn a_sockets_gets_are_bounded_and_end_with_it() {
        let (reads, socket, ended) = held_gets();
        assert_eq!(reads.0.lock().unwrap().peak, GETS, "read at once");
        drop(socket);
        until("the socket ended", || ended.load(Ordering::SeqCst));
        open(&reads);
        until("the held reads done", || {
            reads.0.lock().unwrap().running == 0
        });
        assert_eq!(reads.0.lock().unwrap().began, GETS, "read past the close");
    }

    /// A socket the kernel closes reads none of its waiting `get`s while its
    /// close handshake is out: the turns the held reads free start nothing.
    #[test]
    fn a_kernel_closed_socket_reads_no_waiting_get() {
        let (reads, mut socket, _) = held_gets();
        let mut raw = socket.get_ref().try_clone().unwrap();
        ask(&mut socket, &json!({ "type": "nope", "id": "x" }));
        assert_eq!(close_code(&mut raw), 4400);
        open(&reads);
        kernel_closes(raw);
        assert_eq!(reads.0.lock().unwrap().began, GETS, "read past the close");
    }

    /// Every socket sends each frame at once, never held by Nagle's algorithm
    /// behind one not yet acknowledged.
    #[test]
    fn a_socket_sends_without_nagle() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (said, heard) = std::sync::mpsc::channel();
        let rt = runtime();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let request = read_request(&mut std::io::BufReader::new(&stream), &Door::Local, |_| {
                true
            })
            .unwrap()
            .unwrap();
            upgrade(stream, &request.ws_key.unwrap(), &rt, None, move |socket| {
                let _ = said.send(socket.get_ref().tcp.nodelay().unwrap());
                Box::pin(async {})
            });
        });
        let _socket = dial_at(addr, "/ws/market", None).unwrap();
        assert!(heard.recv_timeout(HANG).unwrap());
    }

    /// A down provider on the wire says who acts, as its source's state words it.
    static WINDOW: [taji_plugin::vendor::SourceOption; 1] = [taji_plugin::vendor::SourceOption {
        key: "window",
        label: "The window",
        caption: "Futures from the window.",
        products: &[
            (InstrumentClass::Future, DataProduct::Bars),
            (InstrumentClass::Future, DataProduct::Trades),
        ],
    }];
    static OPTIONED: taji_plugin::vendor::Facts = taji_plugin::vendor::Facts {
        id: "option-down",
        reads: &[
            (
                InstrumentClass::Equity,
                DataProduct::Bars,
                taji_plugin::vendor::Span::Live,
            ),
            (
                InstrumentClass::Equity,
                DataProduct::Trades,
                taji_plugin::vendor::Span::Live,
            ),
        ],
        options: &WINDOW,
        ..taji_plugin::vendor::Facts::NONE
    };

    /// A source that is up, its option `window` down for the person's sign-in.
    struct OptionDown;

    #[taji_plugin::async_trait]
    impl taji_plugin::vendor::Source for OptionDown {
        fn facts(&self) -> &'static taji_plugin::vendor::Facts {
            &OPTIONED
        }
        fn seat(&self, _: &taji_plugin::Cx) -> Option<taji_plugin::vendor::Seated> {
            Some(taji_plugin::vendor::Seated {
                history: None,
                live: None,
                kept: true,
            })
        }
        async fn probe(&self, _: &taji_plugin::Cx) -> Option<taji_plugin::vendor::Plan> {
            None
        }
        async fn read(
            &self,
            _: &taji_plugin::Cx,
            _: &taji_plugin::vendor::Unit,
        ) -> Result<Value, taji_plugin::vendor::VendorError> {
            Err(taji_plugin::vendor::VendorError::Vendor("unused".into()))
        }
        fn reopens(&self) -> bool {
            true
        }
        fn option_state(&self, key: &str) -> Option<taji_plugin::vendor::OptionState> {
            (key == "window").then(|| {
                taji_plugin::vendor::OptionState::Down(taji_plugin::vendor::Downed {
                    state: taji_plugin::vendor::DownState::SignIn,
                    reason: "Sign in to the window".into(),
                })
            })
        }
    }

    /// A hub seating [`OptionDown`].
    fn option_down() -> Arc<taji_trading::hub::Hub> {
        let p = ProviderId::register(OPTIONED.id).expect("an id");
        let hub = taji_trading::hub::Hub::sourced(
            Vec::new(),
            vec![Arc::new(OptionDown)],
            runtime(),
            taji_trading::hub::store::Store::temp(),
        );
        taji_trading::hub::fake::reseat(&hub, p);
        hub
    }

    fn the_window_down() -> Value {
        json!([{"provider": "option-down", "state": "sign_in", "reason": "Sign in to the window", "reopen": true}])
    }

    /// An option's down reaches `data/liveness` and a future bars status, which its products
    /// hold, and `link/data/reopen` takes it; an equity bars status of the same provider does not carry it.
    #[test]
    fn an_options_down_reaches_liveness_and_its_products_alone() {
        let hub = option_down();
        assert_eq!(
            to_wire(super::super::data::liveness(&[]).with_down(&hub.downs()))["down"],
            the_window_down()
        );
        let down_of = |item: &str| {
            let key = SubscriptionKey::new(crate::it(item), Timeframe::OneMinute);
            to_wire(
                Sourced {
                    key,
                    hub: Some(hub.clone()),
                }
                .status(&Provenance::default()),
            )["down"]
                .clone()
        };
        assert_eq!(down_of("future:ESZ26"), the_window_down());
        assert_eq!(down_of("equity:AAPL"), json!([]));
        assert!(hub.reopen(ProviderId::from_wire(OPTIONED.id).expect("an id")));
    }

    /// A tick status carries an option's down where its products hold the stream's, and no
    /// `down` where they do not.
    #[test]
    fn a_tick_status_carries_an_options_down() {
        let hub = option_down();
        let pending = Conflated::default();
        pending.lock().unwrap().insert(
            1,
            Pending::Ticks {
                id: "t1".into(),
                product: DataProduct::Trades,
                providers: BTreeMap::new(),
                frames: BTreeMap::new(),
                statuses: Said {
                    downs: Some((hub, DataProduct::Trades)),
                    ..Said::default()
                },
                quiet: BTreeSet::new(),
                fold: None,
                folded: None,
                failed: None,
            },
        );
        let items = [crate::it("future:ESZ26"), crate::it("equity:AAPL")];
        let spelled = spelled(&items);
        for (symbol, class) in [
            ("ESZ26", InstrumentClass::Future),
            ("AAPL", InstrumentClass::Equity),
        ] {
            let trade = taji_brokerage::TradeTick {
                symbol: symbol.into(),
                class,
                ..print(1)
            };
            tick(&pending, 1, Update::Trade(trade), &spelled, &|_| {
                (None, None)
            });
        }
        let statuses: BTreeMap<String, Value> = (drained(&pending, 0).into_iter())
            .filter(|(header, _)| header["type"] == "status")
            .map(|(header, _)| (header["symbol"].as_str().unwrap().to_string(), header))
            .collect();
        assert_eq!(
            statuses["future:ESZ26"]["down"],
            the_window_down(),
            "{statuses:?}"
        );
        assert_eq!(statuses["equity:AAPL"].get("down"), None, "{statuses:?}");
    }

    #[test]
    fn a_down_provider_carries_its_state() {
        let one = taji_trading::hub::source::Down {
            provider: ProviderId::register("down-wire").unwrap(),
            state: taji_plugin::vendor::DownState::SignIn,
            reason: "Sign in".into(),
            reopen: true,
            products: None,
        };
        assert_eq!(
            serde_json::to_value(down(&one)).unwrap(),
            json!({"provider": "down-wire", "state": "sign_in", "reason": "Sign in", "reopen": true})
        );
    }
}
