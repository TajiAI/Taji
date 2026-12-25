//! One socket per stream. `depth` holds `live_orders` and `live_trades` on one socket,
//! held until a REST snapshot lands no older than every held event; then it sends `Clear` and the snapshot, the held
//! events newer than it, and the live ones, each trade as a `Fill` of its resting maker
//! (it arrives before the maker's own event: README § A trade against its maker's order
//! event). `trades` holds `live_trades` alone. A dropped socket redials: the prints say
//! `Shut` first; a by-order one sends `Gap` and opens on a fresh snapshot.

use std::collections::HashSet;
use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::DataProduct;
use taji_plugin::vendor::{OrderAction, OrderEvent, TickEvent, TickTx, ticks};
use tokio_tungstenite::tungstenite::Message;

use crate::decode;

/// Where a stream dials: the socket, the REST host and its client.
#[derive(Clone)]
pub struct Vendor {
    pub ws: String,
    pub rest: String,
    pub http: reqwest::Client,
}

/// A socket quiet this long is sent a heartbeat; quiet as long again, it is half-open.
/// Its answer is heard, so a quiet book stays under the held stage's 5 s stale line.
const BEAT: Duration = Duration::from_secs(2);

const HEARTBEAT: &str = r#"{"event":"bts:heartbeat"}"#;

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// How a session ended.
enum End {
    /// No consumer listens.
    Gone,
    /// The vendor refused the stream before it served.
    Refused(String),
    /// The socket dropped; `served` whether it streamed first (a book: whether it was whole).
    Dropped { why: String, served: bool },
}

/// `symbol`'s (`BTC/USD`) `product`, `depth` or `trades`, into `tx` until no
/// consumer listens or the vendor refuses it.
pub async fn run(vendor: Vendor, symbol: String, product: DataProduct, tx: TickTx) {
    let mut attempt = 0u32;
    let mut stamp = 0i64;
    loop {
        let end = if product == DataProduct::Depth {
            orders(&vendor, &symbol, &tx, &mut stamp).await
        } else {
            prints(&vendor.ws, &symbol, &tx).await
        };
        match end {
            End::Gone => return,
            End::Refused(why) => {
                let _ = tx.send(TickEvent::Refused {
                    status: 404,
                    why: format!("bitstamp: {why}"),
                });
                return;
            }
            End::Dropped { why, served } => {
                // `last`: the book as it stands is whole, marked suspect, until
                // the redial's snapshot clears it.
                let gap = OrderEvent {
                    last: true,
                    ..mark(OrderAction::Gap, stamp)
                };
                let gone = if product == DataProduct::Depth {
                    served && tx.order(gap).await.is_err()
                } else {
                    let shut = TickEvent::Shut(format!("reconnecting: {why}"));
                    tx.send(shut).is_err()
                };
                if gone {
                    return;
                }
                if served {
                    attempt = 0;
                }
                let wait = backoff(attempt);
                attempt = attempt.saturating_add(1);
                log::warn!("hub: bitstamp {symbol} socket dropped ({why}); redialing in {wait:?}");
                tokio::time::sleep(wait).await;
            }
        }
    }
}

/// 1 s doubling to 30 s.
fn backoff(attempt: u32) -> Duration {
    Duration::from_secs(1u64 << attempt.min(5)).min(Duration::from_secs(30))
}

fn mark(action: OrderAction, ts_event: i64) -> OrderEvent {
    OrderEvent {
        ts_event,
        action,
        order_id: 0,
        bid: false,
        price: Decimal::ZERO,
        size: Decimal::ZERO,
        last: false,
    }
}

