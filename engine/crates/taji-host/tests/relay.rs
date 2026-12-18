//! A process's relay against loopback vendors, no sandbox and no manifest:
//! the `Login` is admitted here, and this test binary is also the process
//! (`child`), answering each call with the relay and proxy variables it was
//! started with; each test then speaks to the relay itself, as a hostile
//! process would.

use std::io::BufRead;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use taji_brokerage::egress::harness::{Sent, Upstream, fixed};
use taji_brokerage::egress::{Login, LoginId};
use taji_host::relay::{PING, Relay};
use taji_host::{Backend, Process, Spec};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{self, Message};
use wiremock::matchers::{any, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

mod common;

/// Made-up stand-ins: none is a credential anywhere.
const KEY: &str = "made-up-relay-key-7f3a";
const CLIENT: &str = "made-up-client-id-41c2";
const REFRESH: &str = "made-up-refresh-one-9d0e";
const ACCESS: &str = "made-up-access-5b17";
use taji_types::testing::HANG;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|a| a == "child") {
        child();
    }
    let tests: &[(&str, fn())] = &[
        (
            "a_marker_in_a_query_a_header_and_a_body_reaches_the_vendor_as_its_value",
            a_marker_in_a_query_a_header_and_a_body_reaches_the_vendor_as_its_value,
        ),
        (
            "a_marker_in_a_json_and_a_text_message_is_swapped",
            a_marker_in_a_json_and_a_text_message_is_swapped,
        ),
        (
            "a_marker_in_a_socket_query_is_swapped",
            a_marker_in_a_socket_query_is_swapped,
        ),
        (
            "an_echoed_value_reaches_the_plugin_as_its_marker",
            an_echoed_value_reaches_the_plugin_as_its_marker,
        ),
        (
            "a_marker_toward_an_undeclared_host_sends_nothing",
            a_marker_toward_an_undeclared_host_sends_nothing,
        ),
        (
            "a_marker_in_a_post_off_the_rule_sends_nothing",
            a_marker_in_a_post_off_the_rule_sends_nothing,
        ),
        (
            "without_streams_an_upgrade_holding_a_marker_sends_nothing",
            without_streams_an_upgrade_holding_a_marker_sends_nothing,
        ),
        (
            "without_streams_a_message_holding_a_marker_sends_nothing",
            without_streams_a_message_holding_a_marker_sends_nothing,
        ),
        ("no_login_is_not_linked", no_login_is_not_linked),
        (
            "an_answer_reaches_the_plugin_as_it_arrives",
            an_answer_reaches_the_plugin_as_it_arrives,
        ),
        (
            "a_value_split_across_two_parts_reaches_the_plugin_as_its_marker",
            a_value_split_across_two_parts_reaches_the_plugin_as_its_marker,
        ),
        (
            "a_head_and_a_204_carry_no_body",
            a_head_and_a_204_carry_no_body,
        ),
        (
            "a_ninth_socket_and_a_body_over_8_mib_are_refused",
            a_ninth_socket_and_a_body_over_8_mib_are_refused,
        ),
        (
            "a_vendor_message_over_1_mib_is_refused_at_its_header",
            a_vendor_message_over_1_mib_is_refused_at_its_header,
        ),
        (
            "a_vendor_that_goes_silent_is_cut_and_one_that_answers_pings_is_not",
            a_vendor_that_goes_silent_is_cut_and_one_that_answers_pings_is_not,
        ),
        (
            "a_seal_answer_carries_markers_and_the_sealed_header",
            a_seal_answer_carries_markers_and_the_sealed_header,
        ),
        (
            "a_refused_refresh_calls_refused_once",
            a_refused_refresh_calls_refused_once,
        ),
        (
            "a_marker_through_a_tunnel_arrives_as_its_text",
            a_marker_through_a_tunnel_arrives_as_its_text,
        ),
        (
            "a_connect_to_the_listener_itself_reaches_the_relay",
            a_connect_to_the_listener_itself_reaches_the_relay,
        ),
        (
            "the_listener_named_as_a_sandbox_names_it_reaches_the_relay",
            the_listener_named_as_a_sandbox_names_it_reaches_the_relay,
        ),
        (
            "without_a_relay_the_routes_stay_https_only",
            without_a_relay_the_routes_stay_https_only,
        ),
    ];
    common::run(tests);
}

fn child() -> ! {
    let id = std::env::var("TAJI_PLUGIN").unwrap_or_default();
    println!("{}", json!({ "hello": "taji-plugin/1", "id": id }));
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let msg: Value = serde_json::from_str(&line).unwrap_or_default();
        if msg.get("verb").is_some() {
            let var = |v: &str| json!(std::env::var(v).ok());
            let ok = json!({ "relay": var("TAJI_RELAY"), "proxy": var("HTTPS_PROXY") });
            println!("{}", json!({ "id": msg["id"], "ok": ok }));
        }
    }
    std::process::exit(0)
}

fn block_on(test: impl Future<Output = ()>) {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(test);
}

type Refusals = Arc<Mutex<Vec<(LoginId, String)>>>;

/// What a test's `[sign_in]` would say, with the login it holds.
#[derive(Default)]
struct Decl {
    login: Option<Login>,
    hosts: Vec<String>,
    seal: Vec<(String, Vec<String>)>,
    posts: Vec<String>,
    token: Option<String>,
    /// The kernel's `PING` when unset.
    ping: Option<Duration>,
    /// `true` when unset.
    streams: Option<bool>,
}

fn relay(decl: Decl, refused: &Refusals) -> Arc<Relay> {
    let Decl {
        login,
        hosts,
        seal,
        posts,
        token,
        ping,
        streams,
    } = decl;
    let refused = refused.clone();
    Arc::new(Relay {
        login: Arc::new(move || login.clone()),
        hosts: taji_host::proxy::Hosts::parse(&hosts).unwrap(),
        seal,
        posts,
        token,
        refused: Arc::new(move |id: &LoginId, why: String| {
            refused.lock().unwrap().push((id.clone(), why));
        }),
        ping: ping.unwrap_or(PING),
        streams: streams.unwrap_or(true),
    })
}

