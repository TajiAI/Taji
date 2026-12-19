//! Egress equivalence: a loopback upstream that records what arrives, and
//! golden files of it in a canonical form, so a vendor on `Egress`
//! is proven by sending the same bytes as its own client does.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use reqwest::header::{HeaderMap, HeaderValue, SEC_WEBSOCKET_PROTOCOL};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{
    Callback, ErrorResponse, Request, Response,
};
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, Respond, ResponseTemplate};
use zeroize::Zeroizing;

use super::{Egress, Grant, Login};

/// A base URL nothing answers at: port 1 is never an ephemeral port, so no
/// test's `bind(:0)` is handed it, and every connect is refused. (A freed
/// port can be re-bound by a parallel test; a bound, never-listening socket
/// hangs the connect on macOS.)
pub const REFUSED: &str = "http://127.0.0.1:1";

/// What arrived upstream. No `Debug`: it holds the values sent.
#[derive(Clone, PartialEq, Eq)]
pub enum Sent {
    Http {
        method: String,
        target: String,
        headers: BTreeMap<String, String>,
        body: Vec<u8>,
    },
    Handshake {
        target: String,
        headers: BTreeMap<String, String>,
    },
    Frame {
        binary: bool,
        payload: Vec<u8>,
    },
}

type Log = Arc<Mutex<Vec<Sent>>>;

/// wiremock HTTP plus a websocket acceptor, both on 127.0.0.1.
pub struct Upstream {
    http: MockServer,
    ws: SocketAddr,
    heard: Log,
    /// Woken at each request a queued answer serves and each handshake and frame heard.
    moved: Arc<Notify>,
    script: Arc<Mutex<Vec<Message>>>,
    acceptor: JoinHandle<()>,
}

impl Drop for Upstream {
    fn drop(&mut self) {
        self.acceptor.abort();
    }
}

impl Upstream {
    pub async fn start() -> Self {
        let http = MockServer::start().await;
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a loopback port");
        let ws = listener.local_addr().expect("a bound address");
        let heard = Log::default();
        let moved = Arc::<Notify>::default();
        let script = Arc::<Mutex<Vec<Message>>>::default();
        let acceptor = tokio::spawn(accept(
            listener,
            heard.clone(),
            moved.clone(),
            script.clone(),
        ));
        Self {
            http,
            ws,
            heard,
            moved,
            script,
            acceptor,
        }
    }

    pub fn http(&self) -> String {
        self.http.uri()
    }

    pub fn ws(&self) -> String {
        format!("ws://{}", self.ws)
    }

    /// Queues one answer; answers and redirects serve one request each, in
    /// the order given.
    pub async fn answer(&self, status: u16, body: &str) {
        self.queue(ResponseTemplate::new(status).set_body_string(body))
            .await;
    }

    /// Queues one redirect to `location`.
    pub async fn redirect(&self, status: u16, location: &str) {
        self.queue(ResponseTemplate::new(status).insert_header("location", location))
            .await;
    }

    async fn queue(&self, template: ResponseTemplate) {
        Mock::given(any())
            .respond_with(Told(template, self.moved.clone()))
            .up_to_n_times(1)
            .mount(&self.http)
            .await;
    }

    /// The script of each later connection: one frame sent at accept, then
    /// one after each frame heard.
    pub async fn say(&self, frames: Vec<Message>) {
        *self.script.lock().unwrap_or_else(PoisonError::into_inner) = frames;
    }

    /// Every HTTP request in arrival order, then every handshake and data
    /// frame in arrival order: HTTP always first, however the two
    /// interleaved, so a golden does not depend on timing.
    pub async fn sent(&self) -> Vec<Sent> {
        let requests = self
            .http
            .received_requests()
            .await
            .expect("wiremock records requests");
        let mut sent: Vec<Sent> = requests
            .into_iter()
            .map(|r| Sent::Http {
                method: r.method.to_string(),
                target: target(r.url.path(), r.url.query()),
                headers: headers(&r.headers),
                body: r.body,
            })
            .collect();
        sent.extend(
            self.heard
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .cloned(),
        );
        sent
    }

    /// [`Upstream::sent`] once it holds `n` items, looked at again each time
    /// one arrives; panics past a minute.
    pub async fn heard(&self, n: usize) -> Vec<Sent> {
        let heard = async {
            loop {
                let moved = self.moved.notified();
                let sent = self.sent().await;
                if sent.len() >= n {
                    return sent;
                }
                moved.await;
            }
        };
        tokio::time::timeout(Duration::from_secs(60), heard)
            .await
            .unwrap_or_else(|_| panic!("{n} items not heard in a minute"))
    }
}

/// A queued answer that says it served.
struct Told(ResponseTemplate, Arc<Notify>);

impl Respond for Told {
    fn respond(&self, _: &wiremock::Request) -> ResponseTemplate {
        self.1.notify_waiters();
        self.0.clone()
    }
}

async fn accept(
    listener: TcpListener,
    heard: Log,
    moved: Arc<Notify>,
    script: Arc<Mutex<Vec<Message>>>,
) {
    while let Ok((tcp, _)) = listener.accept().await {
        let frames = script
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        tokio::spawn(serve(tcp, heard.clone(), moved.clone(), frames));
    }
}

/// Logs the handshake it is handed and accepts the first subprotocol
/// offered, as a client that offers one requires.
struct Record(Log, Arc<Notify>);

