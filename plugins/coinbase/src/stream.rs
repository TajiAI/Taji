//! One socket per stream: it subscribes its channel and `heartbeats` (which keep an idle
//! subscription open), relays [`Feed`]'s events, sends the book every [`EMIT`] where it
//! changed, and redials a dropped socket with a fresh snapshot, `Shut` meanwhile.

use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use taji_plugin::vendor::{TickEvent, TickTx, ticks};
use tokio_tungstenite::tungstenite::Message;

use crate::feed::{Feed, Step};

pub const URL: &str = "wss://advanced-trade-ws.coinbase.com";

/// How often a changed book is sent: a frame per `level2` message is too many rows to build.
pub const EMIT: Duration = Duration::from_millis(100);

/// `heartbeats` arrive every second; a socket this quiet is half-open.
const SILENT: Duration = Duration::from_secs(10);

const HEARTBEATS: &str = r#"{"type":"subscribe","channel":"heartbeats"}"#;

/// How a session ended.
enum End {
    /// No consumer listens.
    Gone,
    /// The vendor refused the stream before it served a row.
    Refused(String),
    /// The socket dropped; `served` whether it streamed first.
    Dropped { why: String, served: bool },
}

/// `feed`'s stream off `url` into `tx` until no consumer listens or the vendor refuses it.
pub async fn run(url: String, mut feed: Feed, tx: TickTx) {
    let mut attempt = 0u32;
    loop {
        match session(&url, &mut feed, &tx).await {
            End::Gone => return,
            End::Refused(why) => {
                let _ = tx.send(TickEvent::Refused {
                    status: 404,
                    why: format!("coinbase: {why}"),
                });
                return;
            }
            End::Dropped { why, served } => {
                if served {
                    attempt = 0;
                }
                let wait = backoff(attempt);
                attempt = attempt.saturating_add(1);
                log::warn!("hub: coinbase socket dropped ({why}); redialing in {wait:?}");
                let shut = TickEvent::Shut(format!("reconnecting: {why}"));
                if tx.send(shut).is_err() {
                    return;
                }
                tokio::time::sleep(wait).await;
            }
        }
    }
}

/// 1 s doubling to 30 s.
fn backoff(attempt: u32) -> Duration {
    Duration::from_secs(1u64 << attempt.min(5)).min(Duration::from_secs(30))
}