/// The process started unconfined with `relay` and tunnels to `hosts`: the
/// listener's address, which `HTTPS_PROXY` names, `TAJI_RELAY` set with a relay.
async fn started(
    state: &Path,
    relay: Option<Arc<Relay>>,
    hosts: &[String],
) -> (Process, SocketAddr) {
    let exe = std::env::current_exe().unwrap();
    let relayed = relay.is_some();
    let spec = Spec {
        id: "relay".into(),
        argv: vec![exe.to_string_lossy().into_owned(), "child".into()],
        code: common::real(exe.parent().unwrap()),
        home: state.join("plugins/relay"),
        state: state.to_path_buf(),
        call_timeout: HANG,
        hosts: hosts.to_vec(),
        installed: false,
        relay,
        read: Vec::new(),
        env: Vec::new(),
        python: None,
        bun: None,
        ceiling: None,
        resolve: taji_host::proxy::system,
    };
    let p = Process::new(spec, &Ok(Backend::Unsandboxed));
    let verb = json!({ "route": "relay/where", "bindings": {}, "args": {} });
    let ok = p.call("verb", verb).await.unwrap();
    let url = ok["proxy"].as_str().unwrap();
    if relayed {
        assert_eq!(ok["relay"], "1", "{ok}");
    } else {
        assert_eq!(ok["relay"], Value::Null, "{ok}");
    }
    (p, url.strip_prefix("http://").unwrap().parse().unwrap())
}

fn log(state: &Path) -> String {
    std::fs::read_to_string(state.join("plugins/relay/log")).unwrap_or_default()
}

fn literal(port: u16) -> String {
    format!("127.0.0.1:{port}")
}

fn port(server: &MockServer) -> u16 {
    server.address().port()
}

/// A vendor answering every request `status` with `body` and an `x-echo` header.
async fn vendor(status: u16, body: &str, echo: &str) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(
            ResponseTemplate::new(status)
                .insert_header("x-echo", echo)
                .set_body_string(body),
        )
        .mount(&server)
        .await;
    server
}

struct Answer {
    status: u16,
    head: String,
    body: Vec<u8>,
}

impl Answer {
    fn header(&self, name: &str) -> Option<&str> {
        self.head.lines().skip(1).find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim().eq_ignore_ascii_case(name).then(|| v.trim())
        })
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    /// The whole answer, as the process read it.
    fn all(&self) -> String {
        format!("{}\r\n\r\n{}", self.head, self.text())
    }
}

/// A connection to `relay` after `CONNECT <target>`, and the answer's head.
async fn connect(relay: SocketAddr, target: &str) -> (TcpStream, String) {
    let mut s = TcpStream::connect(relay).await.unwrap();
    s.write_all(format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n").as_bytes())
        .await
        .unwrap();
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") && matches!(s.read(&mut byte).await, Ok(1)) {
        head.push(byte[0]);
    }
    (s, String::from_utf8_lossy(&head).into_owned())
}

/// A chunked body's data, as far as `bytes` hold whole chunks.
fn unchunk(mut bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(end) = bytes.windows(2).position(|w| w == b"\r\n") {
        let size = String::from_utf8_lossy(&bytes[..end]);
        let Ok(size) = usize::from_str_radix(size.trim(), 16) else {
            break;
        };
        let data = &bytes[end + 2..];
        if size == 0 || data.len() < size + 2 {
            break;
        }
        out.extend_from_slice(&data[..size]);
        bytes = &data[size + 2..];
    }
    out
}

/// The relay's whole answer to `request`, a chunked body decoded.
async fn ask(relay: SocketAddr, request: &[u8]) -> Answer {
    ask_on(TcpStream::connect(relay).await.unwrap(), request).await
}

/// [`ask`] on a connection already open.
async fn ask_on(mut s: TcpStream, request: &[u8]) -> Answer {
    let asked = async {
        s.write_all(request).await.unwrap();
        let mut got = Vec::new();
        let _ = s.read_to_end(&mut got).await;
        got
    };
    let got = tokio::time::timeout(HANG, asked)
        .await
        .expect("the relay answered in time");
    let end = got
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("a head");
    let head = String::from_utf8_lossy(&got[..end]).into_owned();
    let status = head.split(' ').nth(1).unwrap().parse().unwrap();
    let mut answer = Answer {
        status,
        head,
        body: got[end + 4..].to_vec(),
    };
    if answer.header("transfer-encoding") == Some("chunked") {
        answer.body = unchunk(&answer.body);
    }
    answer
}

/// The decoded body `s` has answered once it holds `want`; `got` keeps every byte read.
async fn until(s: &mut TcpStream, got: &mut Vec<u8>, want: &str) -> Vec<u8> {
    let read = async {
        loop {
            if let Some(end) = got.windows(4).position(|w| w == b"\r\n\r\n") {
                let body = unchunk(&got[end + 4..]);
                if holds(&body, want) {
                    return body;
                }
            }
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).await.unwrap();
            assert!(
                n > 0,
                "closed before {want:?}: {}",
                String::from_utf8_lossy(got)
            );
            got.extend_from_slice(&buf[..n]);
        }
    };
    tokio::time::timeout(HANG, read)
        .await
        .unwrap_or_else(|_| panic!("{want:?} in time: {}", String::from_utf8_lossy(got)))
}

/// A loopback vendor whose answers never end: `/lines` writes `one`, then
/// `two` once `more` is set; `/split` writes `KEY` in two parts, the second
/// once `more` is set;
/// `/quick` answers `ok` whole. `closed` counts the never-ending answers
/// whose connection the relay closed.
struct Endless {
    port: u16,
    more: watch::Sender<bool>,
    closed: watch::Receiver<usize>,
}

impl Endless {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (more, said) = watch::channel(false);
        let (counted, closed) = watch::channel(0);
        let counted = Arc::new(counted);
        tokio::spawn(async move {
            while let Ok((s, _)) = listener.accept().await {
                tokio::spawn(endless(s, said.clone(), counted.clone()));
            }
        });
        Self { port, more, closed }
    }
}

fn chunk(data: &[u8]) -> Vec<u8> {
    let mut c = format!("{:x}\r\n", data.len()).into_bytes();
    c.extend_from_slice(data);
    c.extend_from_slice(b"\r\n");
    c
}