impl Callback for Record {
    fn on_request(self, req: &Request, mut resp: Response) -> Result<Response, ErrorResponse> {
        let offered = req
            .headers()
            .get(SEC_WEBSOCKET_PROTOCOL)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(',').next());
        if let Some(first) = offered {
            let first = HeaderValue::from_str(first.trim()).expect("a slice of a header value");
            resp.headers_mut().insert(SEC_WEBSOCKET_PROTOCOL, first);
        }
        let uri = req.uri();
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Sent::Handshake {
                target: target(uri.path(), uri.query()),
                headers: headers(req.headers()),
            });
        self.1.notify_waiters();
        Ok(resp)
    }
}

async fn serve(tcp: TcpStream, heard: Log, moved: Arc<Notify>, frames: Vec<Message>) {
    let Ok(mut ws) =
        tokio_tungstenite::accept_hdr_async(tcp, Record(heard.clone(), moved.clone())).await
    else {
        return;
    };
    let mut frames = frames.into_iter();
    if let Some(frame) = frames.next()
        && ws.send(frame).await.is_err()
    {
        return;
    }
    while let Some(Ok(message)) = ws.next().await {
        // Control frames are the protocol's, not the client's payload.
        let (binary, payload) = match message {
            Message::Text(text) => (false, text.as_bytes().to_vec()),
            Message::Binary(bytes) => (true, bytes.to_vec()),
            Message::Ping(_) | Message::Pong(_) | Message::Close(_) | Message::Frame(_) => continue,
        };
        heard
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Sent::Frame { binary, payload });
        moved.notify_waiters();
        if let Some(frame) = frames.next()
            && ws.send(frame).await.is_err()
        {
            return;
        }
    }
}

fn target(path: &str, query: Option<&str>) -> String {
    match query {
        Some(query) => format!("{path}?{query}"),
        None => path.to_owned(),
    }
}

fn headers(map: &HeaderMap) -> BTreeMap<String, String> {
    map.keys()
        .map(|name| {
            let values: Vec<_> = map
                .get_all(name)
                .iter()
                .map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned())
                .collect();
            (name.as_str().to_owned(), values.join(", "))
        })
        .collect()
}

/// One login for `plugin`, its record named `plugin`, granted 127.0.0.1
/// only; and its table, for a test that admits another login beside it.
pub fn fixed(plugin: &str, identity: &[&str], fields: &[(&str, &str)]) -> (Egress, Login) {
    let egress = Egress::new();
    let login = egress.admit(Grant {
        plugin,
        record: plugin,
        identity,
        fields: fields
            .iter()
            .map(|(name, value)| (*name, Zeroizing::new((*value).to_owned())))
            .collect(),
        hosts: &["127.0.0.1"],
        reveal: &[],
    });
    (egress, login)
}

/// Compares `sent`'s canonical form with the file at `path` (absolute);
/// writes it instead only under `EGRESS_RECORD=1`.
pub fn golden(path: &str, sent: &[Sent]) {
    let text = canonical(sent);
    // Cargo gives a test its own package's version at run time, which is the version a plugin sends.
    let text = match std::env::var("CARGO_PKG_VERSION") {
        Ok(version) if !version.is_empty() => text.replace(&version, "[VERSION]"),
        _ => text,
    };
    if std::env::var_os("EGRESS_RECORD").is_some_and(|v| v == "1") {
        if let Some(dir) = std::path::Path::new(path).parent() {
            std::fs::create_dir_all(dir).expect("the golden's directory");
        }
        std::fs::write(path, text).expect("the golden written");
        return;
    }
    let want = std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("{path}: {e}; record it with EGRESS_RECORD=1"));
    assert!(
        want == text,
        "{path} differs from what was sent\n--- golden\n{want}--- sent\n{text}"
    );
}

/// Method, path and query, headers sorted without `host` (and a handshake's
/// random `sec-websocket-key`), then the body; frames exact. Bytes that are
/// not UTF-8, and every binary frame, are `hex:`.
fn canonical(sent: &[Sent]) -> String {
    let mut out = String::new();
    for item in sent {
        match item {
            Sent::Http {
                method,
                target,
                headers,
                body,
            } => {
                writeln!(out, "http {method} {target}").expect("a String takes any write");
                lines(&mut out, headers, &["host"]);
                if !body.is_empty() {
                    let body = std::str::from_utf8(body).map_or_else(|_| hex(body), str::to_owned);
                    writeln!(out, "body {body}").expect("a String takes any write");
                }
            }
            Sent::Handshake { target, headers } => {
                writeln!(out, "handshake {target}").expect("a String takes any write");
                lines(&mut out, headers, &["host", "sec-websocket-key"]);
            }
            Sent::Frame { binary, payload } => {
                let payload = match std::str::from_utf8(payload) {
                    Ok(text) if !binary => text.to_owned(),
                    _ => hex(payload),
                };
                writeln!(out, "frame {payload}").expect("a String takes any write");
            }
        }
        out.push('\n');
    }
    out
}

fn lines(out: &mut String, headers: &BTreeMap<String, String>, without: &[&str]) {
    for (name, value) in headers {
        if !without.contains(&name.as_str()) {
            writeln!(out, "{name}: {value}").expect("a String takes any write");
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::from("hex:");
    for b in bytes {
        write!(out, "{b:02x}").expect("a String takes any write");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_refused_address_refuses_and_cannot_be_taken() {
        let addr = REFUSED.trim_start_matches("http://");
        let err = TcpStream::connect(addr).await.unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::ConnectionRefused);
        // Unix keeps ports below 1024 from a test; Windows has no such ports.
        #[cfg(unix)]
        assert!(std::net::TcpListener::bind(addr).is_err());
    }
}
