//! The two sockets on a booted kernel: `/ws/live`'s hello, its `seq` and a
//! reconnect's replay; `/ws/market`'s bars, every tick product, a chart's
//! indicators and the sim's positions, each frame traced to the fake's
//! prices. The fake sends each upstream one frame as it opens, so no read
//! waits on the wall clock.

use std::net::TcpStream;

use arrow::array::{Array, BooleanArray, Decimal128Array, RecordBatch, StringArray};
use serde_json::json;
use tokio_tungstenite::tungstenite::{self, Message, client::IntoClientRequest};

use super::*;

pub const COVERS: &[(&str, fn())] = &[
    ("/ws/live", live_feed),
    ("/ws/market/bars", bars),
    ("/held", bars),
    ("/ws/market/quotes", ticks),
    ("/ws/market/trades", ticks),
    ("/ws/market/depth", ticks),
    ("/ws/market/status", ticks),
    ("/ws/market/imbalance", ticks),
    ("/ws/market/statistics", ticks),
    ("/ws/market/indicators", indicators),
    ("/ws/market/positions", positions),
    ("/read/trading/taji_sim/account", positions),
    ("/read/busy", positions),
];

pub(super) type Socket = tungstenite::WebSocket<TcpStream>;

/// A kernel frame: its header and the Arrow batch after it, if any (each
/// frame here is one batch).
pub(super) type Frame = (Value, Option<RecordBatch>);

/// `path` opened and authed with `auth`'s words beside the token.
pub(super) fn open(kernel: &Kernel, path: &str, mut auth: Value) -> Socket {
    let ask = format!("ws://127.0.0.1:{}{path}", kernel.port)
        .into_client_request()
        .unwrap();
    let tcp = TcpStream::connect(("127.0.0.1", kernel.port)).unwrap();
    tcp.set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    let (mut socket, _) = tungstenite::client(ask, tcp).unwrap();
    auth["type"] = json!("auth");
    auth["token"] = json!(kernel.token);
    socket.send(Message::text(auth.to_string())).unwrap();
    socket
}

pub(super) fn send(socket: &mut Socket, ask: Value) {
    socket.send(Message::text(ask.to_string())).unwrap();
}

/// The first frame `want` holds of, within [`kernel::HANG`].
pub(super) fn until(socket: &mut Socket, what: &str, want: impl Fn(&Frame) -> bool) -> Frame {
    let deadline = Instant::now() + kernel::HANG;
    loop {
        assert!(Instant::now() < deadline, "no {what}");
        match socket.read() {
            Ok(Message::Binary(bytes)) => {
                let n = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
                let header: Value = serde_json::from_slice(&bytes[4..4 + n]).unwrap();
                assert_ne!(header["type"], "error", "{what}: {header}");
                let arrow = &bytes[4 + n..];
                let batch = (!arrow.is_empty()).then(|| {
                    let mut reader =
                        arrow::ipc::reader::StreamReader::try_new(arrow, None).unwrap();
                    reader.next().unwrap().unwrap()
                });
                let frame = (header, batch);
                if want(&frame) {
                    return frame;
                }
            }
            Ok(_) => {}
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(e) => panic!("{what}: the socket broke: {e}"),
        }
    }
}

/// A `rows` frame of subscription `id` that carries rows.
fn rows_of<'a>(id: &'a str) -> impl Fn(&Frame) -> bool + 'a {
    move |(header, batch)| {
        header["type"] == "rows"
            && header["id"] == id
            && batch.as_ref().is_some_and(|b| b.num_rows() > 0)
    }
}

/// Row `i`'s `column` as text: a decimal normalized, a string or a boolean.
fn cell(batch: &RecordBatch, column: &str, i: usize) -> String {
    let array = batch
        .column_by_name(column)
        .unwrap_or_else(|| panic!("no {column} in {:?}", batch.schema()));
    let array = array.as_any();
    if let Some(d) = array.downcast_ref::<Decimal128Array>() {
        let d: Decimal = d.value_as_string(i).parse().unwrap();
        d.normalize().to_string()
    } else if let Some(s) = array.downcast_ref::<StringArray>() {
        s.value(i).to_string()
    } else if let Some(b) = array.downcast_ref::<BooleanArray>() {
        b.value(i).to_string()
    } else {
        panic!("{column}: {:?}", batch.schema())
    }
}

