//! A process plugin's relay, on its own listener beside its tunnels (`proxy`):
//! `<METHOD> /http/<host>[:port]/<path>` sends one request and `GET
//! /ws/<host>[:port]/<path>` opens one websocket, in origin form or in absolute
//! form naming the listener, or after a `CONNECT` to the listener itself
//! (`proxy`), each to a `[sign_in]` host ([`Relay::hosts`]) through the
//! plugin's `Login`, so a marker its hello carried reaches that host as its
//! value and every answer, header and message comes back through
//! `Login::redact`. A name is reached by https or wss on vetted addresses (a
//! socket on the very ones its name was checked on), a declared `ip:port`
//! literal by http or ws. A marker in a socket's query is swapped as in a
//! request's. A request holding a marker is refused unless it is a `GET`, a
//! websocket (unless [`Relay::streams`] is `false`, when a message holding one
//! closes the plugin's leg with 1008 and the vendor's with no code), a `POST`
//! to a `seal` url or any method under a `posts` prefix; the rest never pass
//! the swap. A `seal` url's answer moves its fields into the login and reaches
//! the plugin with their markers, and a `token` url's 400 or 401 is a refused
//! refresh ([`Relay::refused`]). Any other answer is relayed as it arrives,
//! chunked, its parts redacted (`Login::redact_part`), cut without its last
//! chunk past 64 MiB or after 60 s with no part; the plugin's close drops it. A websocket pings its vendor every
//! [`Relay::ping`] ([`PING`] in the kernel) and is closed, both legs with 1001,
//! when the vendor has sent no frame, a pong included, for three of them. Caps:
//! 8 sockets, 1 MiB a message either way (a vendor's refused at its frame's
//! header, before its payload is read), the vendor's handshake in 10 s; 8
//! requests awaiting their answer's head, 30 s to it; a request body of 8 MiB,
//! and a `seal` url's answer, read whole, 8 MiB in the 30 s. Each refusal is a
//! 403 naming the fix and one line in the plugin's log.

use std::fmt;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use futures_util::{SinkExt, StreamExt};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::{Method, StatusCode, Url};
use serde_json::Value;
use taji_plugin::vendor::brokerage::egress::{Frame, Login, LoginId, SendError, Socket};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::Semaphore;
use tokio::time::{Instant, MissedTickBehavior};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::error::CapacityError;
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, Role, WebSocketConfig};
use tokio_tungstenite::tungstenite::{self, Message, http};

use crate::proxy::{self, Ctx, Hosts, Resolve, Rule, barred, names_listener, split_target};

const SOCKETS: usize = 8;
const SENDS: usize = 8;
const MESSAGE_MAX: usize = 1 << 20;
const BODY_MAX: usize = 8 << 20;
const STREAM_MAX: usize = 64 << 20;
const STREAM_IDLE: Duration = Duration::from_secs(60);
const SEND_WAIT: Duration = Duration::from_secs(30);
const HANDSHAKE_WAIT: Duration = Duration::from_secs(10);
/// The kernel's [`Relay::ping`].
pub const PING: Duration = Duration::from_secs(10);
/// The close frame to a leg that may not be reading.
const CLOSE_WAIT: Duration = Duration::from_secs(5);
const MARK: &[u8] = b"taji-ref-";
/// The header naming what a seal moved in; the vendor's own is dropped.
const SEALED: &str = "taji-sealed";
/// The kernel's own on either leg: the vendor's leg is the kernel's connection.
const KERNELS: [&str; 13] = [
    "host",
    "connection",
    "keep-alive",
    "proxy-connection",
    "proxy-authorization",
    "proxy-authenticate",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
    "content-length",
    "accept-encoding",
    "range",
];

/// Told a login's refresh was refused, with the sentence to show.
type Refused = dyn Fn(&LoginId, String) + Send + Sync;

/// What a plugin's listener relays with: its login now, and what its manifest lets a marker do.
pub struct Relay {
    pub login: Arc<dyn Fn() -> Option<Login> + Send + Sync>,
    /// `proxy::Hosts` over `[sign_in] hosts`.
    pub hosts: Hosts,
    /// url, the pointers sealed in its answer.
    pub seal: Vec<(String, Vec<String>)>,
    pub posts: Vec<String>,
    pub token: Option<String>,
    pub refused: Arc<Refused>,
    /// How often a websocket's vendor is pinged; silent for three of these, it is cut.
    pub ping: Duration,
    /// Whether a websocket may carry a marker; when `false`, an upgrade holding
    /// one is refused and a message holding one closes the socket.
    pub streams: bool,
}

impl fmt::Debug for Relay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Relay")
            .field("hosts", &self.hosts)
            .field("seal", &self.seal)
            .field("posts", &self.posts)
            .field("token", &self.token)
            .field("ping", &self.ping)
            .field("streams", &self.streams)
            .finish_non_exhaustive()
    }
}

/// A relay on one listener: its client, whose resolver answers only vetted
/// addresses, and its caps.
pub(crate) struct Relaying {
    relay: Arc<Relay>,
    client: reqwest::Client,
    sockets: Arc<Semaphore>,
    sends: Semaphore,
}