async fn endless(
    mut s: TcpStream,
    mut more: watch::Receiver<bool>,
    closed: Arc<watch::Sender<usize>>,
) {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if !matches!(s.read(&mut byte).await, Ok(1)) {
            return;
        }
        head.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    let path = head.split(' ').nth(1).unwrap_or_default();
    if path == "/quick" {
        let _ = s
            .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok")
            .await;
        return;
    }
    let mut parts = vec![b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n".to_vec()];
    if path == "/split" {
        parts.push(chunk(format!("{{\"hello\":\"{}", &KEY[..9]).as_bytes()));
    } else {
        parts.push(chunk(b"one\n"));
    }
    for part in parts {
        if s.write_all(&part).await.is_err() {
            return;
        }
    }
    let _ = more.wait_for(|m| *m).await;
    let rest = if path == "/split" {
        chunk(format!("{}\"}}\n", &KEY[9..]).as_bytes())
    } else {
        chunk(b"two\n")
    };
    if s.write_all(&rest).await.is_err() {
        return;
    }
    let mut sink = [0u8; 64];
    while matches!(s.read(&mut sink).await, Ok(1..)) {}
    closed.send_modify(|n| *n += 1);
}

/// `GET <target>` on a connection of its own, left open.
async fn open(relay: SocketAddr, target: &str) -> TcpStream {
    let mut s = TcpStream::connect(relay).await.unwrap();
    s.write_all(&request("GET", target, &[], "")).await.unwrap();
    s
}

/// `method` to `target` with `headers` and `body`.
fn request(method: &str, target: &str, headers: &[(&str, &str)], body: &str) -> Vec<u8> {
    let mut r = format!("{method} {target} HTTP/1.1\r\nHost: relay\r\n");
    for (k, v) in headers {
        r.push_str(&format!("{k}: {v}\r\n"));
    }
    r.push_str(&format!("Content-Length: {}\r\n\r\n{body}", body.len()));
    r.into_bytes()
}

async fn ws(
    relay: SocketAddr,
    target: &str,
) -> Result<WebSocketStream<TcpStream>, tungstenite::Error> {
    let tcp = TcpStream::connect(relay).await.unwrap();
    let mut req = format!("ws://{relay}{target}")
        .into_client_request()
        .unwrap();
    req.headers_mut().insert(
        "sec-websocket-extensions",
        "permessage-deflate; client_max_window_bits"
            .parse()
            .unwrap(),
    );
    tokio_tungstenite::client_async(req, tcp)
        .await
        .map(|(ws, _)| ws)
}

async fn next(ws: &mut WebSocketStream<TcpStream>) -> Message {
    tokio::time::timeout(HANG, ws.next())
        .await
        .expect("a message in time")
        .expect("open")
        .expect("a message")
}

/// The frames `upstream` heard, once `n` have arrived.
async fn frames(upstream: &Upstream, n: usize) -> Vec<Vec<u8>> {
    let heard = async {
        loop {
            let frames: Vec<Vec<u8>> = (upstream.sent().await.into_iter())
                .filter_map(|s| match s {
                    Sent::Frame { payload, .. } => Some(payload),
                    _ => None,
                })
                .collect();
            if frames.len() >= n {
                return frames;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(HANG, heard)
        .await
        .expect("the frames arrived in time")
}

fn holds(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|w| w == needle.as_bytes())
}

fn keyed() -> Login {
    fixed("relay", &["key"], &[("key", KEY)]).1
}

fn a_marker_in_a_query_a_header_and_a_body_reaches_the_vendor_as_its_value() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let server = vendor(200, "{}", "none").await;
        let at = literal(port(&server));
        let login = keyed();
        let marker = login.secret("key").to_string();
        let decl = Decl {
            login: Some(login),
            hosts: vec![at.clone()],
            posts: vec![format!("http://{at}/v1/")],
            ..Decl::default()
        };
        let (_p, relay) = started(state.path(), Some(relay(decl, &Refusals::default())), &[]).await;
        let get = request(
            "GET",
            &format!("/http/{at}/v1/quotes?apiKey={marker}"),
            &[("x-key", &marker)],
            "",
        );
        assert_eq!(ask(relay, &get).await.status, 200);
        let absolute = request(
            "GET",
            &format!("http://{relay}/http/{at}/v1/bars?apiKey={marker}"),
            &[],
            "",
        );
        assert_eq!(ask(relay, &absolute).await.status, 200, "the absolute form");
        let body = json!({ "key": marker }).to_string();
        let post = request(
            "POST",
            &format!("/http/{at}/v1/subscribe"),
            &[
                ("content-type", "application/json"),
                ("authorization", &format!("Bearer {marker}")),
            ],
            &body,
        );
        assert_eq!(ask(relay, &post).await.status, 200);
        let got = server.received_requests().await.unwrap();
        assert_eq!(got.len(), 3);
        assert_eq!(got[0].url.query(), Some(format!("apiKey={KEY}").as_str()));
        assert_eq!(got[0].headers["x-key"], KEY);
        assert_eq!(got[0].headers["accept-encoding"], "identity");
        assert_eq!(got[1].url.path(), "/v1/bars");
        assert_eq!(got[1].url.query(), Some(format!("apiKey={KEY}").as_str()));
        assert_eq!(got[2].body, json!({ "key": KEY }).to_string().into_bytes());
        assert_eq!(got[2].headers["authorization"], format!("Bearer {KEY}"));
        for r in &got {
            let seen = format!(
                "{} {:?} {}",
                r.url,
                r.headers,
                String::from_utf8_lossy(&r.body)
            );
            assert!(
                !seen.contains("taji-ref-"),
                "a marker reached the vendor: {seen}"
            );
        }
    });
}

fn a_marker_in_a_json_and_a_text_message_is_swapped() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let upstream = Upstream::start().await;
        let at = upstream.ws().strip_prefix("ws://").unwrap().to_string();
        let login = keyed();
        let marker = login.secret("key").to_string();
        let decl = Decl {
            login: Some(login),
            hosts: vec![at.clone()],
            ..Decl::default()
        };
        let (_p, relay) = started(state.path(), Some(relay(decl, &Refusals::default())), &[]).await;
        let mut socket = ws(relay, &format!("/ws/{at}/stream")).await.unwrap();
        let auth = json!({ "action": "auth", "key": marker }).to_string();
        socket.send(Message::text(auth)).await.unwrap();
        socket
            .send(Message::text(format!("auth {marker}")))
            .await
            .unwrap();
        // msgpack's {"key": <the marker>}.
        let mut packed = b"\x81\xa3key\xd9\x29".to_vec();
        packed.extend_from_slice(marker.as_bytes());
        socket.send(Message::binary(packed)).await.unwrap();
        socket.send(Message::text("subscribe SPY")).await.unwrap();
        let heard = frames(&upstream, 4).await;
        assert_eq!(
            heard[0],
            json!({ "action": "auth", "key": KEY })
                .to_string()
                .into_bytes()
        );
        assert_eq!(heard[1], format!("auth {KEY}").into_bytes());
        let mut want = vec![
            0x81,
            0xa3,
            b'k',
            b'e',
            b'y',
            0xa0 | u8::try_from(KEY.len()).unwrap(),
        ];
        want.extend_from_slice(KEY.as_bytes());
        assert_eq!(heard[2], want, "msgpack, re-encoded with the value");
        assert_eq!(heard[3], b"subscribe SPY");
        let handshake = upstream.sent().await.into_iter().find_map(|s| match s {
            Sent::Handshake { headers, .. } => Some(headers),
            _ => None,
        });
        let handshake = handshake.expect("a handshake");
        assert!(
            !handshake.contains_key("sec-websocket-extensions"),
            "nothing is compressed past the relay"
        );
    });
}