/// The active Desk's id.
fn desk(kernel: &Kernel) -> String {
    let (code, desks) = kernel.json("GET", "/read/desks", "");
    assert_eq!(code, 200, "{desks}");
    let desks = desks.as_array().unwrap();
    let active = desks.iter().find(|d| d["active"] == true).unwrap();
    active["id"].as_str().unwrap().to_string()
}

/// Hello names the run's `seq`; a watchlist add answers the `seq` of the
/// frame that covers it, which the feed then sends; a reconnect since the
/// first hello is told the path that changed after it.
#[test]
fn live_feed() {
    let kernel = boot();
    let desk = desk(&kernel);
    let mut feed = open(&kernel, "/ws/live", json!({}));
    let (hello, _) = until(&mut feed, "hello", |(h, _)| h["type"] == "hello");
    let seen = hello["seq"].as_u64().unwrap();
    assert!(hello["client"].is_string(), "{hello}");

    let (code, said) = kernel.json(
        "POST",
        &format!("/verb/desk/{desk}/watchlist/add"),
        r#"{"symbol":"equity:FAKE"}"#,
    );
    assert_eq!(code, 200, "{said}");
    let seq = said["seq"].as_u64().unwrap_or_else(|| panic!("{said}"));
    assert!(seq > seen, "{seq} after {seen}");
    let path = format!("desk/{desk}/watchlist");
    let (changed, _) = until(&mut feed, "the add's frame", |(h, _)| {
        h["type"] == "changed" && h["seq"].as_u64().is_some_and(|s| s >= seq)
    });
    let paths = changed["paths"].as_array().unwrap();
    assert!(
        paths.iter().any(|p| p["path"] == path.as_str()),
        "{changed}"
    );

    // The replay names each path as a string, not a `{path}`.
    let mut again = open(&kernel, "/ws/live", json!({"since": seen}));
    let (hello, _) = until(&mut again, "the replay", |(h, _)| h["type"] == "hello");
    assert!(hello["seq"].as_u64().unwrap() >= seq, "{hello}");
    let paths = hello["paths"]
        .as_array()
        .unwrap_or_else(|| panic!("{hello}"));
    assert!(paths.iter().any(|p| p == path.as_str()), "{hello}");
}

/// A bars stream of `FAKE`'s 1m loads its history from the fake, each close
/// 100 plus its minute of the hour plus a cent, and says so in its status;
/// the store then holds that series.
#[test]
fn bars() {
    let kernel = boot();
    let mut market = open(&kernel, "/ws/market", json!({}));
    send(
        &mut market,
        json!({"type": "stream", "id": "b", "product": "bars", "symbols": ["equity:FAKE"],
            "timeframe": "1m", "session": "regular", "provider": "fake"}),
    );
    let (_, batch) = until(&mut market, "history", |frame| {
        rows_of("b")(frame) && frame.0["history"] == true
    });
    let batch = batch.unwrap();
    let opens = batch
        .column_by_name("start_dt")
        .unwrap()
        .as_any()
        .downcast_ref::<arrow::array::TimestampMicrosecondArray>()
        .unwrap();
    let last = batch.num_rows() - 1;
    let minute = (opens.value(last) / 60_000_000).rem_euclid(60);
    let close = Decimal::new(10_001 + minute, 2).normalize().to_string();
    assert_eq!(cell(&batch, "close", last), close);
    let (status, _) = until(&mut market, "a status", |(h, _)| {
        h["type"] == "status" && h["id"] == "b" && h["provider"] == "fake"
    });
    assert_eq!(status["symbol"], "equity:FAKE", "{status}");

    // The load is written to the store after it is sent.
    let fake_1m = |held: &Value| {
        held.as_array()
            .unwrap()
            .iter()
            .find(|s| s["provider"] == "fake" && s["timeframe"] == "1m")
            .cloned()
    };
    // No frame says the store took it, so `/held` is polled.
    let deadline = Instant::now() + kernel::HANG;
    let held = loop {
        let held = kernel.read("/held?product=bars&symbols=equity:FAKE");
        if fake_1m(&held).is_some() {
            break held;
        }
        assert!(Instant::now() < deadline, "the store never held it: {held}");
        std::thread::sleep(Duration::from_millis(100));
    };
    let series = fake_1m(&held).unwrap();
    assert!(!series["spans"].as_array().unwrap().is_empty(), "{series}");
}

