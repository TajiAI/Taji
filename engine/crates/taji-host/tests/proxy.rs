//! A process's proxy against loopback upstreams, no sandbox: this test binary
//! is also the process (`child`), answering each call with its pid and the
//! proxy variables it was started with; each test then speaks to that proxy
//! itself.

use std::io::BufRead;
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

use serde_json::{Value, json};
use taji_host::{Backend, Process, Spec};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

#[path = "common/alive.rs"]
mod alive;
mod common;

const VARS: [&str; 4] = ["HTTPS_PROXY", "HTTP_PROXY", "https_proxy", "http_proxy"];
use taji_types::testing::HANG;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|a| a == "child") {
        child();
    }
    let tests: &[(&str, fn())] = &[
        (
            "a_declared_literal_tunnels_both_ways",
            a_declared_literal_tunnels_both_ways,
        ),
        (
            "an_undeclared_host_is_refused_403_naming_the_line_and_logged",
            an_undeclared_host_is_refused_403_naming_the_line_and_logged,
        ),
        (
            "a_never_port_is_refused_though_declared",
            a_never_port_is_refused_though_declared,
        ),
        ("plain_http_is_refused", plain_http_is_refused),
        (
            "the_65th_tunnel_is_refused_503",
            the_65th_tunnel_is_refused_503,
        ),
        (
            "past_eight_503s_a_connection_is_closed_unanswered",
            past_eight_503s_a_connection_is_closed_unanswered,
        ),
        (
            "a_head_over_8k_is_refused_400",
            a_head_over_8k_is_refused_400,
        ),
        ("a_quiet_tunnel_outlives_30_s", a_quiet_tunnel_outlives_30_s),
        (
            "dropping_the_proxy_closes_its_tunnels",
            dropping_the_proxy_closes_its_tunnels,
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
            let vars: serde_json::Map<String, Value> = VARS
                .iter()
                .map(|v| ((*v).to_string(), json!(std::env::var(v).ok())))
                .collect();
            let ok = json!({ "pid": std::process::id(), "vars": vars });
            println!("{}", json!({ "id": msg["id"], "ok": ok }));
        }
    }
    std::process::exit(0)
}

/// A loopback upstream echoing each connection until it half-closes, then
/// closing; bound once, so no proxy listener of a test can take its port.
fn echo() -> u16 {
    static PORT: OnceLock<u16> = OnceLock::new();
    *PORT.get_or_init(|| {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().map_while(Result::ok) {
                std::thread::spawn(move || {
                    let mut back = stream.try_clone().unwrap();
                    let _ = std::io::copy(&mut &stream, &mut back);
                    let _ = back.shutdown(std::net::Shutdown::Write);
                });
            }
        });
        port
    })
}

fn block_on(test: impl Future<Output = ()>) {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(test);
}

fn spec(state: &Path, hosts: &[String]) -> Spec {
    let exe = std::env::current_exe().unwrap();
    Spec {
        id: "net".into(),
        argv: vec![exe.to_string_lossy().into_owned(), "child".into()],
        code: common::real(exe.parent().unwrap()),
        home: state.join("plugins/net"),
        state: state.to_path_buf(),
        call_timeout: HANG,
        hosts: hosts.to_vec(),
        installed: false,
        relay: None,
        read: Vec::new(),
        env: Vec::new(),
        python: None,
        bun: None,
        ceiling: None,
        resolve: taji_host::proxy::system,
    }
}

/// The process started unconfined behind its proxy: the proxy's address and the child's pid.
async fn started(state: &Path, hosts: &[String]) -> (Process, SocketAddr, u32) {
    let p = Process::new(spec(state, hosts), &Ok(Backend::Unsandboxed));
    let verb = json!({ "route": "net/where", "bindings": {}, "args": {} });
    let ok = p.call("verb", verb).await.unwrap();
    let url = ok["vars"]["HTTPS_PROXY"].as_str().unwrap();
    for var in VARS {
        assert_eq!(ok["vars"][var], url, "{var}: {ok}");
    }
    let addr: SocketAddr = url.strip_prefix("http://").unwrap().parse().unwrap();
    assert_eq!(addr.ip(), Ipv4Addr::LOCALHOST, "{url}");
    let pid = u32::try_from(ok["pid"].as_u64().unwrap()).unwrap();
    (p, addr, pid)
}

fn literal(port: u16) -> String {
    format!("127.0.0.1:{port}")
}

/// The status line and body `proxy` answered `request` with, and the stream after them.
async fn ask(proxy: SocketAddr, request: &str) -> (String, TcpStream) {
    tokio::time::timeout(HANG, answer(proxy, request))
        .await
        .expect("the proxy answered in time")
}

