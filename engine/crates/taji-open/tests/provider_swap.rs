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
    let ask = format!("ws://127.0.0.1:{}/ws/market", kernel.port)
        .into_client_request()
        .unwrap();
    let tcp = TcpStream::connect(("127.0.0.1", kernel.port)).unwrap();
    tcp.set_read_timeout(Some(Duration::from_millis(500)))
        .unwrap();
    let (mut socket, _) = tungstenite::client(ask, tcp).unwrap();
    let auth = json!({"type": "auth", "token": kernel.token});
    socket.send(Message::text(auth.to_string())).unwrap();
    let view = kernel.get(&format!("{chart}/view"));
    ask_bars(&mut socket, &view, PANE);
    socket
}

/// The stream of the pane's own bars.
const PANE: &str = "pane";

/// Asks `socket` to stream, as `id`, the bars `view` draws.
fn ask_bars(socket: &mut Socket, view: &Value, id: &str) {
    let mut bars = json!({
        "type": "stream",
        "id": id,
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
    socket.send(Message::text(bars.to_string())).unwrap();
}

/// The headers of the frames of the pane's stream `socket` hears until those
/// of the stream `id` are `enough`.
fn heard(socket: &mut Socket, id: &str, enough: fn(&[Value]) -> bool) -> Vec<Value> {
    let deadline = Instant::now() + kernel::HANG;
    let (mut pane, mut headers) = (Vec::<Value>::new(), Vec::<Value>::new());
    while !enough(&headers) {
        assert!(Instant::now() < deadline, "no load of {id}: {headers:?}");
        match socket.read() {
            Ok(Message::Binary(bytes)) => {
                let n = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
                let header: Value = serde_json::from_slice(&bytes[4..4 + n]).unwrap();
                if header["id"] == PANE {
                    pane.push(header.clone());
                }
                if header["id"] == id {
                    headers.push(header);
                }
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
    pane
}

/// Whether `headers` hold a load afresh: its first history frame, or the
/// status a refused load sends alone. Any other `status` is a field changing
/// (a `prev_close` read after the load), not a load.
fn loaded(headers: &[Value]) -> bool {
    headers.iter().any(|h| begins(h) || refused(h))
}

/// Whether `headers` hold the end of a stream's first load: a refusal, or a
/// `status` after its first history frame. A later load says a `status` only
/// where it changed.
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

/// One open chart: its first load, then a quiet stream. An order preference
/// loads nothing; a data preference and a data switch each load it again, each
/// asked of a stream gone quiet, so no load answers for another. Quiet is no
/// load of it by the first of a second stream of its bars, asked for after:
/// that one joins the pane's, and so waits out any load the pane waits on.
#[test]
fn a_data_preference_or_switch_loads_the_open_chart_again_and_an_order_preference_does_not() {
    let kernel = boot(true);
    let chart = kernel.chart();
    let mut socket = stream(&kernel, &chart);
    heard(&mut socket, PANE, ended);
    let view = kernel.get(&format!("{chart}/view"));
    let quiet = |socket: &mut Socket, joiner: &str, why: &str| {
        ask_bars(socket, &view, joiner);
        let quiet = heard(socket, joiner, ended);
        assert!(!loaded(&quiet), "{why}: {quiet:?}");
    };

    quiet(&mut socket, "first", "a load nothing asked for");
    let (status, body) = kernel.verb(
        "link/prefer",
        &json!({"kind": "orders", "class": "equity", "value": "intelligent"}),
    );
    assert_eq!(status, 200, "{body}");
    quiet(&mut socket, "second", "an order route reloaded the chart");

    let (status, body) = kernel.verb(
        "link/prefer",
        &json!({"kind": "data", "class": "equity", "value": []}),
    );
    assert_eq!(status, 200, "{body}");
    heard(&mut socket, PANE, loaded);

    quiet(&mut socket, "third", "a load nothing asked for");
    let (status, body) = kernel.verb(
        "ui/settings/set",
        &json!({"key": "data.alpaca", "value": false}),
    );
    assert_eq!(status, 200, "{body}");
    heard(&mut socket, PANE, loaded);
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