fn a_marker_in_a_socket_query_is_swapped() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let upstream = Upstream::start().await;
        let at = upstream.ws().replace("ws://", "");
        let login = keyed();
        let marker = login.secret("key").to_string();
        let decl = Decl {
            login: Some(login),
            hosts: vec![at.clone()],
            ..Decl::default()
        };
        let (_p, relay) = started(state.path(), Some(relay(decl, &Refusals::default())), &[]).await;
        let opened = ws(relay, &format!("/ws/{at}/stream?a=1&token={marker}")).await;
        assert!(opened.is_ok(), "{:?}", opened.err());
        let target = upstream.sent().await.into_iter().find_map(|s| match s {
            Sent::Handshake { target, .. } => Some(target),
            _ => None,
        });
        assert_eq!(target, Some(format!("/stream?a=1&token={KEY}")));
    });
}

fn an_echoed_value_reaches_the_plugin_as_its_marker() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let server = vendor(401, &format!("{{\"error\": \"bad key {KEY}\"}}"), KEY).await;
        let upstream = Upstream::start().await;
        upstream
            .say(vec![
                Message::text(format!("welcome {KEY}")),
                Message::binary(format!("bin {KEY}").into_bytes()),
            ])
            .await;
        let (http, socket) = (literal(port(&server)), upstream.ws().replace("ws://", ""));
        let login = keyed();
        let marker = login.secret("key").to_string();
        let decl = Decl {
            login: Some(login),
            hosts: vec![http.clone(), socket.clone()],
            ..Decl::default()
        };
        let (_p, relay) = started(state.path(), Some(relay(decl, &Refusals::default())), &[]).await;
        let answer = ask(
            relay,
            &request("GET", &format!("/http/{http}/v1/me?k={marker}"), &[], ""),
        )
        .await;
        assert_eq!(answer.status, 401);
        assert_eq!(answer.header("x-echo"), Some(marker.as_str()));
        assert_eq!(
            answer.text(),
            format!("{{\"error\": \"bad key {marker}\"}}")
        );
        assert!(!answer.all().contains(KEY), "{}", answer.all());
        let mut ws = ws(relay, &format!("/ws/{socket}/feed")).await.unwrap();
        assert_eq!(
            next(&mut ws).await,
            Message::text(format!("welcome {marker}"))
        );
        ws.send(Message::text("hello")).await.unwrap();
        assert_eq!(
            next(&mut ws).await,
            Message::binary(format!("bin {marker}").into_bytes())
        );
    });
}

fn a_marker_toward_an_undeclared_host_sends_nothing() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let (declared, undeclared) = (vendor(200, "{}", "").await, vendor(200, "{}", "").await);
        let upstream = Upstream::start().await;
        let (at, off) = (literal(port(&declared)), literal(port(&undeclared)));
        let login = keyed();
        let marker = login.secret("key").to_string();
        let (_, stranger) = fixed("other", &["key"], &[("key", "made-up-other-key")]);
        let theirs = stranger.secret("key").to_string();
        let decl = Decl {
            login: Some(login),
            hosts: vec![at.clone()],
            ..Decl::default()
        };
        let (_p, relay) = started(state.path(), Some(relay(decl, &Refusals::default())), &[]).await;
        let answer = ask(
            relay,
            &request("GET", &format!("/http/{off}/v1/q?k={marker}"), &[], ""),
        )
        .await;
        assert_eq!(answer.status, 403, "{}", answer.all());
        let line =
            format!("plugin relay: add \"{off}\" to hosts under [sign_in] in taji-plugin.toml");
        assert!(answer.text().contains(&line), "{}", answer.text());
        let socket = upstream.ws().replace("ws://", "");
        let refused = ws(relay, &format!("/ws/{socket}/feed?k={marker}")).await;
        assert!(refused.is_err(), "an undeclared socket host");
        let answer = ask(
            relay,
            &request("GET", &format!("/http/{at}/v1/q?k={theirs}"), &[], ""),
        )
        .await;
        assert_eq!(
            answer.status,
            403,
            "another login's marker: {}",
            answer.all()
        );
        assert!(
            answer.text().contains("a secret this login does not hold"),
            "{}",
            answer.text()
        );
        assert!(undeclared.received_requests().await.unwrap().is_empty());
        assert!(declared.received_requests().await.unwrap().is_empty());
        assert!(
            upstream.sent().await.is_empty(),
            "nothing reached the socket host"
        );
        let log = log(state.path());
        assert!(
            log.contains(&format!("refused GET /http/{off}/v1/q?k={marker}: {line}")),
            "{log}"
        );
        assert!(
            log.contains(&format!("refused GET /ws/{socket}/feed")),
            "{log}"
        );
    });
}

fn a_marker_in_a_post_off_the_rule_sends_nothing() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let server = vendor(200, "{}", "").await;
        let at = literal(port(&server));
        let login = keyed();
        let marker = login.secret("key").to_string();
        let seal = format!("http://{at}/oauth/token");
        let decl = Decl {
            login: Some(login),
            hosts: vec![at.clone()],
            seal: vec![(seal, vec!["/access_token".into()])],
            posts: vec![format!("http://{at}/v1/stream/")],
            ..Decl::default()
        };
        let (_p, relay) = started(state.path(), Some(relay(decl, &Refusals::default())), &[]).await;
        let basic = base64::engine::general_purpose::STANDARD.encode(format!("me:{marker}"));
        let off = [
            (
                "POST",
                "/v1/orders".to_string(),
                vec![],
                format!("{{\"key\": \"{marker}\"}}"),
            ),
            (
                "DELETE",
                "/v1/orders/1".to_string(),
                vec![("x-key", marker.clone())],
                String::new(),
            ),
            (
                "PUT",
                "/v1/orders/1".to_string(),
                vec![("authorization", format!("Basic {basic}"))],
                "{}".into(),
            ),
            (
                "POST",
                "/v1/stream".to_string(),
                vec![],
                format!("k={marker}"),
            ),
            (
                "POST",
                "/oauth/token/x".to_string(),
                vec![],
                format!("k={marker}"),
            ),
            (
                "PATCH",
                format!("/v1/orders?k={marker}"),
                vec![],
                String::new(),
            ),
        ];
        for (method, target, headers, body) in off {
            let headers: Vec<(&str, &str)> =
                headers.iter().map(|(k, v)| (*k, v.as_str())).collect();
            let answer = ask(
                relay,
                &request(method, &format!("/http/{at}{target}"), &headers, &body),
            )
            .await;
            assert_eq!(answer.status, 403, "{method} {target}: {}", answer.all());
            assert!(
                answer
                    .text()
                    .contains("which [sign_in] lets it send only to a seal url or under posts"),
                "{}",
                answer.text()
            );
        }
        assert!(
            server.received_requests().await.unwrap().is_empty(),
            "nothing was sent"
        );
        let plain = ask(
            relay,
            &request("POST", &format!("/http/{at}/v1/orders"), &[], "{}"),
        )
        .await;
        assert_eq!(
            plain.status, 200,
            "a write with no marker is the plugin's own"
        );
        let under = ask(
            relay,
            &request(
                "POST",
                &format!("/http/{at}/v1/stream/open"),
                &[],
                &format!("k={marker}"),
            ),
        )
        .await;
        assert_eq!(under.status, 200, "under a posts prefix");
        let got = server.received_requests().await.unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[1].body, format!("k={KEY}").into_bytes());
    });
}

