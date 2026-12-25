//! One socket per ask: `book` or `trade` of one symbol, redialled with backoff
//! when it drops or goes silent, `Shut` meanwhile. The book is folded here and emitted whole every
//! [`EMIT`] when it changed, since a 1,000-level frame per message is too many
//! rows to build.

use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::json;
use taji_plugin::vendor::book::PriceBook;
use taji_plugin::vendor::brokerage::{DataProduct, reference};
use taji_plugin::vendor::{TickEvent, TickTx, ticks};
use tokio_tungstenite::tungstenite::Message;

use crate::decode::{self, Folded, Frame};

const CONNECT: Duration = Duration::from_secs(10);
/// How often a changed book is emitted.
const EMIT: Duration = Duration::from_millis(100);
/// Kraken's `heartbeat` channel beats about once a second: this long without a
/// frame is a dead socket.
const SILENCE: Duration = Duration::from_secs(30);
const BASE_BACKOFF: Duration = Duration::from_secs(1);
const MAX_BACKOFF: Duration = Duration::from_secs(30);
/// A session this long stayed up: the next drop starts the backoff over.
const STABLE: Duration = Duration::from_secs(60);

/// How a session ended.
enum End {
    /// No consumer is left.
    Gone,
    /// The ask's own end: send it and stop.
    Final(TickEvent),
    /// The socket failed; dial again.
    Dropped(String),
}

/// `product` of `symbol` onto `tx` until the task is aborted or no consumer is left.
pub async fn run(product: DataProduct, symbol: String, tx: TickTx) {
    redialled(crate::URL, product, &symbol, &tx).await;
}

/// [`run`] off the socket at `url`.
async fn redialled(url: &str, product: DataProduct, symbol: &str, tx: &TickTx) {
    let mut attempt = 0u32;
    loop {
        let began = tokio::time::Instant::now();
        match session(url, product, symbol, tx).await {
            End::Gone => return,
            End::Final(event) => {
                let _ = tx.send(event);
                return;
            }
            End::Dropped(why) => {
                attempt = if began.elapsed() >= STABLE {
                    1
                } else {
                    attempt + 1
                };
                let wait = (BASE_BACKOFF * 2u32.saturating_pow(attempt - 1)).min(MAX_BACKOFF);
                log::warn!(
                    "hub: kraken {symbol} {}: {why}; redialling in {wait:?}",
                    product.wire()
                );
                let shut = TickEvent::Shut(format!("reconnecting: {why}"));
                if tx.send(shut).is_err() {
                    return;
                }
                tokio::time::sleep(wait).await;
            }
        }
    }
}

fn channel(product: DataProduct) -> &'static str {
    if product == DataProduct::Depth {
        "book"
    } else {
        "trade"
    }
}

fn request(method: &str, product: DataProduct, symbol: &str) -> Message {
    let mut params = json!({ "channel": channel(product), "symbol": [symbol] });
    if product == DataProduct::Depth && method == "subscribe" {
        params["depth"] = json!(crate::LEVELS);
    }
    Message::text(json!({ "method": method, "params": params }).to_string())
}

