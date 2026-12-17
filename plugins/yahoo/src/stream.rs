//! Yahoo's streamer (`plugins/yahoo/README.md` § Stream): ONE socket for the
//! process, opened by the first subscription and closed once no consumer is
//! left, each symbol (Yahoo's spelling) one fan-out of its decoded frames.
//! A drop, or a socket silent past its read deadline, redials with backoff and
//! subscribes again whatever is still held.
//! Rust, not yfinance's `WebSocket`: its `listen()` never returns, and the
//! `python` thread serves one bounded call at a time.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio::sync::{Notify, broadcast};
use tokio_tungstenite::tungstenite::Message;

pub const URL: &str = "wss://streamer.finance.yahoo.com/?version=2";

/// Frames one fan-out buffers per consumer: an equity sends about one a second.
const DEPTH: usize = 1024;
const CONNECT: Duration = Duration::from_secs(10);
const BASE_BACKOFF: Duration = Duration::from_secs(1);
const MAX_BACKOFF: Duration = Duration::from_secs(30);
/// A session this long stayed up: the next drop starts the backoff over.
const STABLE_SESSION: Duration = Duration::from_secs(60);
/// How often the session lets go of the symbols no consumer holds: a consumer
/// leaves by dropping its receiver, which tells the stream nothing.
const PRUNE: Duration = Duration::from_secs(5);
/// No data frame in this long and the socket is redialled: a socket that
/// answers pings but prints nothing is not live, nor is a half-open one
/// (sleep, a network change). Each session in a row that ends on silence
/// doubles it, up to [`MAX_SILENCE`]: a quiet tape is not a dead socket.
const READ_DEADLINE: Duration = Duration::from_secs(30);
const MAX_SILENCE: Duration = Duration::from_secs(300);

/// The `PricingData` fields read: a frame is not a print, and holds no book.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pricing {
    /// Yahoo's spelling, as subscribed.
    pub id: String,
    /// A float32: round it to `price_hint`.
    pub price: f32,
    /// The print's instant, epoch ms in whole seconds.
    pub time: i64,
    /// Absent where 0; a coin's is its day volume.
    pub last_size: Option<i64>,
    /// The price's decimals; a future states none.
    pub price_hint: Option<i64>,
}

/// One `{"type": "pricing", "message": <base64 PricingData>}` text frame
/// decoded; `None` for any other frame.
#[must_use]
pub fn decode(frame: &str) -> Option<Pricing> {
    let frame: Value = serde_json::from_str(frame).ok()?;
    if frame["type"] != "pricing" {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(frame["message"].as_str()?)
        .ok()?;
    pricing(&bytes)
}

/// `pricing.proto`'s `id = 1` (string), `price = 2` (float), and the sint64
/// `time = 3`, `last_size = 22`, `price_hint = 27`; every other field skipped
/// by its wire type.
fn pricing(mut buf: &[u8]) -> Option<Pricing> {
    let mut p = Pricing::default();
    while !buf.is_empty() {
        let key = varint(&mut buf)?;
        match (key >> 3, key & 7) {
            (field, 0) => {
                let raw = varint(&mut buf)?;
                // Zigzag.
                let n = (raw >> 1) as i64 ^ -((raw & 1) as i64);
                match field {
                    3 => p.time = n,
                    // Proto3: 0 is unset; a future sends `price_hint` 0.
                    22 => p.last_size = (n != 0).then_some(n),
                    27 => p.price_hint = (n != 0).then_some(n),
                    _ => {}
                }
            }
            (_, 1) => {
                take(&mut buf, 8)?;
            }
            (field, 2) => {
                let len = usize::try_from(varint(&mut buf)?).ok()?;
                let bytes = take(&mut buf, len)?;
                if field == 1 {
                    p.id = String::from_utf8(bytes.to_vec()).ok()?;
                }
            }
            (field, 5) => {
                let bytes = take(&mut buf, 4)?;
                if field == 2 {
                    p.price = f32::from_le_bytes(bytes.try_into().ok()?);
                }
            }
            _ => return None,
        }
    }
    (!p.id.is_empty()).then_some(p)
}

fn varint(buf: &mut &[u8]) -> Option<u64> {
    let mut n = 0u64;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = buf.split_first()?;
        *buf = rest;
        n |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(n);
        }
    }
    None
}

fn take<'a>(buf: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (head, rest) = (buf.len() >= n).then(|| buf.split_at(n))?;
    *buf = rest;
    Some(head)
}