/// A websocket vendor on loopback that counts the connections it accepts.
async fn counted_vendor() -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = listener.local_addr().unwrap().to_string();
    let accepted = Arc::new(AtomicUsize::new(0));
    let count = accepted.clone();
    tokio::spawn(async move {
        while let Ok((tcp, _)) = listener.accept().await {
            count.fetch_add(1, Ordering::SeqCst);
            tokio::spawn(async move {
                let Ok(mut ws) = tokio_tungstenite::accept_async(tcp).await else {
                    return;
                };
                while let Some(Ok(_)) = ws.next().await {}
            });
        }
    });
    (at, accepted)
}

fn without_streams_an_upgrade_holding_a_marker_sends_nothing() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let (socket, accepted) = counted_vendor().await;
        let server = vendor(200, "{}", "").await;
        let at = literal(port(&server));
        let login = keyed();
        let marker = login.secret("key").to_string();
        let decl = Decl {
            login: Some(login),
            hosts: vec![socket.clone(), at.clone()],
            seal: vec![(
                format!("http://{at}/oauth/token"),
                vec!["/access_token".into()],
            )],
            streams: Some(false),
            ..Decl::default()
        };
        let (_p, relay) = started(state.path(), Some(relay(decl, &Refusals::default())), &[]).await;
        let line = "this plugin's relay opens no websocket holding a secret: send it in a GET";
        let queried = format!("/ws/{socket}/feed?k={marker}");
        match ws(relay, &queried).await {
            Err(tungstenite::Error::Http(answer)) => {
                assert_eq!(answer.status(), 403);
                let said = String::from_utf8_lossy(answer.body().as_deref().unwrap_or_default());
                assert!(said.contains(line), "{said}");
            }
            other => panic!("a marker in the query: {:?}", other.map(|_| ())),
        }
        let upgrade = format!(
            "GET /ws/{socket}/feed HTTP/1.1\r\nHost: relay\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nAuthorization: Bearer {marker}\r\n\r\n"
        );
        let answer = ask(relay, upgrade.as_bytes()).await;
        assert_eq!(answer.status, 403, "a marker in a header: {}", answer.all());
        let post = request(
            "POST",
            &format!("/http/{at}/v1/orders"),
            &[],
            &format!("k={marker}"),
        );
        assert_eq!(
            ask(relay, &post).await.status,
            403,
            "a POST off the seal url"
        );
        assert_eq!(
            accepted.load(Ordering::SeqCst),
            0,
            "the vendor saw no connection"
        );
        assert!(
            server.received_requests().await.unwrap().is_empty(),
            "nothing was sent"
        );
        let log = log(state.path());
        assert_eq!(log.matches(line).count(), 2, "{log}");
        assert!(log.contains(&format!("refused GET {queried}: ")), "{log}");
        let plain = ws(relay, &format!("/ws/{socket}/feed")).await;
        assert!(
            plain.is_ok(),
            "an upgrade with no marker: {:?}",
            plain.err()
        );
        assert_eq!(accepted.load(Ordering::SeqCst), 1);
    });
}

/// A socket opened with no marker carries none later: a text or binary
/// message holding one closes the plugin's leg with 1008 and reaches no vendor.
fn without_streams_a_message_holding_a_marker_sends_nothing() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let upstream = Upstream::start().await;
        let at = upstream.ws().replace("ws://", "");
        let login = keyed();
        let marker = login.secret("key").to_string();
        let decl = Decl {
            login: Some(login),
            hosts: vec![at.clone()],
            streams: Some(false),
            ..Decl::default()
        };
        let (_p, relay) = started(state.path(), Some(relay(decl, &Refusals::default())), &[]).await;
        let line = "plugin relay: a secret in a websocket message, which this plugin's relay never sends: send it in a GET";
        let mut packed = b"\x81\xa3key\xd9\x29".to_vec();
        packed.extend_from_slice(marker.as_bytes());
        let marked = [
            Message::text(json!({ "action": "auth", "key": marker }).to_string()),
            Message::binary(packed),
        ];
        for (n, message) in marked.into_iter().enumerate() {
            let mut socket = ws(relay, &format!("/ws/{at}/stream")).await.unwrap();
            socket.send(Message::text("subscribe SPY")).await.unwrap();
            frames(&upstream, n + 1).await;
            socket.send(message).await.unwrap();
            let Message::Close(Some(frame)) = next(&mut socket).await else {
                panic!("the socket was not closed");
            };
            assert_eq!(
                frame.code,
                tungstenite::protocol::frame::coding::CloseCode::Policy
            );
            assert_eq!(frame.reason.as_str(), line);
        }
        let heard = frames(&upstream, 2).await;
        assert_eq!(
            heard,
            vec![b"subscribe SPY".to_vec(); 2],
            "only the unmarked"
        );
        let log = log(state.path());
        assert_eq!(log.matches(line).count(), 2, "{log}");
    });
}

fn no_login_is_not_linked() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let server = vendor(200, "{}", "").await;
        let at = literal(port(&server));
        let decl = Decl {
            hosts: vec![at.clone()],
            ..Decl::default()
        };
        let (_p, relay) = started(state.path(), Some(relay(decl, &Refusals::default())), &[]).await;
        let answer = ask(relay, &request("GET", &format!("/http/{at}/v1/q"), &[], "")).await;
        assert_eq!(answer.status, 403);
        assert!(
            answer.text().contains("plugin relay is not linked"),
            "{}",
            answer.text()
        );
        assert!(server.received_requests().await.unwrap().is_empty());
        assert!(log(state.path()).contains("is not linked"));
    });
}

