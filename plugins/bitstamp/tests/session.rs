//! The by-order session and the prints stream over a loopback socket and order
//! book, frames shaped as the docs lay them out, figures made up.

use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_bitstamp::source::Bitstamp;
use taji_plugin::vendor::OrderAction::{Add, Clear, Fill, Gap, Modify};
use taji_plugin::vendor::brokerage::{
    Aggressor, DataProduct, EquitySession, InstrumentClass, Subject,
};
use taji_plugin::vendor::{OrderEvent, Source as _, TickAsk, TickEvent, tick_channel};
use taji_plugin::{Cx, Post};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;

/// Past this a wait is a hang, not a slow machine.
const HANG: Duration = Duration::from_secs(60);

/// Holds tokio's clock still but for `advance`, so no timer races a socket's
/// I/O: a running blocking task keeps a paused clock from jumping to the next
/// timer. It runs until the sender drops, [`HANG`] at most.
fn hold_clock() -> std::sync::mpsc::Sender<()> {
    let (holding, held) = std::sync::mpsc::channel();
    tokio::time::pause();
    tokio::task::spawn_blocking(move || held.recv_timeout(HANG));
    holding
}

fn dec(s: &str) -> Decimal {
    s.parse().unwrap()
}

fn ask(product: DataProduct) -> TickAsk {
    TickAsk {
        class: InstrumentClass::Crypto,
        product,
        asked: "crypto:BTC/USD".parse::<Subject>().unwrap(),
        from: None,
        expiry: None,
        right: None,
        strike_min: None,
        strike_max: None,
        words: Default::default(),
        session: EquitySession::Regular,
    }
}

fn cx() -> Cx {
    Cx::new(taji_bitstamp::ID, Post::new(|_| {}))
}

/// A loopback socket: each connection accepted in turn.
struct Socket(TcpListener);

impl Socket {
    async fn bind() -> Self {
        Self(TcpListener::bind("127.0.0.1:0").await.unwrap())
    }

    fn url(&self) -> String {
        format!("ws://{}", self.0.local_addr().unwrap())
    }

    /// The next connection, once it has sent its `n` subscribes.
    async fn accept(&self, n: usize) -> (WebSocketStream<TcpStream>, Vec<String>) {
        let (tcp, _) = tokio::time::timeout(HANG, self.0.accept())
            .await
            .unwrap()
            .unwrap();
        let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
        let mut channels = Vec::new();
        while channels.len() < n {
            let Some(Ok(Message::Text(text))) = ws.next().await else {
                panic!("a subscribe");
            };
            let sub: Value = serde_json::from_str(text.as_str()).unwrap();
            assert_eq!(sub["event"], "bts:subscribe");
            channels.push(sub["data"]["channel"].as_str().unwrap().to_string());
        }
        (ws, channels)
    }
}

async fn send(ws: &mut WebSocketStream<TcpStream>, msg: Value) {
    ws.send(Message::text(msg.to_string())).await.unwrap();
}

fn acked(channel: &str) -> Value {
    json!({"event": "bts:subscription_succeeded", "channel": channel, "data": {}})
}

/// A loopback REST host: each request answered with the next body sent, or its error status.
async fn order_book() -> (String, mpsc::UnboundedSender<Result<Value, u16>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (bodies, mut next) = mpsc::unbounded_channel::<Result<Value, u16>>();
    tokio::spawn(async move {
        while let Ok((mut tcp, _)) = listener.accept().await {
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                let mut byte = [0u8];
                if tcp.read(&mut byte).await.unwrap_or(0) == 0 {
                    break;
                }
                request.push(byte[0]);
            }
            let head = String::from_utf8_lossy(&request);
            assert!(
                head.starts_with("GET /api/v2/order_book/btcusd/?group=2 "),
                "{head}"
            );
            let Some(answer) = next.recv().await else {
                return;
            };
            let (status, body) = match answer {
                Ok(body) => (200, body.to_string()),
                Err(status) => (status, String::new()),
            };
            let answer = format!(
                "HTTP/1.1 {status} -\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            tcp.write_all(answer.as_bytes()).await.unwrap();
        }
    });
    (base, bodies)
}

/// `microtimestamp` µs.
fn micros(us: i64) -> String {
    (1_700_000_000_000_000 + us).to_string()
}

fn ns(us: i64) -> i64 {
    (1_700_000_000_000_000 + us) * 1_000
}

fn live_order(event: &str, id: u64, order_type: u8, price: &str, amount: &str, us: i64) -> Value {
    json!({"event": event, "channel": "live_orders_btcusd",
        "data": {"id": id, "id_str": id.to_string(), "amount_str": amount,
            "price_str": price, "order_type": order_type, "order_subtype": 0,
            "datetime": "1700000000", "microtimestamp": micros(us)}})
}

fn live_trade(kind: u8, buy: u64, sell: u64, us: i64) -> Value {
    json!({"event": "trade", "channel": "live_trades_btcusd",
        "data": {"id": 5, "id_str": "5", "amount_str": "0.25000000", "price_str": "101.00",
            "type": kind, "timestamp": "1700000000", "microtimestamp": micros(us),
            "buy_order_id": buy, "sell_order_id": sell}})
}