async fn answer(proxy: SocketAddr, request: &str) -> (String, TcpStream) {
    let mut s = TcpStream::connect(proxy).await.unwrap();
    s.write_all(request.as_bytes()).await.unwrap();
    let mut got = Vec::new();
    let mut byte = [0u8; 1];
    while !got.ends_with(b"\r\n\r\n") && matches!(s.read(&mut byte).await, Ok(1)) {
        got.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&got).into_owned();
    let mut body = Vec::new();
    if !head.starts_with("HTTP/1.1 200") {
        s.read_to_end(&mut body).await.unwrap();
    }
    let status = head.lines().next().unwrap_or_default().to_string();
    (status + "\n" + &String::from_utf8_lossy(&body), s)
}

async fn tunnel(proxy: SocketAddr, port: u16) -> TcpStream {
    let target = literal(port);
    let (status, s) = ask(
        proxy,
        &format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n"),
    )
    .await;
    assert!(
        status.starts_with("HTTP/1.1 200 Connection Established"),
        "{status}"
    );
    s
}

async fn ping(s: &mut TcpStream) {
    s.write_all(b"ping").await.unwrap();
    let mut back = [0u8; 4];
    tokio::time::timeout(HANG, s.read_exact(&mut back))
        .await
        .expect("the echo came back in time")
        .unwrap();
    assert_eq!(&back, b"ping");
}

fn log(state: &Path) -> String {
    std::fs::read_to_string(state.join("plugins/net/log")).unwrap_or_default()
}

fn a_declared_literal_tunnels_both_ways() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let (p, proxy, _) = started(state.path(), &[literal(echo())]).await;
        let mut s = tunnel(proxy, echo()).await;
        ping(&mut s).await;
        s.shutdown().await.unwrap();
        let mut rest = Vec::new();
        s.read_to_end(&mut rest).await.unwrap();
        assert!(rest.is_empty(), "the upstream's close reaches the plugin");
        p.stop().await;
    });
    let log = log(state.path());
    assert!(!log.contains("refused"), "{log}");
}

fn an_undeclared_host_is_refused_403_naming_the_line_and_logged() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let (p, proxy, _) = started(state.path(), &[literal(echo())]).await;
        let (status, _) = ask(
            proxy,
            "CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443\r\n\r\n",
        )
        .await;
        assert_eq!(
            status,
            "HTTP/1.1 403 Forbidden\nplugin net: add \"example.com\" to net.hosts under [grants] in taji-plugin.toml\n"
        );
        let (status, _) = ask(proxy, "CONNECT 1.1.1.1:443 HTTP/1.1\r\n\r\n").await;
        assert!(
            status.contains("add \"1.1.1.1:443\" to net.hosts"),
            "{status}"
        );
        p.stop().await;
    });
    let log = log(state.path());
    assert_eq!(
        log.lines().filter(|l| l.contains("refused")).count(),
        2,
        "{log}"
    );
    assert!(
        log.contains("taji: refused CONNECT example.com:443: plugin net: add \"example.com\" to net.hosts under [grants] in taji-plugin.toml\n"),
        "{log}"
    );
}

/// A port bound before any proxy, so none takes it, then barred.
fn barred() -> u16 {
    static PORT: OnceLock<u16> = OnceLock::new();
    *PORT.get_or_init(|| {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        std::mem::forget(listener);
        port
    })
}

fn a_never_port_is_refused_though_declared() {
    let state = tempfile::tempdir().unwrap();
    let port = barred();
    block_on(async {
        let (p, proxy, _) = started(state.path(), &[literal(port)]).await;
        // The port became Taji's after the manifest was parsed: CONNECT checks again.
        taji_host::proxy::never(port);
        let (status, _) = ask(
            proxy,
            &format!("CONNECT {} HTTP/1.1\r\n\r\n", literal(port)),
        )
        .await;
        assert_eq!(
            status,
            format!(
                "HTTP/1.1 403 Forbidden\nplugin net: port {port} is Taji's own and never reachable from a plugin\n"
            )
        );
        p.stop().await;
    });
    assert!(log(state.path()).contains(&format!("taji: refused CONNECT {}:", literal(port))));
    let parsed = taji_host::proxy::Hosts::parse(&[literal(port)]).unwrap_err();
    assert!(
        parsed.ends_with("is a port Taji itself listens on"),
        "{parsed}"
    );
}

fn plain_http_is_refused() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let (p, proxy, _) = started(state.path(), &[literal(echo())]).await;
        for request in [
            "GET http://example.com/ HTTP/1.1\r\nHost: example.com\r\n\r\n",
            "GET /http/example.com/x HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
            "GET /ws/example.com/x HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        ] {
            let (status, _) = ask(proxy, request).await;
            assert_eq!(
                status,
                "HTTP/1.1 403 Forbidden\nhttps only: plugin net reaches its hosts through CONNECT; plain HTTP never leaves\n",
                "{request}"
            );
        }
        p.stop().await;
    });
    assert!(log(state.path()).contains("taji: refused GET http://example.com/: https only"));
}