fn an_answer_reaches_the_plugin_as_it_arrives() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let vendor = Endless::start().await;
        let at = literal(vendor.port);
        let decl = Decl {
            login: Some(keyed()),
            hosts: vec![at.clone()],
            ..Decl::default()
        };
        let (_p, relay) = started(state.path(), Some(relay(decl, &Refusals::default())), &[]).await;
        let lines = format!("/http/{at}/lines");
        let mut first = open(relay, &lines).await;
        let mut got = Vec::new();
        let body = until(&mut first, &mut got, "one\n").await;
        assert_eq!(body, b"one\n", "the first line before the second is sent");
        vendor.more.send(true).unwrap();
        assert_eq!(until(&mut first, &mut got, "two\n").await, b"one\ntwo\n");
        let mut streams = vec![first];
        for _ in 0..8 {
            let mut s = open(relay, &lines).await;
            until(&mut s, &mut Vec::new(), "two\n").await;
            streams.push(s);
        }
        let quick = ask(
            relay,
            &request("GET", &format!("/http/{at}/quick"), &[], ""),
        )
        .await;
        assert_eq!(
            (quick.status, quick.text().as_str()),
            (200, "ok"),
            "a tenth request beside nine answers still arriving"
        );
        let mut closes = vendor.closed.clone();
        let closed = *closes.borrow_and_update();
        drop(streams.pop());
        let freed = closes.wait_for(|n| *n > closed);
        assert!(
            tokio::time::timeout(HANG, freed).await.is_ok(),
            "the plugin's close closes the vendor's connection"
        );
    });
}

fn a_value_split_across_two_parts_reaches_the_plugin_as_its_marker() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let vendor = Endless::start().await;
        let at = literal(vendor.port);
        let login = keyed();
        let marker = login.secret("key").to_string();
        let decl = Decl {
            login: Some(login),
            hosts: vec![at.clone()],
            ..Decl::default()
        };
        let (_p, relay) = started(state.path(), Some(relay(decl, &Refusals::default())), &[]).await;
        let mut s = open(relay, &format!("/http/{at}/split")).await;
        let mut got = Vec::new();
        // The first part passed on, so the second reaches the relay apart from it.
        until(&mut s, &mut got, "{\"hello\":\"").await;
        vendor.more.send(true).unwrap();
        let body = until(&mut s, &mut got, "\n").await;
        assert_eq!(body, format!("{{\"hello\":\"{marker}\"}}\n").into_bytes());
        assert!(!holds(&got, &KEY[..9]), "{}", String::from_utf8_lossy(&got));
    });
}

fn a_head_and_a_204_carry_no_body() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let server = MockServer::start().await;
        Mock::given(path("/none"))
            .respond_with(ResponseTemplate::new(204))
            .mount(&server)
            .await;
        Mock::given(any())
            .respond_with(ResponseTemplate::new(200).set_body_string("a body"))
            .mount(&server)
            .await;
        let at = literal(port(&server));
        let decl = Decl {
            login: Some(keyed()),
            hosts: vec![at.clone()],
            ..Decl::default()
        };
        let (_p, relay) = started(state.path(), Some(relay(decl, &Refusals::default())), &[]).await;
        for (method, target) in [("HEAD", "/v1/q"), ("GET", "/none")] {
            let answer = ask(
                relay,
                &request(method, &format!("/http/{at}{target}"), &[], ""),
            )
            .await;
            assert_eq!(
                (
                    answer.header("content-length"),
                    answer.header("transfer-encoding")
                ),
                (Some("0"), None),
                "{method} {target}: {}",
                answer.all()
            );
            assert!(
                answer.body.is_empty(),
                "{method} {target}: {}",
                answer.all()
            );
        }
    });
}

fn a_ninth_socket_and_a_body_over_8_mib_are_refused() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let upstream = Upstream::start().await;
        let socket = upstream.ws().replace("ws://", "");
        let server = MockServer::start().await;
        Mock::given(any())
            .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![b'x'; (8 << 20) + 1]))
            .mount(&server)
            .await;
        let at = literal(port(&server));
        let decl = Decl {
            login: Some(keyed()),
            hosts: vec![socket.clone(), at.clone()],
            seal: vec![(format!("http://{at}/sealed"), vec!["/access_token".into()])],
            posts: vec![format!("http://{at}/")],
            ..Decl::default()
        };
        let (_p, relay) = started(state.path(), Some(relay(decl, &Refusals::default())), &[]).await;
        let mut open = Vec::new();
        for _ in 0..8 {
            open.push(ws(relay, &format!("/ws/{socket}/s")).await.unwrap());
        }
        match ws(relay, &format!("/ws/{socket}/s")).await {
            Err(tungstenite::Error::Http(answer)) => assert_eq!(answer.status(), 503),
            other => panic!("the ninth socket: {:?}", other.map(|_| ())),
        }
        drop(open.pop());
        let end = std::time::Instant::now() + HANG;
        let mut freed = None;
        while freed.is_none() && std::time::Instant::now() < end {
            match ws(relay, &format!("/ws/{socket}/s")).await {
                Ok(ws) => freed = Some(ws),
                Err(_) => tokio::time::sleep(Duration::from_millis(20)).await,
            }
        }
        assert!(freed.is_some(), "a closed socket frees its place");
        let big = ask(relay, &request("GET", &format!("/http/{at}/big"), &[], "")).await;
        assert_eq!(
            (big.status, big.body.len()),
            (200, (8 << 20) + 1),
            "an answer arrives whole"
        );
        let sealed = ask(
            relay,
            &request("POST", &format!("/http/{at}/sealed"), &[], ""),
        )
        .await;
        assert_eq!(sealed.status, 502, "{}", sealed.head);
        assert!(
            sealed.text().contains("answered more than 8 MiB"),
            "{}",
            sealed.text()
        );
        let over = format!(
            "POST /http/{at}/up HTTP/1.1\r\nHost: relay\r\nContent-Length: {}\r\n\r\n",
            (8 << 20) + 1
        );
        assert_eq!(ask(relay, over.as_bytes()).await.status, 413);
        assert!(log(state.path()).contains("8 websockets are open"));
    });
}

fn a_vendor_message_over_1_mib_is_refused_at_its_header() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let upstream = Upstream::start().await;
        upstream
            .say(vec![Message::binary(vec![0u8; 2 << 20])])
            .await;
        let socket = upstream.ws().replace("ws://", "");
        let decl = Decl {
            login: Some(keyed()),
            hosts: vec![socket.clone()],
            ..Decl::default()
        };
        let (_p, relay) = started(state.path(), Some(relay(decl, &Refusals::default())), &[]).await;
        let mut ws = ws(relay, &format!("/ws/{socket}/s")).await.unwrap();
        let Message::Close(Some(frame)) = next(&mut ws).await else {
            panic!("the socket was not closed");
        };
        assert_eq!(
            frame.code,
            tungstenite::protocol::frame::coding::CloseCode::Size
        );
        assert_eq!(
            frame.reason.as_str(),
            "the vendor sent a message of 2097152 bytes, over the 1 MiB cap",
            "refused at the frame's header, its 2 MiB never read"
        );
    });
}