fn book(us: i64) -> Value {
    json!({"timestamp": "1700000000", "microtimestamp": micros(us),
        "bids": [["100.00", "1.00000000", "11"]],
        "asks": [["101.00", "2.00000000", "21"]]})
}

async fn order(rx: &mut mpsc::Receiver<OrderEvent>) -> OrderEvent {
    tokio::time::timeout(HANG, rx.recv())
        .await
        .expect("an order event in time")
        .expect("the session holds the book")
}

type Seen = (
    taji_plugin::vendor::OrderAction,
    u64,
    bool,
    Decimal,
    Decimal,
    bool,
);

fn seen(e: &OrderEvent) -> Seen {
    (e.action, e.order_id, e.bid, e.price, e.size, e.last)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_book_opens_on_its_snapshot_fills_before_its_maker_and_redials_through_a_gap() {
    let socket = Socket::bind().await;
    let (rest, bodies) = order_book().await;
    let bitstamp = Bitstamp::at(socket.url(), rest);
    let (tx, _ticks) = tick_channel(16);
    let (tx, mut orders) = tx.with_orders(64);
    let _task = bitstamp
        .open_ticks(&cx(), &ask(DataProduct::Depth), tx)
        .unwrap();

    let (mut ws, channels) = socket.accept(2).await;
    assert_eq!(channels, ["live_orders_btcusd", "live_trades_btcusd"]);
    // Held before the snapshot: one at its instant (in it already), one newer.
    send(
        &mut ws,
        live_order("order_created", 30, 0, "99.00", "1", 200),
    )
    .await;
    send(
        &mut ws,
        live_order("order_created", 31, 1, "102.00", "3", 201),
    )
    .await;
    for channel in &channels {
        send(&mut ws, acked(channel)).await;
    }
    // Older than every held event: what came between them is in neither, so it is fetched again.
    bodies.send(Ok(book(199))).unwrap();
    bodies.send(Ok(book(200))).unwrap();

    let zero = Decimal::ZERO;
    let mut first = Vec::new();
    for _ in 0..4 {
        first.push(order(&mut orders).await);
    }
    assert_eq!(
        first.iter().map(seen).collect::<Vec<_>>(),
        [
            (Clear, 0, false, zero, zero, false),
            (Add, 11, true, dec("100"), dec("1"), false),
            (Add, 21, false, dec("101"), dec("2"), true),
            (Add, 31, false, dec("102"), dec("3"), true),
        ]
    );
    assert_eq!(
        first.iter().map(|e| e.ts_event).collect::<Vec<_>>(),
        [ns(200), ns(200), ns(200), ns(201)]
    );

    // A taker buy (id 40, never resting) lifts 21: its Fill, then 21's own change.
    send(&mut ws, live_trade(0, 40, 21, 300)).await;
    send(
        &mut ws,
        live_order("order_changed", 21, 1, "101.00", "1.75", 300),
    )
    .await;
    let fill = order(&mut orders).await;
    assert_eq!(
        seen(&fill),
        (Fill, 21, false, dec("101"), dec("0.25"), true)
    );
    assert_eq!(fill.ts_event, ns(300));
    assert_eq!(seen(&order(&mut orders).await).0, Modify);

    // A dropped socket: Gap, then the redial's fresh snapshot.
    ws.close(None).await.unwrap();
    drop(ws);
    let gap = order(&mut orders).await;
    assert_eq!((gap.action, gap.last, gap.ts_event), (Gap, true, ns(300)));
    let (mut ws, channels) = socket.accept(2).await;
    for channel in &channels {
        send(&mut ws, acked(channel)).await;
    }
    bodies.send(Ok(book(400))).unwrap();
    let clear = order(&mut orders).await;
    assert_eq!((clear.action, clear.ts_event), (Clear, ns(400)));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_print_states_its_taker() {
    let socket = Socket::bind().await;
    let bitstamp = Bitstamp::at(socket.url(), "http://127.0.0.1:9".into());
    let (tx, mut ticks) = tick_channel(16);
    let _task = bitstamp
        .open_ticks(&cx(), &ask(DataProduct::Trades), tx)
        .unwrap();
    let (mut ws, channels) = socket.accept(1).await;
    assert_eq!(channels, ["live_trades_btcusd"]);
    send(&mut ws, acked(&channels[0])).await;
    send(&mut ws, live_trade(1, 40, 21, 300)).await;
    let event = tokio::time::timeout(HANG, ticks.recv()).await.unwrap();
    let Ok(TickEvent::Trade(print)) = event else {
        panic!("a print, got {event:?}");
    };
    assert_eq!(
        (
            print.symbol.as_str(),
            print.price,
            print.size,
            print.aggressor
        ),
        (
            "BTC/USD",
            dec("101"),
            Some(dec("0.25")),
            Some(Aggressor::Sell)
        )
    );
    assert_eq!(print.ts_event, Some(ns(300)));
}

/// Prints whose socket dropped and was redialled say so between the two sessions': what
/// printed meanwhile is unknown.
#[tokio::test(flavor = "multi_thread")]
async fn redialled_prints_say_they_broke() {
    let socket = Socket::bind().await;
    let bitstamp = Bitstamp::at(socket.url(), "http://127.0.0.1:9".into());
    let (tx, mut ticks) = tick_channel(16);
    let _task = bitstamp
        .open_ticks(&cx(), &ask(DataProduct::Trades), tx)
        .unwrap();
    let mut heard = Vec::new();
    for at in [300, 400] {
        let (mut ws, channels) = socket.accept(1).await;
        send(&mut ws, acked(&channels[0])).await;
        send(&mut ws, live_trade(1, 40, 21, at)).await;
        let last = format!("print {}", ns(at));
        while heard.last() != Some(&last) {
            let event = tokio::time::timeout(HANG, ticks.recv()).await.unwrap();
            heard.push(match event {
                Ok(TickEvent::Trade(print)) => format!("print {}", print.ts_event.unwrap()),
                Ok(TickEvent::Shut(_)) => "shut".into(),
                other => format!("{other:?}"),
            });
        }
    }
    let print = |at| format!("print {}", ns(at));
    assert_eq!(heard, [print(300), "shut".into(), print(400)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_order_book_the_vendor_does_not_know_is_refused() {
    let socket = Socket::bind().await;
    let (rest, bodies) = order_book().await;
    let bitstamp = Bitstamp::at(socket.url(), rest);
    let (tx, mut ticks) = tick_channel(16);
    let (tx, _orders) = tx.with_orders(64);
    let _task = bitstamp
        .open_ticks(&cx(), &ask(DataProduct::Depth), tx)
        .unwrap();
    let (mut ws, channels) = socket.accept(2).await;
    for channel in &channels {
        send(&mut ws, acked(channel)).await;
    }
    bodies.send(Err(404)).unwrap();
    let event = tokio::time::timeout(HANG, ticks.recv()).await.unwrap();
    assert!(
        matches!(event, Ok(TickEvent::Refused { status: 404, .. })),
        "{event:?}"
    );
}

/// A depth session whose book is whole: the vendor's socket, and the tick receiver whose `heard` it reports.
async fn synced_book() -> (
    WebSocketStream<TcpStream>,
    taji_plugin::vendor::TickRx,
    mpsc::Receiver<OrderEvent>,
    tokio::task::AbortHandle,
) {
    let socket = Socket::bind().await;
    let (rest, bodies) = order_book().await;
    let bitstamp = Bitstamp::at(socket.url(), rest);
    let (tx, ticks) = tick_channel(16);
    let (tx, mut orders) = tx.with_orders(64);
    let task = bitstamp
        .open_ticks(&cx(), &ask(DataProduct::Depth), tx)
        .unwrap();
    let (mut ws, channels) = socket.accept(2).await;
    for channel in &channels {
        send(&mut ws, acked(channel)).await;
    }
    bodies.send(Ok(book(200))).unwrap();
    assert_eq!(order(&mut orders).await.action, Clear);
    for _ in 0..2 {
        order(&mut orders).await;
    }
    send(
        &mut ws,
        live_order("order_created", 32, 0, "98.00", "1", 300),
    )
    .await;
    assert_eq!(order(&mut orders).await.action, Add);
    // Kept open past the session: a redial finds the listener still bound.
    tokio::spawn(async move {
        let _keep = (socket, bodies);
        std::future::pending::<()>().await;
    });
    (ws, ticks, orders, task)
}

#[tokio::test]
async fn a_quiet_book_is_heard_by_its_heartbeat() {
    let (mut ws, ticks, _orders, _task) = synced_book().await;
    let before = ticks.heard();
    tokio::spawn(async move {
        while let Some(Ok(message)) = ws.next().await {
            if message.to_text().is_ok_and(|t| t.contains("bts:heartbeat")) {
                let beat =
                    json!({"event": "bts:heartbeat", "channel": "", "data": {"status": "success"}});
                send(&mut ws, beat).await;
            }
        }
    });
    let _still = hold_clock();
    // Under the held stage's 5 s stale line: a quiet pair is heard every 2 s.
    tokio::time::advance(Duration::from_secs(4)).await;
    let asked = std::time::Instant::now();
    while ticks.heard() <= before {
        assert!(asked.elapsed() < HANG, "no heartbeat heard while quiet");
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn a_silent_socket_stops_hearing_and_redials() {
    let (mut ws, ticks, mut orders, _task) = synced_book().await;
    let before = ticks.heard();
    assert!(before.is_some(), "a synced book's messages are heard");
    tokio::spawn(async move { while ws.next().await.is_some() {} });
    // Virtual time from here: the session's timers jump while the socket idles.
    tokio::time::pause();
    let gap = tokio::time::timeout(Duration::from_secs(5), orders.recv())
        .await
        .expect("a half-open socket redials within 4 s")
        .unwrap();
    assert_eq!(gap.action, Gap);
    assert_eq!(ticks.heard(), before, "no message, no newer instant");
}