async fn session(url: &str, feed: &mut Feed, tx: &TickTx) -> End {
    let dropped = |why: String, served| End::Dropped { why, served };
    let mut ws = match tokio_tungstenite::connect_async(url).await {
        Ok((ws, _)) => ws,
        Err(e) => return dropped(e.to_string(), false),
    };
    feed.reset();
    for text in [feed.control("subscribe"), HEARTBEATS.to_string()] {
        if let Err(e) = ws.send(Message::text(text)).await {
            return dropped(e.to_string(), false);
        }
    }
    let mut served = false;
    let mut emit = tokio::time::interval(EMIT);
    emit.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    // One timer across passes: `emit` wins a pass every 100 ms, so a per-pass timeout never elapses.
    let silent = tokio::time::sleep(SILENT);
    tokio::pin!(silent);
    loop {
        tokio::select! {
            () = &mut silent => return dropped(format!("silent for {SILENT:?}"), served),
            next = ws.next() => {
                silent.as_mut().reset(tokio::time::Instant::now() + SILENT);
                if feed.synced() {
                    tx.hear(ticks::now_ns());
                }
                let text = match next {
                    Some(Ok(Message::Text(text))) => text,
                    Some(Ok(Message::Close(frame))) => {
                        return dropped(format!("closed: {frame:?}"), served);
                    }
                    Some(Ok(_)) => continue,
                    Some(Err(e)) => return dropped(e.to_string(), served),
                    None => return dropped("closed".into(), served),
                };
                let Ok(msg) = serde_json::from_str(text.as_str()) else {
                    log::warn!("hub: coinbase sent no JSON: {text}");
                    continue;
                };
                match feed.take(&msg, ticks::now_ns()) {
                    Step::Send(events) => {
                        served = true;
                        for event in events {
                            if tx.send(event).is_err() {
                                return End::Gone;
                            }
                        }
                    }
                    Step::Resubscribe => {
                        for text in [feed.control("unsubscribe"), feed.control("subscribe")] {
                            if let Err(e) = ws.send(Message::text(text)).await {
                                return dropped(e.to_string(), served);
                            }
                        }
                    }
                    Step::Error(why) if !served => return End::Refused(why),
                    Step::Error(why) => return dropped(why, served),
                    Step::Nothing => {}
                }
            }
            _ = emit.tick() => {
                if let Some(event) = feed.flush(ticks::now_ns()) {
                    served = true;
                    if tx.send(event).is_err() {
                        return End::Gone;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feed::Channel;
    use serde_json::{Value, json};
    use taji_plugin::vendor::tick_channel;
    use tokio::net::TcpListener;

    /// A socket that subscribes then hears nothing, while `emit` keeps ticking.
    #[tokio::test]
    async fn a_socket_quiet_past_silent_drops() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let (subscribed, heard) = tokio::sync::oneshot::channel();
        let quiet = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
            ws.next().await;
            ws.next().await;
            subscribed.send(()).unwrap();
            while ws.next().await.is_some() {}
        });
        let session = tokio::spawn(async move {
            let mut feed = Feed::new(Channel::Level2, "BTC/USD");
            let (tx, _rx) = tick_channel(16);
            session(&url, &mut feed, &tx).await
        });
        heard.await.unwrap();
        // Virtual time from here: the session's timers jump while the socket idles.
        tokio::time::pause();
        let end = tokio::time::timeout(SILENT * 3, session)
            .await
            .expect("a silent socket ends the session")
            .unwrap();
        assert!(matches!(end, End::Dropped { served: false, .. }));
        quiet.abort();
    }

    /// A vendor that sends `messages` after the two subscribes, says once the session has
    /// taken them, then idles.
    async fn vendor_saying(
        messages: Vec<Value>,
    ) -> (
        String,
        tokio::sync::oneshot::Receiver<()>,
        tokio::task::JoinHandle<()>,
    ) {
        let (taken, told) = tokio::sync::oneshot::channel();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let vendor = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
            ws.next().await;
            ws.next().await;
            for message in messages {
                ws.send(Message::text(message.to_string())).await.unwrap();
            }
            // Answered only once every message before it is taken.
            ws.send(Message::Ping("taken".into())).await.unwrap();
            let pong = ws.next().await.unwrap().unwrap();
            assert_eq!(pong, Message::Pong("taken".into()));
            taken.send(()).unwrap();
            while ws.next().await.is_some() {}
        });
        (url, told, vendor)
    }

    fn l2(seq: u64, kind: &str) -> Value {
        json!({"channel": "l2_data", "timestamp": "2026-12-10T12:00:01.000000001Z",
            "sequence_num": seq,
            "events": [{"type": kind, "product_id": "BTC-USD", "updates": [
                {"side": "bid", "event_time": "2026-12-10T12:00:00.5Z",
                 "price_level": "100", "new_quantity": "1"}]}]})
    }

    fn beat(seq: u64) -> Value {
        json!({"channel": "heartbeats", "sequence_num": seq,
            "events": [{"current_time": "2026-12-10T12:00:02Z", "heartbeat_counter": 9}]})
    }

    /// Runs a session against `messages` until its silence drops it; what it heard, and
    /// what it had heard before the socket went quiet.
    async fn heard_after(messages: Vec<Value>) -> (Option<i64>, Option<i64>) {
        let (url, told, vendor) = vendor_saying(messages).await;
        let (tx, rx) = tick_channel(16);
        let session = tokio::spawn(async move {
            let mut feed = Feed::new(Channel::Level2, "BTC/USD");
            session(&url, &mut feed, &tx).await
        });
        told.await.unwrap();
        let before = rx.heard();
        tokio::time::pause();
        let end = tokio::time::timeout(SILENT * 3, session)
            .await
            .expect("a silent socket ends the session")
            .unwrap();
        assert!(matches!(end, End::Dropped { .. }));
        vendor.abort();
        (before, rx.heard())
    }

    #[tokio::test]
    async fn a_quiet_socket_stops_hearing() {
        let (before, after) = heard_after(vec![l2(1, "snapshot"), beat(2)]).await;
        assert!(before.is_some());
        assert_eq!(after, before, "no message, no newer instant");
    }

    #[tokio::test]
    async fn an_unsynced_book_is_not_heard() {
        // An update before any snapshot is dropped; the heartbeat after it comes unsynced.
        let (before, after) = heard_after(vec![l2(1, "update"), beat(2)]).await;
        assert_eq!((before, after), (None, None));
    }

    /// One Coinbase session on `listener`: subscribed, one BTC/USD print at `price`.
    async fn vendor_printing(
        listener: &TcpListener,
        price: u32,
    ) -> tokio_tungstenite::WebSocketStream<tokio::net::TcpStream> {
        // Past this a wait is a hang, not a slow machine.
        let dialled = tokio::time::timeout(Duration::from_secs(60), listener.accept());
        let (tcp, _) = dialled.await.expect("the feed dials").unwrap();
        let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
        ws.next().await.unwrap().unwrap();
        ws.next().await.unwrap().unwrap();
        let print = json!({"channel": "market_trades",
            "timestamp": "2026-12-10T12:00:01.000000001Z", "sequence_num": 1,
            "events": [{"type": "update", "trades": [
                {"trade_id": price.to_string(), "product_id": "BTC-USD",
                 "price": price.to_string(), "size": "0.004", "side": "BUY",
                 "time": "2026-12-10T12:00:00.25Z"}]}]});
        ws.send(Message::text(print.to_string())).await.unwrap();
        ws
    }

    /// A feed that dropped and was redialled says so between the two sessions' prints: what
    /// printed meanwhile is unknown.
    #[tokio::test]
    async fn a_redialled_feed_says_it_broke() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let (tx, mut rows) = tick_channel(8);
        let feed = tokio::spawn(run(url, Feed::new(Channel::MarketTrades, "BTC/USD"), tx));
        let mut heard = Vec::new();
        for price in [101, 102] {
            let _session = vendor_printing(&listener, price).await;
            let last = format!("print {price}");
            while heard.last() != Some(&last) {
                let next = tokio::time::timeout(Duration::from_secs(60), rows.recv()).await;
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
}