/// A websocket vendor on loopback: the address, and how many pings reached
/// its reads. It reads (and so pongs) only if `reads`.
async fn quiet_vendor(reads: bool) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = listener.local_addr().unwrap().to_string();
    let pings = Arc::new(AtomicUsize::new(0));
    let seen = pings.clone();
    tokio::spawn(async move {
        while let Ok((tcp, _)) = listener.accept().await {
            let seen = seen.clone();
            tokio::spawn(async move {
                let Ok(mut ws) = tokio_tungstenite::accept_async(tcp).await else {
                    return;
                };
                if reads {
                    loop {
                        match ws.next().await {
                            Some(Ok(Message::Ping(_))) => {
                                seen.fetch_add(1, Ordering::SeqCst);
                            }
                            Some(Ok(_)) => {}
                            _ => return,
                        }
                    }
                }
                std::future::pending::<()>().await;
            });
        }
    });
    (at, pings)
}

fn a_vendor_that_goes_silent_is_cut_and_one_that_answers_pings_is_not() {
    let state = tempfile::tempdir().unwrap();
    // Real time: a paused clock auto-advances past a cut while a real socket's frame is still in flight.
    // The cut is three pings of silence, so this is the margin a pong has.
    let ping = Duration::from_millis(500);
    block_on(async {
        let (deaf, _) = quiet_vendor(false).await;
        let (alive, pings) = quiet_vendor(true).await;
        let decl = Decl {
            login: Some(keyed()),
            hosts: vec![deaf.clone(), alive.clone()],
            ping: Some(ping),
            ..Decl::default()
        };
        let (_p, relay) = started(state.path(), Some(relay(decl, &Refusals::default())), &[]).await;
        let mut deaf = ws(relay, &format!("/ws/{deaf}/s")).await.unwrap();
        let mut alive = ws(relay, &format!("/ws/{alive}/s")).await.unwrap();
        let Message::Close(Some(frame)) = next(&mut deaf).await else {
            panic!("the vendor that reads nothing was not cut");
        };
        assert_eq!(
            frame.code,
            tungstenite::protocol::frame::coding::CloseCode::Away
        );
        assert_eq!(frame.reason.as_str(), "the vendor sent nothing for 1.5 s");
        // A vendor silent for three pings is cut before a fourth: this one was
        // pinged a fourth time, so its pongs kept it open.
        let fourth = async {
            while pings.load(Ordering::SeqCst) < 4 {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        tokio::select! {
            () = fourth => {}
            m = alive.next() => panic!("a vendor that answers pings was cut: {m:?}"),
            () = tokio::time::sleep(HANG) => panic!("the vendor was pinged {} times", pings.load(Ordering::SeqCst)),
        }
    });
}

/// A login signed in: its client id and refresh token admitted.
fn signed_in() -> Login {
    fixed(
        "relay",
        &["client_id", "refresh_token"],
        &[("client_id", CLIENT), ("refresh_token", REFRESH)],
    )
    .1
}

fn a_seal_answer_carries_markers_and_the_sealed_header() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let server = MockServer::start().await;
        let answer = json!({
            "access_token": ACCESS,
            "refresh_token": "made-up-refresh-two-11aa",
            "expires_in": 1800,
            "client": CLIENT,
        });
        Mock::given(path("/oauth/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(answer))
            .mount(&server)
            .await;
        Mock::given(path("/oauth/text"))
            .respond_with(ResponseTemplate::new(200).set_body_string("not json"))
            .mount(&server)
            .await;
        Mock::given(path("/v1/me"))
            .respond_with(ResponseTemplate::new(200).set_body_string("{}"))
            .mount(&server)
            .await;
        let at = literal(port(&server));
        let token = format!("http://{at}/oauth/token");
        let fields = vec!["/access_token".to_string(), "/refresh_token".to_string()];
        let login = signed_in();
        let (client, refresh) = (
            login.secret("client_id").to_string(),
            login.secret("refresh_token").to_string(),
        );
        let decl = Decl {
            login: Some(login.clone()),
            hosts: vec![at.clone()],
            seal: vec![
                (token.clone(), fields.clone()),
                (format!("http://{at}/oauth/text"), fields),
            ],
            token: Some(token),
            ..Decl::default()
        };
        let (_p, relay) = started(state.path(), Some(relay(decl, &Refusals::default())), &[]).await;
        let form = format!("grant_type=refresh_token&refresh_token={refresh}&client_id={client}");
        let form_type = [("content-type", "application/x-www-form-urlencoded")];
        let answer = ask(
            relay,
            &request(
                "POST",
                &format!("/http/{at}/oauth/token"),
                &form_type,
                &form,
            ),
        )
        .await;
        assert_eq!(answer.status, 200, "{}", answer.all());
        assert_eq!(
            answer.header("taji-sealed"),
            Some("access_token=changed,refresh_token=changed")
        );
        let access = login.secret("access_token").to_string();
        let body: Value = serde_json::from_slice(&answer.body).unwrap();
        assert_eq!(
            body,
            json!({
                "access_token": access,
                "refresh_token": refresh,
                "expires_in": 1800,
                "client": client,
            })
        );
        for value in [CLIENT, REFRESH, ACCESS, "made-up-refresh-two-11aa"] {
            assert!(!answer.all().contains(value), "{}", answer.all());
        }
        let sent = server.received_requests().await.unwrap();
        assert_eq!(
            sent[0].body,
            format!("grant_type=refresh_token&refresh_token={REFRESH}&client_id={CLIENT}")
                .into_bytes()
        );
        let me = request(
            "GET",
            &format!("/http/{at}/v1/me"),
            &[("authorization", &format!("Bearer {access}"))],
            "",
        );
        assert_eq!(ask(relay, &me).await.status, 200);
        let sent = server.received_requests().await.unwrap();
        assert_eq!(
            sent[1].headers["authorization"],
            format!("Bearer {ACCESS}"),
            "the sealed token works"
        );
        let text = ask(
            relay,
            &request("POST", &format!("/http/{at}/oauth/text"), &[], ""),
        )
        .await;
        assert_eq!(
            (text.status, text.body.len()),
            (502, 0),
            "a seal answer that is not JSON"
        );
    });
}

fn a_refused_refresh_calls_refused_once() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let server = MockServer::start().await;
        Mock::given(path("/oauth/token"))
            .respond_with(
                ResponseTemplate::new(400).set_body_json(json!({ "error": "invalid_grant" })),
            )
            .mount(&server)
            .await;
        Mock::given(path("/v1/me"))
            .respond_with(ResponseTemplate::new(401).set_body_string("{}"))
            .mount(&server)
            .await;
        let at = literal(port(&server));
        let token = format!("http://{at}/oauth/token");
        let login = signed_in();
        let (id, refresh) = (
            login.id().clone(),
            login.secret("refresh_token").to_string(),
        );
        let refusals = Refusals::default();
        let decl = Decl {
            login: Some(login),
            hosts: vec![at.clone()],
            seal: vec![(
                token.clone(),
                vec!["/access_token".into(), "/refresh_token".into()],
            )],
            token: Some(token),
            ..Decl::default()
        };
        let (_p, relay) = started(state.path(), Some(relay(decl, &refusals)), &[]).await;
        let form = format!("grant_type=refresh_token&refresh_token={refresh}");
        let answer = ask(
            relay,
            &request("POST", &format!("/http/{at}/oauth/token"), &[], &form),
        )
        .await;
        assert_eq!(answer.status, 400);
        assert_eq!(
            serde_json::from_slice::<Value>(&answer.body).unwrap(),
            json!({ "error": "invalid_grant" })
        );
        assert_eq!(
            ask(
                relay,
                &request("GET", &format!("/http/{at}/v1/me"), &[], "")
            )
            .await
            .status,
            401
        );
        let refusals = refusals.lock().unwrap().clone();
        assert_eq!(
            refusals,
            [(
                id,
                "127.0.0.1 refused to refresh the sign-in (HTTP 400): sign in again".to_string()
            )]
        );
    });
}