/// One by-order connection; `stamp` the newest event's `ts_event`, its `Gap`'s.
async fn orders(vendor: &Vendor, symbol: &str, tx: &TickTx, stamp: &mut i64) -> End {
    let market = crate::market(symbol);
    let channels = [
        format!("live_orders_{market}"),
        format!("live_trades_{market}"),
    ];
    let mut ws = match dial(&vendor.ws, &channels).await {
        Ok(ws) => ws,
        Err(why) => return End::Dropped { why, served: false },
    };
    let url = crate::order_book_url(&vendor.rest, &market);
    let fetched = || Some(tokio::spawn(snapshot(vendor.http.clone(), url.clone())));
    let mut book = Book::new(symbol);
    let mut acks = 0;
    let mut fetch: Option<tokio::task::JoinHandle<Result<Value, End>>> = None;
    loop {
        let events = tokio::select! {
            body = async { fetch.as_mut().expect("guarded").await }, if fetch.is_some() => {
                fetch = None;
                let dropped = |why: String| End::Dropped { why, served: false };
                let snap = (body.map_err(|e| dropped(e.to_string())).and_then(|body| body))
                    .and_then(|body| decode::snapshot(&body).ok_or_else(|| dropped("an unread order book".into())));
                match snap {
                    Ok(snap) if book.predates(&snap) => {
                        fetch = fetched();
                        continue;
                    }
                    Ok(snap) => book.snapshot(snap),
                    Err(end) => return end,
                }
            }
            msg = next(&mut ws) => {
                let msg = match msg {
                    Ok(msg) => msg,
                    Err(why) => return End::Dropped { why, served: book.whole() },
                };
                if book.whole() {
                    tx.hear(ticks::now_ns());
                }
                if let Some(why) = error(&msg) {
                    return match book.whole() {
                        true => End::Dropped { why, served: true },
                        false => End::Refused(why),
                    };
                }
                if msg["event"] == "bts:subscription_succeeded" {
                    acks += 1;
                    // Every event after the snapshot is held from here.
                    if acks == channels.len() {
                        fetch = fetched();
                    }
                    continue;
                }
                book.take(&msg, ticks::now_ns())
            }
        };
        for event in events {
            *stamp = event.ts_event;
            if tx.order(event).await.is_err() {
                return End::Gone;
            }
        }
    }
}

/// One `trades` connection.
async fn prints(url: &str, symbol: &str, tx: &TickTx) -> End {
    let channel = format!("live_trades_{}", crate::market(symbol));
    let mut ws = match dial(url, &[channel]).await {
        Ok(ws) => ws,
        Err(why) => return End::Dropped { why, served: false },
    };
    let mut served = false;
    loop {
        let msg = match next(&mut ws).await {
            Ok(msg) => msg,
            Err(why) => return End::Dropped { why, served },
        };
        if let Some(why) = error(&msg) {
            return match served {
                true => End::Dropped { why, served },
                false => End::Refused(why),
            };
        }
        if let Some(trade) = decode::trade(&msg, symbol, ticks::now_ns()) {
            served = true;
            if tx.send(TickEvent::Trade(trade.tick)).is_err() {
                return End::Gone;
            }
        }
    }
}

/// The order book at `url`, its body; a 404 is a pair Bitstamp does not list.
async fn snapshot(http: reqwest::Client, url: String) -> Result<Value, End> {
    let dropped = |why: String| End::Dropped { why, served: false };
    let answer = http
        .get(&url)
        .send()
        .await
        .map_err(|e| dropped(e.to_string()))?;
    let status = answer.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        return Err(End::Refused(format!("no order book: {url}")));
    }
    if !status.is_success() {
        return Err(dropped(format!("order book: {status}")));
    }
    answer.json().await.map_err(|e| dropped(e.to_string()))
}

async fn dial(url: &str, channels: &[String]) -> Result<Ws, String> {
    let (mut ws, _) = (tokio_tungstenite::connect_async(url).await).map_err(|e| e.to_string())?;
    for channel in channels {
        let sub = json!({"event": "bts:subscribe", "data": {"channel": channel}});
        (ws.send(Message::text(sub.to_string())).await).map_err(|e| e.to_string())?;
    }
    Ok(ws)
}

/// The socket's next JSON message; `Err` why it is gone.
async fn next(ws: &mut Ws) -> Result<Value, String> {
    let mut beat = false;
    loop {
        let message = match tokio::time::timeout(BEAT, ws.next()).await {
            Err(_) if beat => return Err(format!("silent for {:?}", BEAT * 2)),
            Err(_) => {
                beat = true;
                (ws.send(Message::text(HEARTBEAT)).await).map_err(|e| e.to_string())?;
                continue;
            }
            Ok(None) => return Err("closed".into()),
            Ok(Some(Err(e))) => return Err(e.to_string()),
            Ok(Some(Ok(message))) => message,
        };
        let text = match message {
            Message::Text(text) => text,
            Message::Close(frame) => return Err(format!("closed: {frame:?}")),
            _ => continue,
        };
        let Ok(msg) = serde_json::from_str::<Value>(text.as_str()) else {
            log::warn!("hub: bitstamp sent no JSON: {text}");
            continue;
        };
        if msg["event"] == "bts:request_reconnect" {
            return Err("asked to reconnect".into());
        }
        return Ok(msg);
    }
}