async fn session(url: &str, product: DataProduct, symbol: &str, tx: &TickTx) -> End {
    let socket = tokio::time::timeout(CONNECT, tokio_tungstenite::connect_async(url)).await;
    let ws = match socket {
        Ok(Ok((ws, _))) => ws,
        Ok(Err(e)) => return End::Dropped(format!("connect: {e}")),
        Err(_) => return End::Dropped(format!("no connection in {CONNECT:?}")),
    };
    let (mut sink, mut frames) = ws.split();
    if let Err(e) = sink.send(request("subscribe", product, symbol)).await {
        return End::Dropped(format!("subscribe: {e}"));
    }

    let mut book = PriceBook::default();
    let (mut synced, mut changed, mut ts_event) = (false, false, 0i64);
    let mut emit = tokio::time::interval(EMIT);
    emit.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = emit.tick(), if changed && synced => {
                changed = false;
                let now = ticks::now_ns();
                let rows = book.rows(symbol, if ts_event > 0 { ts_event } else { now }, now);
                let event = ticks::batched("kraken book", reference::depth::to_batch(&rows));
                if let Some(event) = event && tx.send(event).is_err() {
                    return End::Gone;
                }
            }
            frame = tokio::time::timeout(SILENCE, frames.next()) => {
                let message = match frame {
                    Err(_) => return End::Dropped(format!("no frame in {SILENCE:?}")),
                    Ok(None) => return End::Dropped("the socket ended".into()),
                    Ok(Some(Err(e))) => return End::Dropped(e.to_string()),
                    Ok(Some(Ok(message))) => message,
                };
                let text = match message {
                    Message::Text(text) => text,
                    Message::Ping(p) => {
                        if let Err(e) = sink.send(Message::Pong(p)).await {
                            return End::Dropped(format!("pong: {e}"));
                        }
                        continue;
                    }
                    Message::Close(c) => return End::Dropped(format!("closed: {c:?}")),
                    _ => continue,
                };
                let Ok(frame) = serde_json::from_str::<Frame>(text.as_str()) else { continue };
                if synced {
                    tx.hear(ticks::now_ns());
                }
                if frame.method == Some("subscribe") && frame.success == Some(false) {
                    let why = format!("kraken: {}", frame.error.unwrap_or("subscribe refused"));
                    let lacks = frame.error.is_some_and(|e| e.to_lowercase().contains("not supported"));
                    return End::Final(if lacks {
                        TickEvent::Refused { status: 404, why }
                    } else {
                        TickEvent::Lapsed(why)
                    });
                }
                let (Some(kind), Some(data)) = (frame.kind, frame.data) else { continue };
                match frame.channel {
                    // Sent before the vendor took the resubscribe: they would only mismatch again.
                    Some("book") if kind == "update" && !synced => {}
                    Some("book") => match decode::fold(&mut book, kind, data) {
                        Folded::Ok(at) => {
                            synced |= kind == "snapshot";
                            changed |= synced;
                            ts_event = at.unwrap_or(ts_event);
                        }
                        Folded::Mismatch => {
                            log::warn!("hub: kraken {symbol} book checksum mismatch; resubscribing");
                            book.clear();
                            (synced, changed) = (false, false);
                            for method in ["unsubscribe", "subscribe"] {
                                if let Err(e) = sink.send(request(method, product, symbol)).await {
                                    return End::Dropped(format!("{method}: {e}"));
                                }
                            }
                        }
                        Folded::Skipped => {}
                    },
                    Some("trade") if kind == "update" => {
                        for event in decode::trades(symbol, data, ticks::now_ns()) {
                            if tx.send(event).is_err() {
                                return End::Gone;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use taji_plugin::vendor::tick_channel;
    use tokio::net::TcpListener;

    fn book(kind: &str, checksum: Option<u64>) -> Message {
        let mut data = json!({"symbol": "BTC/USD", "bids": [{"price": 100.0, "qty": 1.0}],
            "asks": [{"price": 101.0, "qty": 2.0}]});
        if let Some(sum) = checksum {
            data["checksum"] = json!(sum);
        }
        Message::text(json!({"channel": "book", "type": kind, "data": [data]}).to_string())
    }

    /// Updates already in flight when a mismatch resubscribes fold into no book.
    #[tokio::test]
    async fn a_mismatch_resubscribes_once_whatever_is_in_flight() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let vendor = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
            let mut methods = Vec::new();
            let mut take = |m: Message| {
                let v: Value = serde_json::from_str(m.to_text().unwrap()).unwrap();
                methods.push(v["method"].as_str().unwrap().to_string());
            };
            take(ws.next().await.unwrap().unwrap());
            for frame in [
                book("snapshot", None),
                book("update", Some(1)),
                book("update", Some(1)),
                book("update", Some(1)),
            ] {
                ws.send(frame).await.unwrap();
            }
            ws.close(None).await.unwrap();
            while let Some(Ok(m)) = ws.next().await {
                if m.is_text() {
                    take(m);
                }
            }
            methods
        });
        let (tx, _rx) = tick_channel(16);
        let end = session(&url, DataProduct::Depth, "BTC/USD", &tx).await;
        assert!(matches!(end, End::Dropped(_)));
        assert_eq!(
            vendor.await.unwrap(),
            ["subscribe", "unsubscribe", "subscribe"]
        );
    }

    /// Runs a session against a vendor that sends `frames` and idles, until its silence
    /// drops it; what was heard before the quiet, and after.
    async fn heard_after(frames: Vec<Message>) -> (Option<i64>, Option<i64>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let (taken, told) = tokio::sync::oneshot::channel();
        let vendor = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
            ws.next().await;
            for frame in frames {
                ws.send(frame).await.unwrap();
            }
            // Answered only once every frame before it is taken.
            ws.send(Message::Ping("taken".into())).await.unwrap();
            let pong = ws.next().await.unwrap().unwrap();
            assert_eq!(pong, Message::Pong("taken".into()));
            taken.send(()).unwrap();
            while ws.next().await.is_some() {}
        });
        let (tx, rx) = tick_channel(16);
        let session =
            tokio::spawn(async move { session(&url, DataProduct::Depth, "BTC/USD", &tx).await });
        told.await.unwrap();
        let before = rx.heard();
        tokio::time::pause();
        let end = tokio::time::timeout(SILENCE * 3, session)
            .await
            .expect("a silent socket ends the session")
            .unwrap();
        assert!(matches!(end, End::Dropped(_)));
        vendor.abort();
        (before, rx.heard())
    }

    /// A feed that dropped and was redialled says so between the two sessions' prints: what
    /// printed meanwhile is unknown.
    #[tokio::test]
    async fn a_redialled_feed_says_it_broke() {
        // Past this a wait is a hang, not a slow machine.
        let hang = Duration::from_secs(60);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let (tx, mut rows) = tick_channel(8);
        let feed = tokio::spawn(async move {
            redialled(&url, DataProduct::Trades, "BTC/USD", &tx).await;
        });
        let mut heard = Vec::new();
        for price in [101, 102] {
            let dialled = tokio::time::timeout(hang, listener.accept()).await;
            let (tcp, _) = dialled.expect("the feed dials").unwrap();
            let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
            ws.next().await.unwrap().unwrap();
            let print = json!({"channel": "trade", "type": "update", "data": [
                {"symbol": "BTC/USD", "side": "buy", "price": price, "qty": 0.5,
                 "ord_type": "market", "trade_id": price,
                 "timestamp": "2026-12-16T17:00:00.000000Z"}]});
            ws.send(Message::text(print.to_string())).await.unwrap();
            let last = format!("print {price}");
            while heard.last() != Some(&last) {
                let next = tokio::time::timeout(hang, rows.recv()).await;
                heard.push(match next.expect("a frame") {
                    Ok(TickEvent::Trade(print)) => format!("print {}", print.price),
                    Ok(TickEvent::Shut(_)) => "shut".into(),
                    other => format!("{other:?}"),
                });
            }
        }
        feed.abort();
        assert_eq!(heard, ["print 101", "shut", "print 102"]);
    }

    fn heartbeat() -> Message {
        Message::text(json!({"channel": "heartbeat"}).to_string())
    }

    #[tokio::test]
    async fn a_quiet_socket_stops_hearing() {
        let (before, after) = heard_after(vec![book("snapshot", None), heartbeat()]).await;
        assert!(before.is_some());
        assert_eq!(after, before, "no frame, no newer instant");
    }

    #[tokio::test]
    async fn an_unsynced_book_is_not_heard() {
        // An update before any snapshot, and a heartbeat after it, come unsynced.
        let (before, after) = heard_after(vec![book("update", None), heartbeat()]).await;
        assert_eq!((before, after), (None, None));
    }
}