fn a_marker_through_a_tunnel_arrives_as_its_text() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let server = vendor(200, "{}", "").await;
        let at = literal(port(&server));
        let login = keyed();
        let marker = login.secret("key").to_string();
        let decl = Decl {
            login: Some(login),
            hosts: vec![at.clone()],
            ..Decl::default()
        };
        let (_p, relay) = started(
            state.path(),
            Some(relay(decl, &Refusals::default())),
            std::slice::from_ref(&at),
        )
        .await;
        let (mut s, head) = connect(relay, &at).await;
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        let inner = format!(
            "GET /v1/q?k={marker} HTTP/1.1\r\nHost: {at}\r\nx-key: {marker}\r\nConnection: close\r\n\r\n"
        );
        s.write_all(inner.as_bytes()).await.unwrap();
        let mut answer = Vec::new();
        tokio::time::timeout(HANG, s.read_to_end(&mut answer))
            .await
            .unwrap()
            .unwrap();
        let got = server.received_requests().await.unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].url.query(), Some(format!("k={marker}").as_str()));
        assert_eq!(got[0].headers["x-key"], marker.as_str());
        assert!(!holds(&got[0].body, KEY) && !format!("{:?}", got[0].headers).contains(KEY));
    });
}

/// What a client that sends every request through its proxy does, Python
/// `websockets` for a `ws://` url among them.
fn a_connect_to_the_listener_itself_reaches_the_relay() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let server = vendor(200, "{}", "").await;
        let at = literal(port(&server));
        let login = keyed();
        let marker = login.secret("key").to_string();
        let decl = Decl {
            login: Some(login),
            hosts: vec![at.clone()],
            ..Decl::default()
        };
        let (_p, relay) = started(state.path(), Some(relay(decl, &Refusals::default())), &[]).await;
        let (s, head) = connect(relay, &relay.to_string()).await;
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        let get = request("GET", &format!("/http/{at}/v1/q?k={marker}"), &[], "");
        let answer = ask_on(s, &get).await;
        assert_eq!(answer.status, 200, "{}", answer.all());
        let got = server.received_requests().await.unwrap();
        assert_eq!(got[0].url.query(), Some(format!("k={KEY}").as_str()));
        let (s, _) = connect(relay, &relay.to_string()).await;
        let twice = format!("CONNECT {relay} HTTP/1.1\r\nHost: {relay}\r\n\r\n");
        let answer = ask_on(s, twice.as_bytes()).await;
        assert_eq!(answer.status, 400, "{}", answer.all());
        assert!(
            answer.text().contains("one CONNECT, then a relay request"),
            "{}",
            answer.text()
        );
    });
}

/// Inside bubblewrap's network the listener is `10.0.2.2:<port>`: a request
/// in absolute form, or a `CONNECT`, naming it so is the relay's.
fn the_listener_named_as_a_sandbox_names_it_reaches_the_relay() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let server = vendor(200, "{}", "").await;
        let at = literal(port(&server));
        let login = keyed();
        let marker = login.secret("key").to_string();
        let decl = Decl {
            login: Some(login),
            hosts: vec![at.clone()],
            ..Decl::default()
        };
        let (_p, relay) = started(state.path(), Some(relay(decl, &Refusals::default())), &[]).await;
        let inside = format!("10.0.2.2:{}", relay.port());
        let absolute = format!("http://{inside}/http/{at}/v1/q?k={marker}");
        let answer = ask(relay, &request("GET", &absolute, &[], "")).await;
        assert_eq!(answer.status, 200, "{}", answer.all());
        let (s, head) = connect(relay, &inside).await;
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        let get = request("GET", &format!("/http/{at}/v1/q?k={marker}"), &[], "");
        let answer = ask_on(s, &get).await;
        assert_eq!(answer.status, 200, "{}", answer.all());
        let got = server.received_requests().await.unwrap();
        let want = format!("k={KEY}");
        assert_eq!(got.len(), 2);
        assert!(got.iter().all(|r| r.url.query() == Some(want.as_str())));
    });
}

fn without_a_relay_the_routes_stay_https_only() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let server = vendor(200, "{}", "").await;
        let at = literal(port(&server));
        let (_p, proxy) = started(state.path(), None, std::slice::from_ref(&at)).await;
        let (_, head) = connect(proxy, &proxy.to_string()).await;
        assert!(
            head.starts_with("HTTP/1.1 403"),
            "a CONNECT to itself: {head}"
        );
        for target in [format!("/http/{at}/v1/q"), format!("/ws/{at}/s")] {
            let answer = ask(proxy, &request("GET", &target, &[], "")).await;
            assert_eq!(answer.status, 403, "{}", answer.all());
            assert!(answer.text().contains("https only"), "{}", answer.text());
        }
        let decl = Decl {
            login: Some(keyed()),
            hosts: vec![at.clone()],
            ..Decl::default()
        };
        let state = tempfile::tempdir().unwrap();
        let (_p, relay) = started(state.path(), Some(relay(decl, &Refusals::default())), &[]).await;
        for target in [
            format!("http://{at}/http/{at}/v1/q"),
            "/v1/q".to_string(),
            format!("http://example.com/http/{at}/v1/q"),
        ] {
            let answer = ask(relay, &request("GET", &target, &[], "")).await;
            assert_eq!(answer.status, 403, "{target}: {}", answer.all());
            assert!(answer.text().contains("https only"), "{}", answer.text());
        }
        assert!(server.received_requests().await.unwrap().is_empty());
    });
}
