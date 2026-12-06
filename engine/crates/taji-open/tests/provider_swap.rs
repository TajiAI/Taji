//! A provider swapped while a chart is open loads that chart again, through
//! the providers as they now stand: its data switched on or off
//! (`ui/settings/set` `data.<provider>`) and a class's data preference
//! (`link/prefer`). A headless kernel on empty dirs, every keyless source off
//! so nothing here reads the network, its one desk on a store this test seeds;
//! and that desk, a fresh install's, on no store.

use std::net::TcpStream;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::{self, Message, client::IntoClientRequest};

const KERNEL: &str = env!("CARGO_BIN_EXE_taji");

mod kernel;
mod seed;

use kernel::Kernel;

/// A kernel on empty dirs, or with `seeded` its chart on [`seed::SYMBOL`] 5m
/// over the seeded store.
fn boot(seeded: bool) -> Kernel {
    let root = tempfile::tempdir().unwrap();
    if seeded {
        seed::lay(&root.path().join("store"));
    }
    Kernel::boot(
        KERNEL.as_ref(),
        root,
        |command| {
            if seeded {
                command
                    .env("TAJI_SYMBOL", format!("equity:{}", seed::SYMBOL))
                    .env("TAJI_TIMEFRAME", "5m");
            }
        },
        |kernel| {
            kernel
                .get("desks")
                .as_array()
                .is_some_and(|d| !d.is_empty())
        },
    )
}