/// A `bts:error` message's words.
fn error(msg: &Value) -> Option<String> {
    (msg["event"] == "bts:error").then(|| {
        msg["data"]["message"]
            .as_str()
            .unwrap_or("an error")
            .to_string()
    })
}

/// One connection's book: events held until the snapshot, then sent as they come.
struct Book {
    symbol: String,
    /// The ids resting now, so a trade names its maker.
    resting: HashSet<u64>,
    /// Until the snapshot: what arrived, in order.
    held: Option<Vec<Held>>,
}

enum Held {
    Order(OrderEvent),
    Trade(decode::Trade),
}

impl Held {
    fn ts_event(&self) -> i64 {
        match self {
            Self::Order(event) => event.ts_event,
            Self::Trade(trade) => trade.tick.ts_event.unwrap_or_default(),
        }
    }
}

impl Book {
    fn new(symbol: &str) -> Self {
        Self {
            symbol: symbol.to_string(),
            resting: HashSet::new(),
            held: Some(Vec::new()),
        }
    }

    fn whole(&self) -> bool {
        self.held.is_none()
    }

    /// One socket message taken at `now`: its events to send, none while held.
    fn take(&mut self, msg: &Value, now: i64) -> Vec<OrderEvent> {
        let held = if let Some(event) = decode::order(msg) {
            Held::Order(OrderEvent {
                last: true,
                ..event
            })
        } else if let Some(trade) = decode::trade(msg, &self.symbol, now) {
            Held::Trade(trade)
        } else {
            return Vec::new();
        };
        match &mut self.held {
            Some(held_so_far) => {
                held_so_far.push(held);
                Vec::new()
            }
            None => self.apply(held).into_iter().collect(),
        }
    }

    /// Whether `snap` may predate the subscription: every event held is newer.
    /// The REST book lags the socket (README § The order book's lag), so the
    /// events between it and the first held one would be lost.
    fn predates(&self, snap: &decode::Snapshot) -> bool {
        (self.held.as_deref()).is_some_and(|held| {
            !held.is_empty() && held.iter().all(|e| e.ts_event() > snap.ts_event)
        })
    }

    /// The snapshot's events, then those held newer than it: it holds every
    /// event at or before its `microtimestamp` (README § The snapshot against `live_orders`).
    fn snapshot(&mut self, snap: decode::Snapshot) -> Vec<OrderEvent> {
        self.resting = (snap.events.iter())
            .filter(|e| e.action == OrderAction::Add)
            .map(|e| e.order_id)
            .collect();
        let mut events = snap.events;
        for held in self.held.take().unwrap_or_default() {
            if held.ts_event() > snap.ts_event {
                events.extend(self.apply(held));
            }
        }
        events
    }

    fn apply(&mut self, held: Held) -> Option<OrderEvent> {
        match held {
            Held::Order(event) => {
                if event.action == OrderAction::Remove {
                    self.resting.remove(&event.order_id);
                } else {
                    self.resting.insert(event.order_id);
                }
                Some(event)
            }
            Held::Trade(trade) => self.fill(&trade),
        }
    }

    /// `trade`'s `Fill` of the one of its orders resting; none where both or neither rest.
    fn fill(&self, trade: &decode::Trade) -> Option<OrderEvent> {
        let (order_id, bid) = match (
            self.resting.contains(&trade.buy_order_id),
            self.resting.contains(&trade.sell_order_id),
        ) {
            (true, false) => (trade.buy_order_id, true),
            (false, true) => (trade.sell_order_id, false),
            _ => return None,
        };
        Some(OrderEvent {
            ts_event: trade.tick.ts_event?,
            action: OrderAction::Fill,
            order_id,
            bid,
            price: trade.tick.price,
            size: trade.tick.size?,
            last: true,
        })
    }
}
