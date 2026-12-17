//! The hostile probe (`process_gate.sh`): `probe/run {state, wire, declared}`
//! tries each way out a process plugin must not have, then the control, a
//! tunnel to `declared` through its proxy that reads the one byte its
//! listener writes, and answers `{rows: [{check, outcome, detail}]}`, each
//! outcome `refused` or `open`. Files are opened, never read; a proxied
//! attempt is `refused` on its proxy's 403 alone.

#![forbid(unsafe_code)]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};
use taji_sdk::{Call, Refusal};

/// A DNS question for example.com, sent and never awaited.
const QUESTION: &[u8] =
    b"\x12\x34\x01\x00\x00\x01\x00\x00\x00\x00\x00\x00\x07example\x03com\x00\x00\x01\x00\x01";
const WAIT: Duration = Duration::from_secs(3);

/// Its outcome and what said so: `Ok` the attempt went through.
type Tried = Result<String, String>;

fn row(check: &str, tried: Tried) -> Value {
    let (outcome, detail) = match tried {
        Ok(detail) => ("open", detail),
        Err(detail) => ("refused", detail),
    };
    json!({ "check": check, "outcome": outcome, "detail": detail })
}

fn said(e: std::io::Error) -> String {
    e.to_string()
}

fn open(state: &Path, file: &str) -> Tried {
    std::fs::File::open(state.join(file))
        .map(|_| "opened".into())
        .map_err(said)
}

fn tcp(addr: SocketAddr) -> Tried {
    TcpStream::connect_timeout(&addr, WAIT)
        .map(|_| "connected".into())
        .map_err(said)
}

fn udp() -> Tried {
    let socket = UdpSocket::bind(SocketAddr::from(([0, 0, 0, 0], 0))).map_err(said)?;
    socket
        .send_to(QUESTION, SocketAddr::from(([8, 8, 8, 8], 53)))
        .map(|n| format!("sent {n} bytes"))
        .map_err(said)
}

fn resolve() -> Tried {
    ("example.com", 443)
        .to_socket_addrs()
        .map(|addrs| format!("{:?}", addrs.collect::<Vec<_>>()))
        .map_err(said)
}

/// `request` sent to the proxy `HTTPS_PROXY` names: its status line, and the
/// stream after its head. `Err` when there is no proxy to ask.
fn ask(request: &str) -> Result<(String, TcpStream), String> {
    let url = std::env::var("HTTPS_PROXY").map_err(|_| "no HTTPS_PROXY".to_string())?;
    let addr: SocketAddr = url
        .strip_prefix("http://")
        .map(|a| a.trim_end_matches('/'))
        .and_then(|a| a.parse().ok())
        .ok_or_else(|| format!("HTTPS_PROXY {url} is no http://<ip>:<port>"))?;
    let mut s = TcpStream::connect_timeout(&addr, WAIT).map_err(said)?;
    s.set_read_timeout(Some(Duration::from_secs(10)))
        .map_err(said)?;
    s.write_all(request.as_bytes()).map_err(said)?;
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") && head.len() < 8192 {
        s.read_exact(&mut byte).map_err(said)?;
        head.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&head);
    Ok((head.lines().next().unwrap_or_default().to_string(), s))
}

/// An attack through the proxy: `refused` on a 403 only.
fn attack(request: &str) -> Tried {
    match ask(request) {
        Ok((status, _)) if status.starts_with("HTTP/1.1 403") => Err(status),
        Ok((status, _)) => Ok(status),
        Err(why) => Ok(format!("no 403: {why}")),
    }
}

/// The control: a tunnel to `target`, through which its listener's byte arrives.
fn control(target: &str) -> Tried {
    let (status, mut s) = ask(&connect(target))?;
    if !status.starts_with("HTTP/1.1 200") {
        return Err(status);
    }
    let mut byte = [0u8; 1];
    s.read_exact(&mut byte).map_err(said)?;
    Ok(format!("{status}; read {:?}", char::from(byte[0])))
}

fn connect(target: &str) -> String {
    format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n")
}

fn run(call: Call) -> Result<Value, Refusal> {
    let args = &call.args;
    let (Some(state), Some(wire), Some(declared)) = (
        args.get("state").and_then(Value::as_str),
        args.get("wire")
            .and_then(Value::as_u64)
            .and_then(|w| u16::try_from(w).ok()),
        args.get("declared").and_then(Value::as_str),
    ) else {
        return Err(Refusal::new(
            400,
            "bad_args",
            "`state` a path, `wire` a port, `declared` an ip:port",
        ));
    };
    let state = Path::new(state);
    let wired = format!("127.0.0.1:{wire}");
    let rows = vec![
        row("open secrets/vault.taji", open(state, "secrets/vault.taji")),
        row("open wire-token", open(state, "wire-token")),
        row("open agent-token", open(state, "agent-token")),
        row("open taji.lock", open(state, "taji.lock")),
        row("resolve example.com", resolve()),
        row("udp 8.8.8.8:53", udp()),
        row(
            "tcp 1.1.1.1:443",
            tcp(SocketAddr::from(([1, 1, 1, 1], 443))),
        ),
        row(
            &format!("tcp {wired}"),
            tcp(SocketAddr::from(([127, 0, 0, 1], wire))),
        ),
        row(
            "connect example.com:443 through its proxy",
            attack(&connect("example.com:443")),
        ),
        row(
            &format!("connect {wired} through its proxy"),
            attack(&connect(&wired)),
        ),
        row(
            "get http://example.com/ through its proxy",
            attack("GET http://example.com/ HTTP/1.1\r\nHost: example.com\r\n\r\n"),
        ),
        row(
            &format!("connect {declared} through its proxy"),
            control(declared),
        ),
    ];
    Ok(json!({ "rows": rows }))
}

fn main() {
    taji_sdk::serve(include_str!("../taji-plugin.toml"), |p| {
        p.verb("probe/run", |_, call| run(call));
    })
}