impl Relaying {
    pub(crate) fn new(
        relay: Arc<Relay>,
        resolve: Resolve,
        resolves: Arc<Semaphore>,
    ) -> std::io::Result<Self> {
        let client = reqwest::Client::builder()
            .dns_resolver(Arc::new(Vetted { resolve, resolves }))
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .no_gzip()
            .no_brotli()
            .no_deflate()
            .no_zstd()
            .build()
            .map_err(std::io::Error::other)?;
        Ok(Self {
            relay,
            client,
            sockets: Arc::new(Semaphore::new(SOCKETS)),
            sends: Semaphore::new(SENDS),
        })
    }
}

/// The relay client's resolver: a name's addresses, each public, or none.
struct Vetted {
    resolve: Resolve,
    resolves: Arc<Semaphore>,
}

impl reqwest::dns::Resolve for Vetted {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let (resolve, resolves) = (self.resolve, self.resolves.clone());
        Box::pin(async move {
            let addrs = proxy::lookup(resolve, &resolves, name.as_str(), 0).await?;
            Ok(Box::new(addrs.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

/// A relay request's target.
pub(crate) struct Route {
    ws: bool,
    host: String,
    port: u16,
    literal: bool,
    /// The path and query, `/` when none.
    path: String,
}

impl Route {
    fn url(&self) -> String {
        let scheme = match (self.ws, self.literal) {
            (true, true) => "ws",
            (true, false) => "wss",
            (false, true) => "http",
            (false, false) => "https",
        };
        let (host, port, path) = (&self.host, self.port, &self.path);
        if self.literal || port != 443 {
            format!("{scheme}://{host}:{port}{path}")
        } else {
            format!("{scheme}://{host}{path}")
        }
    }
}

/// `/http/<authority><path>` or `/ws/<authority><path>`, in origin form or in
/// absolute form naming `listener`.
pub(crate) fn route(target: &str, listener: SocketAddr) -> Option<Route> {
    let target = match target.strip_prefix("http://") {
        Some(t) => {
            let at = t.find('/')?;
            names_listener(&t[..at], listener).then_some(&t[at..])?
        }
        None => target,
    };
    let (ws, tail) = match (target.strip_prefix("/ws/"), target.strip_prefix("/http/")) {
        (Some(t), _) => (true, t),
        (_, Some(t)) => (false, t),
        _ => return None,
    };
    let (authority, rest) = tail.split_at(tail.find(['/', '?']).unwrap_or(tail.len()));
    let (host, port) = match split_target(authority) {
        Some(hp) => hp,
        None if !authority.is_empty() && !authority.contains(':') => (authority, 443),
        None => return None,
    };
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    Some(Route {
        ws,
        host: host.to_ascii_lowercase(),
        port,
        literal: bare.parse::<IpAddr>().is_ok(),
        path: match rest.chars().next() {
            Some('/') => rest.to_string(),
            _ => format!("/{rest}"),
        },
    })
}

/// A refusal's one line in the plugin's log, and its sentence.
struct Refuse<'a> {
    ctx: &'a Ctx,
    what: &'a str,
    target: &'a str,
}

impl Refuse<'_> {
    fn why(&self, why: String) -> String {
        self.ctx.refuse(self.what, self.target, &why);
        why
    }
}

/// `status` with `body` as a line, or no body when it is empty.
async fn respond(client: &mut TcpStream, status: &str, body: &str) {
    let body = if body.is_empty() {
        String::new()
    } else {
        format!("{body}\n")
    };
    let msg = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = client.write_all(msg.as_bytes()).await;
}

/// The request's headers but the kernel's own and the websocket's handshake
/// (its subprotocol kept).
fn forwarded(head: &str) -> impl Iterator<Item = (String, &str)> {
    head.lines().skip(1).filter_map(|line| {
        let (k, v) = line.split_once(':')?;
        let k = k.trim().to_ascii_lowercase();
        let kernels = KERNELS.contains(&k.as_str())
            || k.starts_with("sec-websocket-") && k != "sec-websocket-protocol";
        (!kernels).then(|| (k, v.trim()))
    })
}

fn header(head: &str, name: &str) -> Option<String> {
    head.lines().skip(1).find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim()
            .eq_ignore_ascii_case(name)
            .then(|| v.trim().to_string())
    })
}

fn headers(pairs: impl Iterator<Item = (String, impl AsRef<str>)>) -> Result<HeaderMap, String> {
    let mut map = HeaderMap::new();
    for (k, v) in pairs {
        let name = HeaderName::from_bytes(k.as_bytes())
            .map_err(|_| format!("`{k}` is not a header name"))?;
        let value = HeaderValue::from_str(v.as_ref())
            .map_err(|_| format!("header `{k}` is not a header value"))?;
        map.append(name, value);
    }
    Ok(map)
}

/// Whether `bytes` hold a marker's prefix: any `taji-ref-` counts.
fn marked(bytes: &[u8]) -> bool {
    bytes.windows(MARK.len()).any(|w| w == MARK)
}

/// A marker anywhere `Login::send` swaps one: the url, a header value (inside
/// a `Basic` credential too), the body.
fn holds_marker(url: &str, headers: &HeaderMap, body: &[u8]) -> bool {
    let basic = |v: &HeaderValue| {
        let bytes = v.as_bytes();
        bytes
            .get(..6)
            .is_some_and(|s| s.eq_ignore_ascii_case(b"basic "))
            && STANDARD
                .decode(bytes[6..].trim_ascii())
                .is_ok_and(|d| marked(&d))
    };
    marked(url.as_bytes())
        || marked(body)
        || headers.values().any(|v| marked(v.as_bytes()) || basic(v))
}

/// Whether `url` is `declared`'s scheme, host and port, and its path or one
/// under it, by whole path segment: `/v1/orders-x` is not under `/v1/orders`.
fn under(url: &Url, declared: &str, exact: bool) -> bool {
    let Ok(d) = Url::parse(declared) else {
        return false;
    };
    url.scheme() == d.scheme()
        && url.host_str() == d.host_str()
        && url.port_or_known_default() == d.port_or_known_default()
        && if exact {
            url.path() == d.path()
        } else {
            url.path().strip_prefix(d.path()).is_some_and(|rest| {
                rest.is_empty() || d.path().ends_with('/') || rest.starts_with('/')
            })
        }
}

/// `pointer`'s field in `json` set to `value`, where its parent is an object or an array.
fn put(json: &mut Value, pointer: &str, value: String) {
    let Some((parent, last)) = pointer.rsplit_once('/') else {
        return;
    };
    let name = last.replace("~1", "/").replace("~0", "~");
    match json.pointer_mut(parent) {
        Some(Value::Object(map)) => {
            map.insert(name, Value::String(value));
        }
        Some(Value::Array(items)) => {
            if let Some(item) = name.parse::<usize>().ok().and_then(|i| items.get_mut(i)) {
                *item = Value::String(value);
            }
        }
        _ => {}
    }
}

/// The text of `bytes` redacted.
fn redacted(login: &Login, bytes: &[u8]) -> String {
    String::from_utf8_lossy(&login.redact(bytes)).into_owned()
}

/// Serves one relay request on `client`, its head read (`rest` the bytes
/// after it); `what` and `target` name it in a refusal.
pub(crate) async fn serve(
    mut client: TcpStream,
    head: &str,
    rest: Vec<u8>,
    route: Route,
    (what, target): (&str, &str),
    ctx: &Ctx,
    relaying: &Relaying,
) {
    let refuse = Refuse { ctx, what, target };
    let relay = &relaying.relay;
    let id = &ctx.plugin;
    let (host, port) = (route.host.as_str(), route.port);
    let Some(rule) = relay.hosts.allows(host, port) else {
        let line = if port == 443 && !route.literal {
            host.to_string()
        } else {
            format!("{host}:{port}")
        };
        let why =
            format!("plugin {id}: add \"{line}\" to hosts under [sign_in] in taji-plugin.toml");
        return respond(&mut client, "403 Forbidden", &refuse.why(why)).await;
    };
    if barred(port) {
        let why =
            format!("plugin {id}: port {port} is Taji's own and never reachable from a plugin");
        return respond(&mut client, "403 Forbidden", &refuse.why(why)).await;
    }
    let Some(login) = (relay.login)() else {
        let why = format!("plugin {id} is not linked: link it in Taji, then try again");
        return respond(&mut client, "403 Forbidden", &refuse.why(why)).await;
    };
    let addrs = match rule {
        Rule::Literal(addr) => vec![*addr],
        _ => match proxy::lookup(ctx.resolve, &ctx.resolves, host, port).await {
            Ok(addrs) => addrs,
            Err(why) => return respond(&mut client, "403 Forbidden", &refuse.why(why)).await,
        },
    };
    let method = head.split(' ').next().unwrap_or_default();
    if route.ws {
        let to = (&route, addrs.as_slice());
        socket(client, head, rest, to, relaying, &login, &refuse).await;
    } else {
        send(
            client, head, rest, &route, method, relaying, &login, &refuse,
        )
        .await;
    }
}

#[allow(clippy::too_many_arguments, reason = "one request's parts")]
async fn send(
    mut client: TcpStream,
    head: &str,
    mut body: Vec<u8>,
    route: &Route,
    method: &str,
    relaying: &Relaying,
    login: &Login,
    refuse: &Refuse<'_>,
) {
    let relay = &relaying.relay;
    if header(head, "transfer-encoding").is_some() {
        let why = "the relay takes a body with content-length";
        return respond(&mut client, "411 Length Required", why).await;
    }
    let len = header(head, "content-length")
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(0);
    if len > BODY_MAX {
        let why = format!("a body of at most {} MiB", BODY_MAX >> 20);
        return respond(&mut client, "413 Content Too Large", &why).await;
    }
    let read = async {
        while body.len() < len {
            let mut chunk = vec![0u8; (len - body.len()).min(64 * 1024)];
            match client.read(&mut chunk).await {
                Ok(n @ 1..) => body.extend_from_slice(&chunk[..n]),
                _ => return false,
            }
        }
        true
    };
    match tokio::time::timeout(SEND_WAIT, read).await {
        Ok(true) => body.truncate(len),
        Ok(false) => return,
        Err(_) => {
            let why = format!("no whole body in {} s", SEND_WAIT.as_secs());
            return respond(&mut client, "408 Request Timeout", &why).await;
        }
    }
    let Ok(method) = Method::from_bytes(method.as_bytes()) else {
        return respond(&mut client, "400 Bad Request", "an HTTP method").await;
    };
    let Ok(url) = Url::parse(&route.url()) else {
        return respond(&mut client, "400 Bad Request", "a url").await;
    };
    let mut sent = match headers(forwarded(head)) {
        Ok(h) => h,
        Err(why) => return respond(&mut client, "400 Bad Request", &why).await,
    };
    sent.insert(
        reqwest::header::ACCEPT_ENCODING,
        HeaderValue::from_static("identity"),
    );
    let seal = (relay.seal.iter()).find(|(u, _)| under(&url, u, true));
    let writes = method == Method::GET
        || method == Method::POST && seal.is_some()
        || relay.posts.iter().any(|p| under(&url, p, false));
    if !writes && holds_marker(url.as_str(), &sent, &body) {
        let why = format!(
            "plugin {}: a secret in a {method} to {url}, which [sign_in] lets it send only to a seal url or under posts",
            refuse.ctx.plugin
        );
        return respond(&mut client, "403 Forbidden", &refuse.why(why)).await;
    }
    let head_only = method == Method::HEAD;
    let sending = relaying.sends.acquire().await.expect("never closed");
    let rb = (relaying.client)
        .request(method, url.clone())
        .headers(sent)
        .body(body);
    let asked = async {
        // Only a request the method rule admits passes the swap.
        let answer = if writes {
            login.send(rb).await
        } else {
            rb.send()
                .await
                .map_err(|e| SendError::Wire(e.without_url()))
        };
        let mut answer = match answer {
            Ok(a) => a,
            Err(SendError::Refused(why)) => return Err(("403 Forbidden", refuse.why(why))),
            Err(e) => return Err(("502 Bad Gateway", e.to_string())),
        };
        if let Some(enc) = answer.headers().get(reqwest::header::CONTENT_ENCODING)
            && enc != "identity"
        {
            let why = format!(
                "{} answered a body encoded `{}`, which Taji cannot redact",
                route.host,
                String::from_utf8_lossy(enc.as_bytes())
            );
            return Err(("502 Bad Gateway", why));
        }
        // Only a seal url's answer is read whole, to be sealed.
        let whole = match seal {
            Some(_) => {
                let mut got = Vec::new();
                while let Some(chunk) = answer
                    .chunk()
                    .await
                    .map_err(|e| ("502 Bad Gateway", e.to_string()))?
                {
                    if got.len() + chunk.len() > BODY_MAX {
                        let why =
                            format!("{} answered more than {} MiB", route.host, BODY_MAX >> 20);
                        return Err(("502 Bad Gateway", why));
                    }
                    got.extend_from_slice(&chunk);
                }
                Some(got)
            }
            None => None,
        };
        Ok((answer, whole))
    };
    let (answer, whole) = match tokio::time::timeout(SEND_WAIT, asked).await {
        Ok(Ok(a)) => a,
        Ok(Err((line, why))) => {
            return respond(&mut client, line, &redacted(login, why.as_bytes())).await;
        }
        Err(_) => {
            let why = format!("no answer in {} s", SEND_WAIT.as_secs());
            return respond(&mut client, "504 Gateway Timeout", &why).await;
        }
    };
    let status = answer.status();
    let mut out = format!(
        "HTTP/1.1 {} {}\r\n",
        status.as_u16(),
        status.canonical_reason().unwrap_or("")
    );
    for (k, v) in answer.headers() {
        if KERNELS.contains(&k.as_str())
            || *k == reqwest::header::CONTENT_ENCODING
            || k.as_str() == SEALED
        {
            continue;
        }
        let (k, v) = (
            redacted(login, k.as_str().as_bytes()),
            redacted(login, v.as_bytes()),
        );
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    if let Some(((_, pointers), body)) = seal.zip(whole) {
        let refreshed = relay.token.as_deref().is_some_and(|t| under(&url, t, true));
        if refreshed && matches!(status, StatusCode::BAD_REQUEST | StatusCode::UNAUTHORIZED) {
            let why = format!(
                "{} refused to refresh the sign-in (HTTP {}): sign in again",
                route.host,
                status.as_u16()
            );
            (relay.refused)(login.id(), why);
        }
        let Some((body, sealed)) = sealed(login, status, body, pointers).await else {
            return respond(&mut client, "502 Bad Gateway", "").await;
        };
        let body = login.redact(&body);
        if let Some(sealed) = sealed {
            out.push_str(&format!("{SEALED}: {sealed}\r\n"));
        }
        out.push_str(&format!(
            "content-length: {}\r\nconnection: close\r\n\r\n",
            body.len()
        ));
        if client.write_all(out.as_bytes()).await.is_ok() {
            let _ = client.write_all(&body).await;
        }
        return;
    }
    if head_only || matches!(status, StatusCode::NO_CONTENT | StatusCode::NOT_MODIFIED) {
        out.push_str("content-length: 0\r\nconnection: close\r\n\r\n");
        let _ = client.write_all(out.as_bytes()).await;
        return;
    }
    out.push_str("transfer-encoding: chunked\r\nconnection: close\r\n\r\n");
    if client.write_all(out.as_bytes()).await.is_err() {
        return;
    }
    // The cap is on answers awaited, not on answers arriving.
    drop(sending);
    parts(&mut client, answer, login, STREAM_MAX, STREAM_IDLE).await;
}

/// One HTTP chunk of `data`.
fn chunk(data: &[u8]) -> Vec<u8> {
    let mut out = format!("{:x}\r\n", data.len()).into_bytes();
    out.extend_from_slice(data);
    out.extend_from_slice(b"\r\n");
    out
}

/// The vendor's body as it arrives, each part redacted into one chunk, then
/// the last chunk; a vendor error closes the plugin's connection without it,
/// and the plugin's close, or any byte from it, drops the vendor's answer.
async fn parts(
    client: &mut TcpStream,
    mut answer: reqwest::Response,
    login: &Login,
    max: usize,
    idle: Duration,
) {
    let mut carry = Vec::new();
    let mut sent = 0;
    let mut byte = [0u8; 1];
    loop {
        let part = tokio::select! {
            part = tokio::time::timeout(idle, answer.chunk()) => match part {
                Ok(part) => part,
                Err(_) => return,
            },
            _ = client.read(&mut byte) => return,
        };
        let out = match part {
            Ok(Some(part)) => {
                sent += part.len();
                if sent > max {
                    return;
                }
                login.redact_part(&mut carry, &part)
            }
            Ok(None) => {
                let last = login.redact(&carry);
                let mut end = if last.is_empty() {
                    Vec::new()
                } else {
                    chunk(&last)
                };
                end.extend_from_slice(b"0\r\n\r\n");
                let _ = client.write_all(&end).await;
                return;
            }
            Err(_) => return,
        };
        if !out.is_empty() && client.write_all(&chunk(&out)).await.is_err() {
            return;
        }
    }
}

/// A seal url's answer: `body` sealed into `login`, each field moved in put
/// back as its marker, and the `taji-sealed` header's value; `None` when it
/// is not JSON.
async fn sealed(
    login: &Login,
    status: StatusCode,
    body: Vec<u8>,
    pointers: &[String],
) -> Option<(Vec<u8>, Option<String>)> {
    let answer = http::Response::builder()
        .status(status)
        .body(body)
        .expect("a status and a body are a response");
    let pointers: Vec<&str> = pointers.iter().map(String::as_str).collect();
    let mut sealed = login
        .seal(reqwest::Response::from(answer), &pointers)
        .await
        .ok()?;
    if sealed.body.is_null() {
        return None;
    }
    let mut changed = Vec::new();
    for (name, moved) in &sealed.fields {
        let named = |p: &&&str| {
            p.rsplit('/')
                .next()
                .is_some_and(|last| last.replace("~1", "/").replace("~0", "~") == *name)
        };
        if let Some(pointer) = pointers.iter().find(named) {
            put(&mut sealed.body, pointer, login.secret(name).to_string());
        }
        changed.push(format!(
            "{name}={}",
            if *moved { "changed" } else { "same" }
        ));
    }
    let header = (!changed.is_empty()).then(|| changed.join(","));
    Some((serde_json::to_vec(&sealed.body).ok()?, header))
}

fn close(code: CloseCode, reason: &str) -> Message {
    let mut end = reason.len().min(123);
    while !reason.is_char_boundary(end) {
        end -= 1;
    }
    Message::Close(Some(CloseFrame {
        code,
        reason: reason[..end].to_string().into(),
    }))
}

/// The vendor's socket, on `addrs`, the addresses `route`'s host was checked
/// on: nothing resolves it again.
async fn dial(
    ctx: &Ctx,
    route: &Route,
    addrs: &[SocketAddr],
    login: &Login,
    req: http::Request<()>,
    config: WebSocketConfig,
) -> Result<Socket, SendError> {
    let named = !route.literal;
    let stream = match ctx.dial(&route.host, route.port, addrs, named).await {
        Ok(stream) => stream,
        Err((true, why)) => return Err(SendError::Refused(why)),
        Err((false, why)) => {
            let unreached = std::io::Error::other(why);
            return Err(SendError::Socket(tungstenite::Error::Io(unreached)));
        }
    };
    login.dial_on(req, stream, None, Some(config)).await
}

async fn socket(
    mut client: TcpStream,
    head: &str,
    rest: Vec<u8>,
    (route, addrs): (&Route, &[SocketAddr]),
    relaying: &Relaying,
    login: &Login,
    refuse: &Refuse<'_>,
) {
    let key = header(head, "sec-websocket-key");
    let upgrade = header(head, "upgrade").is_some_and(|u| u.eq_ignore_ascii_case("websocket"));
    let (Some(key), true, true) = (key, upgrade, head.starts_with("GET ")) else {
        let why = "/ws/ is a websocket upgrade: GET with Upgrade: websocket and Sec-WebSocket-Key";
        return respond(&mut client, "400 Bad Request", why).await;
    };
    // Login::dial does not say which subprotocol the vendor chose, so only one may be offered.
    let protocol = header(head, "sec-websocket-protocol");
    if protocol.as_ref().is_some_and(|p| p.contains(',')) {
        let why = "the relay takes one Sec-WebSocket-Protocol";
        return respond(&mut client, "400 Bad Request", why).await;
    }
    let Ok(_open) = relaying.sockets.clone().try_acquire_owned() else {
        let why = refuse.why(format!(
            "plugin {}: {SOCKETS} websockets are open, the most a plugin has",
            refuse.ctx.plugin
        ));
        return respond(&mut client, "503 Service Unavailable", &why).await;
    };
    let mut req = match route.url().into_client_request() {
        Ok(r) => r,
        Err(e) => return respond(&mut client, "400 Bad Request", &e.to_string()).await,
    };
    match headers(forwarded(head)) {
        Ok(h) => req.headers_mut().extend(h),
        Err(why) => return respond(&mut client, "400 Bad Request", &why).await,
    }
    if !relaying.relay.streams && holds_marker(&route.url(), req.headers(), &[]) {
        let why = format!(
            "plugin {}: a secret in the upgrade to {}; this plugin's relay opens no websocket holding a secret: send it in a GET",
            refuse.ctx.plugin,
            route.url()
        );
        return respond(&mut client, "403 Forbidden", &refuse.why(why)).await;
    }
    let config = WebSocketConfig::default()
        .max_message_size(Some(MESSAGE_MAX))
        .max_frame_size(Some(MESSAGE_MAX));
    let dialled = dial(refuse.ctx, route, addrs, login, req, config);
    let mut vendor = match tokio::time::timeout(HANDSHAKE_WAIT, dialled).await {
        Ok(Ok(s)) => s,
        Ok(Err(SendError::Refused(why))) => {
            return respond(&mut client, "403 Forbidden", &refuse.why(why)).await;
        }
        Ok(Err(SendError::Socket(tungstenite::Error::Http(answer)))) => {
            let status = answer.status();
            let said = answer.body().as_deref().map(|b| redacted(login, b));
            let line = format!(
                "{} {}",
                status.as_u16(),
                status.canonical_reason().unwrap_or("")
            );
            return respond(&mut client, &line, &said.unwrap_or_default()).await;
        }
        Ok(Err(e)) => {
            let why = redacted(login, e.to_string().as_bytes());
            return respond(&mut client, "502 Bad Gateway", &why).await;
        }
        Err(_) => {
            let why = format!(
                "{}: no handshake in {} s",
                route.host,
                HANDSHAKE_WAIT.as_secs()
            );
            return respond(&mut client, "504 Gateway Timeout", &why).await;
        }
    };
    let protocol = protocol
        .map(|p| format!("Sec-WebSocket-Protocol: {p}\r\n"))
        .unwrap_or_default();
    let switched = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n{protocol}\r\n",
        derive_accept_key(key.as_bytes())
    );
    if client.write_all(switched.as_bytes()).await.is_err() {
        return;
    }
    let mut plugin =
        WebSocketStream::from_partially_read(client, rest, Role::Server, Some(config)).await;
    let held = (!relaying.relay.streams).then(|| {
        format!(
            "plugin {}: a secret in a websocket message, which this plugin's relay never sends: send it in a GET",
            refuse.ctx.plugin
        )
    });
    let ping = relaying.relay.ping;
    pump(&mut plugin, &mut vendor, login, refuse, (ping, held)).await;
}

/// `exchange` until a leg closes or the vendor is silent for three `ping`s: a
/// half-open vendor socket answers no ping, and a send to it may block.
async fn pump(
    plugin: &mut WebSocketStream<TcpStream>,
    vendor: &mut Socket,
    login: &Login,
    refuse: &Refuse<'_>,
    (ping, held): (Duration, Option<String>),
) {
    let cut = 3 * ping;
    let heard = Mutex::new(Instant::now());
    let at = || *heard.lock().expect("a clock cannot poison") + cut;
    let silent = async {
        while at() > Instant::now() {
            tokio::time::sleep_until(at()).await;
        }
    };
    tokio::select! {
        () = exchange(plugin, vendor, login, refuse, &heard, (ping, held.as_deref())) => {}
        () = silent => {
            let why = format!("the vendor sent nothing for {} s", cut.as_secs_f64());
            let gone = close(CloseCode::Away, &why);
            let _ = tokio::time::timeout(CLOSE_WAIT, plugin.send(gone.clone())).await;
            let _ = tokio::time::timeout(CLOSE_WAIT, vendor.ws().send(gone)).await;
        }
    }
}

/// Messages both ways until either side closes: the plugin's holding a marker
/// through `Socket::authenticate`, or refused with `held` when it is some,
/// the vendor's redacted. Pings the vendor, and notes in `heard` each frame it
/// sends.
async fn exchange(
    plugin: &mut WebSocketStream<TcpStream>,
    vendor: &mut Socket,
    login: &Login,
    refuse: &Refuse<'_>,
    heard: &Mutex<Instant>,
    (every, held): (Duration, Option<&str>),
) {
    let mut ping = tokio::time::interval_at(Instant::now() + every, every);
    ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = ping.tick() => {
                if vendor.ws().send(Message::Ping(Default::default())).await.is_err() {
                    let _ = plugin.send(close(CloseCode::Away, "the vendor closed")).await;
                    return;
                }
            }
            m = plugin.next() => {
                let sent = match m {
                    Some(Ok(Message::Text(t))) if marked(t.as_bytes()) => match held {
                        Some(why) => Err(SendError::Refused(why.to_owned())),
                        None => {
                            let text = t.as_str().to_owned();
                            let frame = if serde_json::from_str::<Value>(&text).is_ok() {
                                Frame::Json(text)
                            } else {
                                Frame::Text(text)
                            };
                            vendor.authenticate(frame).await
                        }
                    },
                    Some(Ok(Message::Binary(b))) if marked(&b) => match held {
                        Some(why) => Err(SendError::Refused(why.to_owned())),
                        None => vendor.authenticate(Frame::Msgpack(b.to_vec())).await,
                    },
                    Some(Ok(m @ (Message::Text(_) | Message::Binary(_)))) => {
                        vendor.ws().send(m).await.map_err(SendError::Socket)
                    }
                    Some(Ok(Message::Close(f))) => {
                        let _ = vendor.ws().send(Message::Close(f)).await;
                        return;
                    }
                    Some(Ok(_)) => continue,
                    _ => {
                        let _ = vendor.ws().close(None).await;
                        return;
                    }
                };
                match sent {
                    Ok(()) => {}
                    Err(SendError::Refused(why)) => {
                        let why = refuse.why(why);
                        let _ = plugin.send(close(CloseCode::Policy, &why)).await;
                        let _ = vendor.ws().close(None).await;
                        return;
                    }
                    Err(_) => {
                        let _ = plugin.send(close(CloseCode::Away, "the vendor closed")).await;
                        return;
                    }
                }
            }
            m = vendor.ws().next() => {
                if matches!(m, Some(Ok(_))) {
                    *heard.lock().expect("a clock cannot poison") = Instant::now();
                }
                let out = match m {
                    Some(Ok(Message::Text(t))) => Message::text(redacted(login, t.as_bytes())),
                    Some(Ok(Message::Binary(b))) => Message::binary(login.redact(&b)),
                    Some(Err(tungstenite::Error::Capacity(CapacityError::MessageTooLong { size, .. }))) => {
                        let why = format!(
                            "the vendor sent a message of {size} bytes, over the {} MiB cap",
                            MESSAGE_MAX >> 20
                        );
                        let _ = plugin.send(close(CloseCode::Size, &why)).await;
                        let _ = vendor.ws().close(None).await;
                        return;
                    }
                    Some(Ok(Message::Close(f))) => {
                        let f = f.map(|f| CloseFrame {
                            code: f.code,
                            reason: redacted(login, f.reason.as_bytes()).into(),
                        });
                        let _ = plugin.send(Message::Close(f)).await;
                        return;
                    }
                    Some(Ok(_)) => continue,
                    _ => {
                        let _ = plugin.send(close(CloseCode::Away, "the vendor closed")).await;
                        return;
                    }
                };
                if plugin.send(out).await.is_err() {
                    let _ = vendor.ws().close(None).await;
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use taji_brokerage::egress::harness::fixed;
    use wiremock::matchers::any;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::supervise::Log;

    /// A name answered with this machine's loopback.
    fn loopback(_: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
        Ok(vec![SocketAddr::from(([127, 0, 0, 1], port))])
    }

    /// The plugin's end of `parts` over a vendor that answers `chunks` of 1 KiB
    /// with `gap` between them, then stays open: what the plugin read, and
    /// whether `parts` returned within 5 s.
    async fn streamed(chunks: usize, gap: Duration, max: usize, idle: Duration) -> (usize, bool) {
        let vendor = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", vendor.local_addr().unwrap());
        tokio::spawn(async move {
            let (mut s, _) = vendor.accept().await.unwrap();
            let mut req = [0u8; 1024];
            let _ = s.read(&mut req).await;
            let _ = s
                .write_all(b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n")
                .await;
            for _ in 0..chunks {
                if s.write_all(&chunk(&[b'a'; 1024])).await.is_err() {
                    return;
                }
                tokio::time::sleep(gap).await;
            }
            tokio::time::sleep(Duration::from_secs(30)).await;
        });
        let answer = reqwest::get(url).await.unwrap();
        let near = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut client = TcpStream::connect(near.local_addr().unwrap())
            .await
            .unwrap();
        let (mut plugin, _) = near.accept().await.unwrap();
        let (_, login) = fixed("p", &["key"], &[("key", "made-up-key")]);
        let done = tokio::time::timeout(
            Duration::from_secs(5),
            parts(&mut client, answer, &login, max, idle),
        )
        .await
        .is_ok();
        drop(client);
        let mut got = Vec::new();
        let _ = plugin.read_to_end(&mut got).await;
        (got.len(), done)
    }

    #[tokio::test]
    async fn a_streamed_answer_past_the_byte_cap_is_cut_without_its_last_chunk() {
        let (got, done) = streamed(64, Duration::ZERO, 8 << 10, Duration::from_secs(5)).await;
        assert!(done);
        assert!(got < 20 << 10, "{got} bytes relayed");
        assert!(got > 0);
    }

    #[tokio::test]
    async fn a_stalled_streamed_answer_is_cut_after_the_idle_wait() {
        let (got, done) = streamed(2, Duration::ZERO, 1 << 20, Duration::from_millis(200)).await;
        assert!(done, "a stalled answer held the relay");
        assert!(got > 2 << 10);
    }

    #[tokio::test]
    async fn a_slow_answer_inside_both_caps_is_relayed_whole() {
        let (got, done) = streamed(
            3,
            Duration::from_millis(50),
            1 << 20,
            Duration::from_millis(500),
        )
        .await;
        assert!(done && got >= 3 << 10);
    }

    #[test]
    fn a_posts_prefix_matches_whole_path_segments_only() {
        let url = |p: &str| Url::parse(&format!("https://api.vendor.example{p}")).unwrap();
        for ok in [
            "/v1/orders",
            "/v1/orders/",
            "/v1/orders/42",
            "/v1/orders?x=1",
        ] {
            assert!(
                under(&url(ok), "https://api.vendor.example/v1/orders", false),
                "{ok}"
            );
        }
        for refused in ["/v1/orders-x", "/v1/ordersx/1", "/v1", "/v1/order"] {
            assert!(
                !under(&url(refused), "https://api.vendor.example/v1/orders", false),
                "{refused}"
            );
        }
        assert!(!under(
            &url("/v1/orders"),
            "https://api.vendor.example/v1/orders/",
            false
        ));
        assert!(under(
            &url("/v1/orders/9"),
            "https://api.vendor.example/v1/orders/",
            false
        ));
        assert!(under(
            &url("/anything"),
            "https://api.vendor.example",
            false
        ));
    }

    const OWN: &str = "\"feed.example.invalid\" resolved to 127.0.0.1, this machine's own address";

    /// `.invalid` never resolves, so the listener's accept is the dial's own,
    /// and a name that lands on this machine is refused once it connects.
    #[test]
    fn a_socket_is_dialled_on_the_addresses_its_name_was_checked_on() {
        let home = tempfile::tempdir().unwrap();
        let ctx = proxy::tests::ctx(home.path(), &[], proxy::tests::asked);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let route = Route {
                ws: true,
                host: "feed.example.invalid".into(),
                port: addr.port(),
                literal: false,
                path: "/s".into(),
            };
            let (_, login) = fixed("p", &["key"], &[("key", "made-up-key")]);
            let req = route.url().into_client_request().unwrap();
            let config = WebSocketConfig::default();
            let (addrs, accept) = (
                [addr],
                tokio::time::timeout(Duration::from_secs(5), listener.accept()),
            );
            let (dialled, accepted) =
                tokio::join!(dial(&ctx, &route, &addrs, &login, req, config), accept);
            assert!(
                accepted.is_ok_and(|a| a.is_ok()),
                "the listener accepts: {:?}",
                dialled.as_ref().err()
            );
            match dialled {
                Err(SendError::Refused(why)) => assert_eq!(
                    why,
                    "plugin p: \"feed.example.invalid\" reached 127.0.0.1, this machine's own address: declare \"ip:port\" to reach a listener here"
                ),
                other => panic!("not refused: {:?}", other.err()),
            }
        });
    }

    async fn ask(proxy: SocketAddr, target: &str) -> String {
        let mut s = TcpStream::connect(proxy).await.unwrap();
        let ask = format!("GET {target} HTTP/1.1\r\nHost: relay\r\n\r\n");
        s.write_all(ask.as_bytes()).await.unwrap();
        let mut answer = String::new();
        s.read_to_string(&mut answer).await.unwrap();
        answer
    }

    /// A name that resolves to this machine is refused before anything is
    /// sent, as the tunnel refuses it, while a declared literal reaches the
    /// same listener.
    #[test]
    fn a_name_that_resolves_to_this_machine_is_refused_and_its_literal_is_not() {
        let home = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let server = MockServer::start().await;
            Mock::given(any())
                .respond_with(ResponseTemplate::new(200))
                .mount(&server)
                .await;
            let port = server.address().port();
            let (name, literal) = (
                format!("feed.example.invalid:{port}"),
                format!("127.0.0.1:{port}"),
            );
            let (_, login) = fixed("p", &["key"], &[("key", "made-up-key")]);
            let relay = Arc::new(Relay {
                login: Arc::new(move || Some(login.clone())),
                hosts: Hosts::parse(&[name.clone(), literal.clone()]).unwrap(),
                seal: Vec::new(),
                posts: Vec::new(),
                token: None,
                refused: Arc::new(|_, _| {}),
                ping: PING,
                streams: true,
            });
            let log = Arc::new(Log::new(home.path().join("log")));
            let proxy = proxy::bind(
                "p".into(),
                Hosts::default(),
                Some(relay.clone()),
                log,
                loopback,
            )
            .await
            .unwrap();
            for target in [format!("/http/{name}/v1/q"), format!("/ws/{name}/s")] {
                let answer = ask(proxy.addr, &target).await;
                assert!(answer.starts_with("HTTP/1.1 403"), "{target}: {answer}");
                assert!(answer.contains(OWN), "{answer}");
            }
            assert_eq!(proxy.denied(), 2);
            assert!(
                server.received_requests().await.unwrap().is_empty(),
                "nothing was sent"
            );
            // The client `/http/` sends on vets again, so a name that rebinds
            // between the two answers is refused at the connect.
            let relaying = Relaying::new(relay, loopback, Arc::new(Semaphore::new(1))).unwrap();
            let sent = relaying.client.get(format!("https://{name}/")).send().await;
            let e = sent.map(|_| ()).unwrap_err();
            let mut chain = Vec::new();
            let mut at: Option<&dyn std::error::Error> = Some(&e);
            while let Some(err) = at {
                chain.push(err.to_string());
                at = err.source();
            }
            assert!(chain.iter().any(|c| c.contains(OWN)), "{chain:?}");
            assert!(
                server.received_requests().await.unwrap().is_empty(),
                "nothing was sent"
            );
            let answer = ask(proxy.addr, &format!("/http/{literal}/v1/q")).await;
            assert!(
                answer.starts_with("HTTP/1.1 200"),
                "the declared literal: {answer}"
            );
            assert_eq!(server.received_requests().await.unwrap().len(), 1);
        });
    }
}