impl Kernel {
    /// The answer's status and its body as JSON; status 0 and null for no answer.
    fn fetch(&self, method: &str, path: &str, body: &str) -> (u16, Value) {
        let (status, body) = self.ask(method, path, body).unwrap_or_default();
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    fn get(&self, node: &str) -> Value {
        self.fetch("GET", &format!("/read/{node}"), "").1
    }

    fn verb(&self, node: &str, body: &Value) -> (u16, Value) {
        self.fetch("POST", &format!("/verb/{node}"), &body.to_string())
    }

    /// The active desk's chart pane, as `desk/<id>/chart/1`.
    fn chart(&self) -> String {
        let desks = self.get("desks");
        let desk = desks
            .as_array()
            .unwrap()
            .iter()
            .find(|desk| desk["active"] == true)
            .unwrap_or_else(|| panic!("no active desk: {desks}"));
        let id = desk["id"].as_str().unwrap();
        format!("desk/{id}/chart/1")
    }
}

type Socket = tungstenite::WebSocket<TcpStream>;

/// `/ws/market` streaming the bars of the pane at `chart`, keyed as the
/// window's pane keys them: its symbol, interval, session and dividends.
fn stream(kernel: &Kernel, chart: &str) -> Socket {
    let view = kernel.get(&format!("{chart}/view"));
    let ask = format!("ws://127.0.0.1:{}/ws/market", kernel.port)
        .into_client_request()
        .unwrap();
    let tcp = TcpStream::connect(("127.0.0.1", kernel.port)).unwrap();
    tcp.set_read_timeout(Some(Duration::from_millis(500)))
        .unwrap();
    let (mut socket, _) = tungstenite::client(ask, tcp).unwrap();
    let mut bars = json!({
        "type": "stream",
        "id": "pane",
        "product": "bars",
        "symbols": [view["symbol"]],
        "timeframe": view["timeframe"],
    });
    if let Some(session) = view["session"].as_str() {
        bars["session"] = session.into();
    }
    if view["adjust_dividends"] == true {
        bars["adjustment"] = "split-dividend-spinoff".into();
    }
    for ask in [json!({"type": "auth", "token": kernel.token}), bars] {
        socket.send(Message::text(ask.to_string())).unwrap();
    }
    socket
}

/// The headers of the frames `socket` hears within `wait`, up to the `status`
/// that ends a load: only a load's absence takes all of `wait`.
fn heard(socket: &mut Socket, wait: Duration) -> Vec<Value> {
    let deadline = Instant::now() + wait;
    let mut headers: Vec<Value> = Vec::new();
    while Instant::now() < deadline && !ended(&headers) {
        match socket.read() {
            Ok(Message::Binary(bytes)) => {
                let n = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
                headers.push(serde_json::from_slice(&bytes[4..4 + n]).unwrap());
            }
            Ok(_) => {}
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(e) => panic!("the socket broke: {e}"),
        }
    }
    headers
}

/// Whether `headers` hold a load afresh: its first history frame, or the
/// status a refused load sends alone. Any other `status` is a field changing
/// (a `prev_close` read after the load), not a load.
fn loaded(headers: &[Value]) -> bool {
    headers.iter().any(|h| begins(h) || refused(h))
}

/// Whether `headers` hold a load's end: a refusal, or a `status` after its
/// first history frame.
fn ended(headers: &[Value]) -> bool {
    headers.iter().any(refused)
        || (headers.iter().position(begins))
            .is_some_and(|i| headers[i..].iter().any(|h| h["type"] == "status"))
}

fn begins(header: &Value) -> bool {
    header["type"] == "rows" && header["load"] == true
}

fn refused(header: &Value) -> bool {
    header["type"] == "status" && !header["error"].is_null()
}

#[test]
fn a_status_change_alone_is_no_load() {
    let changed = json!({"type": "status", "error": null, "prev_close": "430.69"});
    assert!(!loaded(std::slice::from_ref(&changed)));
    assert!(!ended(std::slice::from_ref(&changed)));
    let load = [json!({"type": "rows", "load": true}), changed];
    assert!(loaded(&load) && ended(&load));
    let refusal = json!({"type": "status", "error": "not_served"});
    assert!(loaded(std::slice::from_ref(&refusal)) && ended(&[refusal]));
}

/// The pane's first load, then a quiet stream: nothing new is heard until
/// something asks for it.
fn settled(kernel: &Kernel) -> Socket {
    let mut socket = stream(kernel, &kernel.chart());
    let first = heard(&mut socket, Duration::from_secs(20));
    assert!(loaded(&first), "the pane's first load: {first:?}");
    let quiet = heard(&mut socket, Duration::from_secs(2));
    assert!(!loaded(&quiet), "a load nothing asked for: {quiet:?}");
    socket
}

#[test]
fn a_data_switch_loads_the_open_chart_again() {
    let kernel = boot(true);
    let mut socket = settled(&kernel);
    let (status, body) = kernel.verb(
        "ui/settings/set",
        &json!({"key": "data.alpaca", "value": false}),
    );
    assert_eq!(status, 200, "{body}");
    let after = heard(&mut socket, Duration::from_secs(10));
    assert!(loaded(&after), "no load after the switch: {after:?}");
}

#[test]
fn a_data_preference_loads_the_open_chart_again() {
    let kernel = boot(true);
    let mut socket = settled(&kernel);
    let (status, body) = kernel.verb(
        "link/prefer",
        &json!({"kind": "data", "class": "equity", "value": []}),
    );
    assert_eq!(status, 200, "{body}");
    let after = heard(&mut socket, Duration::from_secs(10));
    assert!(loaded(&after), "no load after the preference: {after:?}");
}

#[test]
fn an_order_preference_leaves_the_open_chart_alone() {
    let kernel = boot(true);
    let mut socket = settled(&kernel);
    let (status, body) = kernel.verb(
        "link/prefer",
        &json!({"kind": "orders", "class": "equity", "value": "intelligent"}),
    );
    assert_eq!(status, 200, "{body}");
    let after = heard(&mut socket, Duration::from_secs(5));
    assert!(
        !loaded(&after),
        "an order route reloaded the chart: {after:?}"
    );
}

/// A fresh install lays one desk and nothing on it: a chart of SPY, daily.
#[test]
fn a_fresh_boot_lays_one_desk_on_spy_daily() {
    let kernel = boot(false);
    let desks = kernel.get("desks");
    assert_eq!(desks.as_array().map(Vec::len), Some(1), "{desks}");
    assert_eq!(desks[0]["notes"], 0, "{desks}");
    let chart = kernel.chart();
    let view = kernel.get(&format!("{chart}/view"));
    assert_eq!(
        (&view["symbol"], &view["timeframe"]),
        (&json!("equity:SPY"), &json!("D")),
        "{view}"
    );
    let annotations = kernel.get(&format!("{chart}/objects"));
    assert_eq!(annotations, json!([]), "{annotations}");
}