#[derive(Default)]
struct Held {
    fans: HashMap<String, broadcast::Sender<Pricing>>,
    /// A session task owns the socket.
    running: bool,
}

struct Inner {
    url: String,
    held: Mutex<Held>,
    changed: Notify,
    /// [`READ_DEADLINE`], but in tests.
    deadline: Duration,
    /// [`BASE_BACKOFF`], but in tests.
    backoff: Duration,
}

/// The process's one Yahoo socket. Nothing connects until a subscription.
#[derive(Clone)]
pub struct Stream(Arc<Inner>);

impl Default for Stream {
    fn default() -> Self {
        Self::new(URL)
    }
}

impl std::fmt::Debug for Stream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Stream").finish_non_exhaustive()
    }
}

fn locked(held: &Mutex<Held>) -> std::sync::MutexGuard<'_, Held> {
    held.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Stream {
    #[must_use]
    pub fn new(url: &str) -> Self {
        Self::with_waits(url, READ_DEADLINE, BASE_BACKOFF)
    }

    fn with_waits(url: &str, deadline: Duration, backoff: Duration) -> Self {
        Self(Arc::new(Inner {
            url: url.to_string(),
            held: Mutex::default(),
            changed: Notify::new(),
            deadline,
            backoff,
        }))
    }

    /// `symbol`'s frames (Yahoo's spelling), until the receiver drops. An
    /// unknown symbol draws no frame and no error. Inside a Tokio runtime.
    #[must_use]
    pub fn subscribe(&self, symbol: &str) -> broadcast::Receiver<Pricing> {
        let mut held = locked(&self.0.held);
        let rx = match held.fans.get(symbol) {
            Some(tx) => tx.subscribe(),
            None => {
                let (tx, rx) = broadcast::channel(DEPTH);
                held.fans.insert(symbol.to_string(), tx);
                rx
            }
        };
        if held.running {
            self.0.changed.notify_one();
        } else {
            held.running = true;
            tokio::spawn(session(self.0.clone()));
        }
        rx
    }
}

/// The symbols still held, those no consumer holds dropped; `None` once none
/// is, which ends the session under the same lock a subscription takes.
fn held(inner: &Inner) -> Option<BTreeSet<String>> {
    let mut held = locked(&inner.held);
    held.fans.retain(|_, tx| tx.receiver_count() > 0);
    if held.fans.is_empty() {
        held.running = false;
        return None;
    }
    Some(held.fans.keys().cloned().collect())
}

fn backoff(base: Duration, attempt: u32) -> Duration {
    (base * (1 << attempt.saturating_sub(1).min(10))).min(MAX_BACKOFF)
}

/// Why a connection ended.
enum Down {
    /// No data frame within the deadline: the tape may only be quiet.
    Silent(String),
    Failed(String),
}

async fn session(inner: Arc<Inner>) {
    let mut attempt: u32 = 0;
    let mut silent: u32 = 0;
    loop {
        let up = Instant::now();
        let why = match run(&inner, &mut silent).await {
            Ok(()) => return,
            Err(Down::Silent(why)) => {
                attempt = 0;
                why
            }
            Err(Down::Failed(why)) => {
                attempt = if up.elapsed() >= STABLE_SESSION {
                    1
                } else {
                    attempt.saturating_add(1)
                };
                why
            }
        };
        log::warn!("yahoo stream: {why}; reconnecting");
        tokio::time::sleep(backoff(inner.backoff, attempt)).await;
        if held(&inner).is_none() {
            return;
        }
    }
}

type Sink = futures_util::stream::SplitSink<
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
    Message,
>;

async fn send(tx: &mut Sink, verb: &str, symbols: Vec<&String>) -> Result<(), String> {
    if symbols.is_empty() {
        return Ok(());
    }
    tx.send(Message::text(json!({ verb: symbols }).to_string()))
        .await
        .map_err(|e| format!("{verb}: {e}"))
}