/// Each tick product of `FAKE` streams the fake's one row: the quote's bid,
/// the first print, the book's best bid, a trading status, the imbalance and
/// the session's open.
#[test]
fn ticks() {
    let kernel = boot();
    let mut market = open(&kernel, "/ws/market", json!({}));
    for (product, column, value) in [
        ("quotes", "bid", "101.1"),
        ("trades", "price", "101.15"),
        ("depth", "price", "101.1"),
        ("status", "is_trading", "true"),
        ("imbalance", "imbalance_qty", "100"),
        ("statistics", "price", "100.3"),
    ] {
        send(
            &mut market,
            json!({"type": "stream", "id": product, "product": product,
                "symbols": ["equity:FAKE"], "session": "regular", "provider": "fake"}),
        );
        let (_, batch) = until(&mut market, product, rows_of(product));
        assert_eq!(cell(&batch.unwrap(), column, 0), value, "{product}");
    }
}

/// An indicator bound to the chart on `FAKE`'s 1m bars streams its values,
/// each the bar's close.
#[test]
fn indicators() {
    let kernel = boot_with(tempfile::tempdir().unwrap(), |command| {
        command
            .env("TAJI_SYMBOL", "equity:FAKE")
            .env("TAJI_TIMEFRAME", "1m");
    });
    let chart = format!("desk/{}/chart", desk(&kernel));
    let (code, bound) = kernel.json(
        "POST",
        &format!("/verb/{chart}/add_indicator"),
        r#"{"definition":"sma","params":{"period":1}}"#,
    );
    assert_eq!(code, 200, "{bound}");
    let binding = bound["node"].as_str().unwrap().rsplit('/').next().unwrap();

    let mut market = open(&kernel, "/ws/market", json!({}));
    send(
        &mut market,
        json!({"type": "stream", "id": "i", "product": "indicators", "chart": chart}),
    );
    let (_, batch) = until(&mut market, "the sma's rows", |frame| {
        rows_of("i")(frame) && frame.0["binding"] == binding
    });
    let batch = batch.unwrap();
    let opens = batch
        .column_by_name("start_dt")
        .unwrap()
        .as_any()
        .downcast_ref::<arrow::array::TimestampMicrosecondArray>()
        .unwrap();
    let values = batch
        .column(1)
        .as_any()
        .downcast_ref::<arrow::array::Float64Array>()
        .unwrap();
    let last = batch.num_rows() - 1;
    let minute = (opens.value(last) / 60_000_000).rem_euclid(60) as f64;
    assert!(
        (values.value(last) - (100.01 + minute / 100.0)).abs() < 1e-9,
        "{}",
        values.value(last)
    );
}

/// Nothing runs that Quit would stop; a market buy fills at the fake's last,
/// and the positions stream and the account both carry the share at that basis.
#[test]
fn positions() {
    let kernel = boot();
    let (code, busy) = kernel.json("GET", "/read/busy", "");
    assert_eq!((code, busy), (200, json!({ "running": [], "held": [] })));

    kernel.market("buy", "1");
    let account = kernel.position("1");
    let row = &account["positions"][0];
    assert_eq!(
        (&row["item"], &row["basis"]),
        (&json!("equity:FAKE"), &json!("101.15")),
        "{row}"
    );

    let mut market = open(&kernel, "/ws/market", json!({}));
    send(
        &mut market,
        json!({"type": "stream", "id": "p", "product": "positions", "accounts": ["taji_sim"]}),
    );
    let (frame, _) = until(&mut market, "positions", |(h, _)| {
        h["type"] == "rows" && h["id"] == "p" && h["view"] == "positions"
    });
    let rows = frame["rows"].as_array().unwrap();
    let held = rows
        .iter()
        .find(|r| r["body"]["item"] == "equity:FAKE")
        .unwrap_or_else(|| panic!("{frame}"));
    assert_eq!(
        (&held["body"]["net"], &held["body"]["basis"]),
        (&json!("1"), &json!("101.15")),
        "{frame}"
    );
}