fn the_65th_tunnel_is_refused_503() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let (p, proxy, _) = started(state.path(), &[literal(echo())]).await;
        let mut held = Vec::new();
        for _ in 0..64 {
            held.push(tunnel(proxy, echo()).await);
        }
        let target = literal(echo());
        let (status, _) = ask(proxy, &format!("CONNECT {target} HTTP/1.1\r\n\r\n")).await;
        assert!(
            status.starts_with("HTTP/1.1 503 Service Unavailable"),
            "{status}"
        );
        for s in &mut held {
            ping(s).await;
        }
        p.stop().await;
    });
}

fn past_eight_503s_a_connection_is_closed_unanswered() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let (p, proxy, _) = started(state.path(), &[literal(echo())]).await;
        let mut held = Vec::new();
        for _ in 0..64 {
            held.push(tunnel(proxy, echo()).await);
        }
        // Each holds one of the eight 503 answers, waiting on a head it has not sent.
        let mut idle = Vec::new();
        for _ in 0..8 {
            idle.push(TcpStream::connect(proxy).await.unwrap());
        }
        let request = format!("CONNECT {} HTTP/1.1\r\n\r\n", literal(echo()));
        let mut past = TcpStream::connect(proxy).await.unwrap();
        let _ = past.write_all(request.as_bytes()).await;
        let mut got = Vec::new();
        let read = tokio::time::timeout(HANG, past.read_to_end(&mut got)).await;
        assert!(read.is_ok(), "closed in time");
        assert!(
            got.is_empty(),
            "closed unanswered: {}",
            String::from_utf8_lossy(&got)
        );
        for mut s in idle {
            s.write_all(request.as_bytes()).await.unwrap();
            let mut got = Vec::new();
            let read = tokio::time::timeout(HANG, s.read_to_end(&mut got)).await;
            assert!(read.is_ok(), "answered in time");
            let got = String::from_utf8_lossy(&got);
            assert!(got.starts_with("HTTP/1.1 503 Service Unavailable"), "{got}");
        }
        p.stop().await;
    });
}

fn a_head_over_8k_is_refused_400() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let (p, proxy, _) = started(state.path(), &[literal(echo())]).await;
        let big = format!(
            "CONNECT {} HTTP/1.1\r\nX: {}\r\n\r\n",
            literal(echo()),
            "a".repeat(8 * 1024)
        );
        let (status, _) = ask(proxy, &big).await;
        assert!(status.starts_with("HTTP/1.1 400 Bad Request"), "{status}");
        p.stop().await;
    });
}

fn a_quiet_tunnel_outlives_30_s() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let (p, proxy, _) = started(state.path(), &[literal(echo())]).await;
        let mut s = tunnel(proxy, echo()).await;
        ping(&mut s).await;
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(31)).await;
        tokio::time::resume();
        ping(&mut s).await;
        p.stop().await;
    });
}

/// Whether this process holds a socket on `at`, by its own descriptors: a
/// freed port may already be another process's listener.
#[cfg(unix)]
fn holds(at: SocketAddr) -> bool {
    use std::os::fd::FromRawFd;
    std::fs::read_dir("/dev/fd")
        .unwrap()
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
        .any(|fd| {
            // SAFETY: only asked its address, an `Err` from any other kind of descriptor, and never closed here.
            let socket = std::mem::ManuallyDrop::new(unsafe { TcpListener::from_raw_fd(fd) });
            socket.local_addr().is_ok_and(|bound| bound == at)
        })
}

/// Windows has no `/dev/fd`, so there the port is asked.
#[cfg(windows)]
fn holds(at: SocketAddr) -> bool {
    std::net::TcpStream::connect(at).is_ok()
}

fn dropping_the_proxy_closes_its_tunnels() {
    let state = tempfile::tempdir().unwrap();
    block_on(async {
        let (p, proxy, pid) = started(state.path(), &[literal(echo())]).await;
        assert!(holds(proxy), "its listener is open");
        let mut s = tunnel(proxy, echo()).await;
        ping(&mut s).await;
        p.stop().await;
        assert!(!alive::alive(pid), "the process is gone");
        let mut rest = Vec::new();
        let closed = tokio::time::timeout(HANG, s.read_to_end(&mut rest)).await;
        assert!(closed.is_ok(), "the tunnel outlived its proxy");
        assert!(!holds(proxy), "its listener is closed");
    });
}