/// One connection: what is held subscribed, frames routed, until the socket
/// drops (`Err`) or nothing is held (`Ok`). `silent` counts the sessions in a
/// row that ended on silence; a data frame zeroes it.
async fn run(inner: &Inner, silent: &mut u32) -> Result<(), Down> {
    let (ws, _) = tokio::time::timeout(CONNECT, tokio_tungstenite::connect_async(&inner.url))
        .await
        .map_err(|_| Down::Failed(format!("{}: no connection in {CONNECT:?}", inner.url)))?
        .map_err(|e| Down::Failed(format!("{}: {e}", inner.url)))?;
    let (mut tx, mut rx) = ws.split();
    let mut subscribed = BTreeSet::new();
    let mut sweep = tokio::time::interval(PRUNE);
    let mut due = true;
    let mut heard = tokio::time::Instant::now();
    loop {
        if due {
            let Some(held) = held(inner) else {
                let _ = tx.close().await;
                return Ok(());
            };
            send(&mut tx, "subscribe", held.difference(&subscribed).collect())
                .await
                .map_err(Down::Failed)?;
            send(
                &mut tx,
                "unsubscribe",
                subscribed.difference(&held).collect(),
            )
            .await
            .map_err(Down::Failed)?;
            subscribed = held;
            due = false;
        }
        let deadline = inner
            .deadline
            .saturating_mul(1 << (*silent).min(16))
            .min(MAX_SILENCE);
        tokio::select! {
            () = inner.changed.notified() => due = true,
            _ = sweep.tick() => due = true,
            frame = tokio::time::timeout_at(heard + deadline, rx.next()) => {
                let Ok(frame) = frame else {
                    *silent = silent.saturating_add(1);
                    return Err(Down::Silent(format!("no data frame in {deadline:?}")));
                };
                let frame = frame
                    .ok_or_else(|| Down::Failed("the socket ended".into()))?
                    .map_err(|e| Down::Failed(e.to_string()))?;
                match frame {
                    Message::Text(text) => {
                        heard = tokio::time::Instant::now();
                        *silent = 0;
                        if let Some(p) = decode(text.as_str())
                            && let Some(fan) = locked(&inner.held).fans.get(&p.id)
                        {
                            let _ = fan.send(p);
                        }
                    }
                    Message::Ping(p) => tx.send(Message::Pong(p)).await.map_err(|e| Down::Failed(format!("pong: {e}")))?,
                    Message::Close(c) => return Err(Down::Failed(format!("closed: {c:?}"))),
                    _ => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A wait ends on an event; this only ends a hang.
    const HANG: Duration = Duration::from_secs(60);

    /// A dropped socket is dialed again and what is held subscribed again:
    /// the one receiver hears both connections' frames.
    #[tokio::test]
    async fn a_dropped_stream_redials_and_resubscribes() {
        let aapl = r#"{"type":"pricing","message":"CgRBQVBMFQAAyUIY0Jyh6a9oKgNOTVMwCDgBRQAAAD9I0A9lAAAAP7ABKNgBBPUCAAAAP/0CAAAAPw=="}"#;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a port");
        let url = format!("ws://{}", listener.local_addr().expect("an address"));
        let server = tokio::spawn(async move {
            let mut asked = Vec::new();
            for _ in 0..2 {
                let (socket, _) = listener.accept().await.expect("a dial");
                let mut ws = tokio_tungstenite::accept_async(socket)
                    .await
                    .expect("a handshake");
                let Some(Ok(Message::Text(sub))) = ws.next().await else {
                    panic!("no subscribe");
                };
                asked.push(sub.to_string());
                ws.send(Message::text(aapl)).await.expect("a frame");
                // Dropped without a close frame, as a cut connection.
            }
            asked
        });
        let stream = Stream::new(&url);
        let mut rx = stream.subscribe("AAPL");
        for _ in 0..2 {
            let p = tokio::time::timeout(HANG, rx.recv())
                .await
                .expect("a frame in time")
                .expect("a frame");
            assert_eq!(p.id, "AAPL");
        }
        assert_eq!(
            server.await.expect("the server"),
            [r#"{"subscribe":["AAPL"]}"#; 2]
        );
    }

    /// A socket that takes the subscribe and then says nothing (a half-open
    /// connection after sleep or a network change) is redialled.
    #[tokio::test]
    async fn a_silent_socket_is_redialled() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a port");
        let url = format!("ws://{}", listener.local_addr().expect("an address"));
        let stream = Stream::with_waits(&url, Duration::from_millis(300), BASE_BACKOFF);
        let _rx = stream.subscribe("AAPL");

        let (socket, _) = listener.accept().await.expect("a dial");
        let mut silent = tokio_tungstenite::accept_async(socket)
            .await
            .expect("a handshake");
        silent
            .next()
            .await
            .expect("the subscribe")
            .expect("a frame");

        let redial = tokio::time::timeout(HANG, listener.accept()).await;
        assert!(redial.is_ok(), "a silent socket is redialled");
        drop(silent);
    }

    /// A socket that answers with pings and pongs but prints nothing reads
    /// as silent and is redialled.
    #[tokio::test]
    async fn a_socket_that_only_pongs_is_redialled() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a port");
        let url = format!("ws://{}", listener.local_addr().expect("an address"));
        let stream = Stream::with_waits(&url, Duration::from_millis(300), BASE_BACKOFF);
        let _rx = stream.subscribe("AAPL");

        let (socket, _) = listener.accept().await.expect("a dial");
        let mut pongs = tokio_tungstenite::accept_async(socket)
            .await
            .expect("a handshake");
        pongs.next().await.expect("the subscribe").expect("a frame");
        let keepalive = tokio::spawn(async move {
            loop {
                if pongs.send(Message::Pong(Vec::new().into())).await.is_err()
                    || pongs.send(Message::Ping(Vec::new().into())).await.is_err()
                {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        });

        let redial = tokio::time::timeout(HANG, listener.accept()).await;
        keepalive.abort();
        assert!(redial.is_ok(), "a socket that only pongs is redialled");
    }

    /// A `Stream` holding AAPL with no session running: a test drives `run` itself.
    fn held_stream(url: &str, deadline: Duration) -> (Stream, broadcast::Receiver<Pricing>) {
        let stream = Stream::with_waits(url, deadline, Duration::from_millis(10));
        let (tx, rx) = broadcast::channel(8);
        locked(&stream.0.held).fans.insert("AAPL".into(), tx);
        (stream, rx)
    }

    /// A server that takes `dials` connections, sends `first` on each, and holds them open.
    async fn quiet_server(
        dials: usize,
        first: Option<&'static str>,
    ) -> (String, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a port");
        let url = format!("ws://{}", listener.local_addr().expect("an address"));
        let server = tokio::spawn(async move {
            let mut held = Vec::new();
            for _ in 0..dials {
                let (socket, _) = listener.accept().await.expect("a dial");
                let mut ws = tokio_tungstenite::accept_async(socket)
                    .await
                    .expect("a handshake");
                if let Some(frame) = first {
                    ws.send(Message::text(frame)).await.expect("a frame");
                }
                held.push(ws);
            }
            std::future::pending::<()>().await;
        });
        (url, server)
    }

    async fn silent_run(stream: &Stream, silent: &mut u32) -> String {
        match tokio::time::timeout(HANG, run(&stream.0, silent))
            .await
            .expect("the deadline ends the session")
        {
            Err(Down::Silent(why)) => why,
            Err(Down::Failed(why)) => panic!("failed, not silent: {why}"),
            Ok(()) => panic!("nothing is held"),
        }
    }

    /// Each session in a row that ends on silence waits twice as long for a
    /// data frame: the deadline it waited is the one it names.
    #[tokio::test]
    async fn a_quiet_tape_lengthens_its_silence_deadline() {
        let (url, server) = quiet_server(2, None).await;
        let (stream, _rx) = held_stream(&url, Duration::from_millis(50));
        let mut silent = 0;
        assert_eq!(
            silent_run(&stream, &mut silent).await,
            "no data frame in 50ms"
        );
        assert_eq!(
            silent_run(&stream, &mut silent).await,
            "no data frame in 100ms"
        );
        assert_eq!(silent, 2);
        server.abort();
    }

    /// A data frame starts the deadline over: after a long run of silent
    /// sessions the first deadline is the 300 s cap, so only a frame that
    /// zeroes the count lets the next one end at the base.
    #[tokio::test]
    async fn a_data_frame_starts_the_silence_deadline_over() {
        let aapl = r#"{"type":"pricing","message":"CgRBQVBMFQAAyUIY0Jyh6a9oKgNOTVMwCDgBRQAAAD9I0A9lAAAAP7ABKNgBBPUCAAAAP/0CAAAAPw=="}"#;
        let (url, server) = quiet_server(1, Some(aapl)).await;
        let (stream, _rx) = held_stream(&url, Duration::from_millis(50));
        let mut silent = 20;
        assert_eq!(
            silent_run(&stream, &mut silent).await,
            "no data frame in 50ms"
        );
        assert_eq!(silent, 1);
        server.abort();
    }
}
