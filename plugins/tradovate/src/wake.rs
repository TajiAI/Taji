//! The user-sync socket: `authorize`, `user/syncrequest` for one account and
//! the entity types reconcile reads, then one wake per `props` frame of those
//! types. It carries nothing else; reconcile reads the REST book. The
//! server's `h` heartbeat keeps a quiet socket inside the read deadline.

use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, Stream, StreamExt};
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::egress::Frame;
use tokio::sync::broadcast;
use tokio_tungstenite::tungstenite::{self, Message};

use crate::{ACCESS_TOKEN, Session};

const HEARTBEAT: Duration = Duration::from_millis(2500);
const BACKOFF_MIN: Duration = Duration::from_secs(1);
const BACKOFF_MAX: Duration = Duration::from_secs(60);
/// `user/syncrequest` is 300 an hour per /24: one every 12 s at most.
const SYNC_FLOOR: Duration = Duration::from_secs(12);
/// No frame (a heartbeat counts) in this long and the socket is redialled.
const READ_DEADLINE: Duration = Duration::from_secs(30);

/// What reconcile reads. The venue sends every type when none are named, and
/// takes `entityTypes` with `accounts`, not `users`. No `splitResponses`: the
/// page asks it of a B2B vendor, and Taji is not one.
const ENTITY_TYPES: [&str; 10] = [
    "order",
    "orderVersion",
    "fill",
    "position",
    "executionReport",
    "command",
    "orderStrategy",
    "orderStrategyLink",
    "cashBalance",
    "accountRiskStatus",
];

/// One `()` per sync answer (so a reconnect wakes once) and per `props`
/// event on `account`, until the receiver is dropped.
pub fn wake(session: Arc<Session>, url: String, account: i64) -> broadcast::Receiver<()> {
    wake_within(session, url, account, READ_DEADLINE, SYNC_FLOOR)
}

/// [`wake`] with its read deadline and its redial floor after a sync.
fn wake_within(
    session: Arc<Session>,
    url: String,
    account: i64,
    deadline: Duration,
    floor: Duration,
) -> broadcast::Receiver<()> {
    let (tx, rx) = broadcast::channel(64);
    tokio::spawn(async move {
        let mut backoff = BACKOFF_MIN;
        let redial = async {
            let mut ticket = None;
            loop {
                let ended = sync(&session, &url, account, &tx, deadline, ticket).await;
                if ended.synced {
                    backoff = floor;
                }
                ticket = ended.ticket;
                let wait = backoff.max(ended.wait);
                log::warn!(
                    "tradovate sync socket dropped ({}); redial in {wait:?}",
                    ended.why
                );
                tokio::time::sleep(wait).await;
                backoff = (backoff * 2).min(BACKOFF_MAX);
            }
        };
        tokio::select! {
            biased;
            () = tx.closed() => {}
            () = redial => {}
        }
    });
    rx
}

/// How one connection ended: whether it synced, why it ended, the least wait
/// before the next (a penalty's `p-time`, a spent budget's), and the ticket
/// a penalised sync is asked again with.
struct Ended {
    synced: bool,
    why: String,
    wait: Duration,
    ticket: Option<Value>,
}

/// The socket's next frame, any kind, `heard` moved to it; `Err` once none
/// came within `deadline` of the last.
async fn next_frame(
    socket: &mut (impl Stream<Item = tungstenite::Result<Message>> + Unpin),
    heard: &mut tokio::time::Instant,
    deadline: Duration,
) -> Result<Message, String> {
    let frame = tokio::time::timeout_at(*heard + deadline, socket.next())
        .await
        .map_err(|_| format!("no frame in {deadline:?}"))?;
    *heard = tokio::time::Instant::now();
    frame.ok_or("closed")?.map_err(|e| e.to_string())
}

/// One connection until it drops; its sync request carries `ticket`.
async fn sync(
    session: &Session,
    url: &str,
    account: i64,
    tx: &broadcast::Sender<()>,
    deadline: Duration,
    mut ticket: Option<Value>,
) -> Ended {
    let (mut synced, mut wait, mut penalised) = (false, Duration::ZERO, None);
    let why: Result<(), String> = async {
        // A live token: `authorize` sends it.
        session.user_id().await.map_err(|e| e.to_string())?;
        let mut socket = session
            .login()
            .dial(url, None)
            .await
            .map_err(|e| e.to_string())?;
        let mut beat = tokio::time::interval_at(tokio::time::Instant::now() + HEARTBEAT, HEARTBEAT);
        let mut heard = tokio::time::Instant::now();
        // The token leaves only as the login's own auth frame, so the socket
        // is read whole until the server's `o` asks for it.
        loop {
            let text = match next_frame(socket.ws(), &mut heard, deadline).await? {
                Message::Text(text) => text,
                Message::Close(_) => return Err("closed".to_string()),
                _ => continue,
            };
            match text.as_bytes().first() {
                Some(b'o') => break,
                Some(b'c') => return Err(format!("closed {}", &text[1..])),
                _ => {}
            }
        }
        let authorize = format!("authorize\n0\n\n{}", session.login().secret(ACCESS_TOKEN));
        socket
            .authenticate(Frame::Text(authorize))
            .await
            .map_err(|e| e.to_string())?;
        let (mut sink, mut stream) = socket.into_ws().split();
        loop {
            let frame = tokio::select! {
                _ = beat.tick() => {
                    sink.send(Message::text("[]")).await.map_err(|e| e.to_string())?;
                    continue;
                }
                frame = next_frame(&mut stream, &mut heard, deadline) => frame?,
            };
            let text = match frame {
                Message::Text(text) => text,
                Message::Close(_) => return Err("closed".to_string()),
                _ => continue,
            };
            let reply = match text.as_bytes().first() {
                Some(b'c') => return Err(format!("closed {}", &text[1..])),
                Some(b'a') => {
                    let items: Vec<Value> = serde_json::from_str(&text[1..]).unwrap_or_default();
                    let mut reply = None;
                    for item in items {
                        if let Some(i) = item["i"].as_i64()
                            && let Some(penalty) = item["d"].get("p-ticket")
                        {
                            wait = Duration::from_secs(item["d"]["p-time"].as_u64().unwrap_or(0));
                            if i == 1 {
                                penalised = Some(penalty.clone());
                            }
                            return Err(format!("request {i} penalised, not handled"));
                        }
                        match (item["i"].as_i64(), item["s"].as_i64()) {
                            (Some(0), Some(200)) => {
                                session.admit_sync().map_err(|e| {
                                    wait = Duration::from_secs(e.wait_secs().unwrap_or(0));
                                    e.to_string()
                                })?;
                                let mut body =
                                    json!({"accounts": [account], "entityTypes": ENTITY_TYPES});
                                if let Some(ticket) = ticket.take() {
                                    body["p-ticket"] = ticket;
                                }
                                reply = Some(format!("user/syncrequest\n1\n\n{body}"));
                            }
                            (Some(1), Some(200)) => {
                                synced = true;
                                let _ = tx.send(());
                            }
                            (Some(i @ (0 | 1)), status) => {
                                if status == Some(429) {
                                    session.hold();
                                }
                                return Err(format!("request {i} answered {status:?}"));
                            }
                            _ if item["e"] == "props"
                                && (item["d"]["entityType"].as_str())
                                    .is_some_and(|t| ENTITY_TYPES.contains(&t)) =>
                            {
                                let _ = tx.send(());
                            }
                            _ => {}
                        }
                    }
                    reply
                }
                _ => None,
            };
            if let Some(reply) = reply {
                sink.send(Message::text(reply))
                    .await
                    .map_err(|e| e.to_string())?;
            }
        }
    }
    .await;
    Ended {
        synced,
        why: why.err().unwrap_or_default(),
        wait,
        // A ticket this connection never sent rides to the next.
        ticket: penalised.or(ticket),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::tests::session_on;
    use tokio::net::{TcpListener, TcpStream};
    use tokio::time::advance;
    use wiremock::MockServer;

    /// A wait ends on an event; this only ends a hang.
    const HANG: Duration = Duration::from_secs(60);
    const MS: Duration = Duration::from_millis(1);

    /// Holds tokio's clock still but for `advance`, so no timer races a socket's I/O: a running blocking task keeps a
    /// paused clock from jumping to the next timer. It runs until the sender drops, [`HANG`] at most.
    fn hold_clock() -> std::sync::mpsc::Sender<()> {
        let (holding, held) = std::sync::mpsc::channel();
        tokio::time::pause();
        tokio::task::spawn_blocking(move || held.recv_timeout(HANG));
        holding
    }

    /// Lets every task that can run without I/O run.
    async fn settle() {
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
    }

    /// The client, asleep since its last connection, dials once `wait` is out on the held clock and no sooner: a
    /// connection made a millisecond before is the next one accepted.
    async fn dials_after(wait: Duration, listener: &TcpListener) {
        advance(wait - MS).await;
        settle().await;
        let marker = TcpStream::connect(listener.local_addr().unwrap());
        let marker = marker.await.unwrap().local_addr().unwrap();
        let (_, first) = listener.accept().await.unwrap();
        assert_eq!(first, marker, "dialled before {wait:?} were out");
        // A timer lands on the millisecond after its deadline.
        advance(2 * MS).await;
    }

    /// One scripted connection: the handshake, then `events`, then a drop the client has taken.
    async fn serve_once(listener: &TcpListener, events: &[&str]) {
        let (tcp, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
        ws.send(Message::text("o")).await.unwrap();
        assert_eq!(read(&mut ws).await, "authorize\n0\n\nt1");
        ws.send(Message::text(r#"a[{"s":200,"i":0}]"#))
            .await
            .unwrap();
        assert_eq!(read(&mut ws).await, synced(None));
        ws.send(Message::text(r#"a[{"s":200,"i":1,"d":{"orders":[]}}]"#))
            .await
            .unwrap();
        ws.send(Message::text("h")).await.unwrap();
        for event in events {
            ws.send(Message::text(*event)).await.unwrap();
        }
        ws.close(None).await.unwrap();
        hung_up(&mut ws).await;
    }

    /// Until the client has let the connection go, asleep before its next.
    async fn hung_up(ws: &mut tokio_tungstenite::WebSocketStream<TcpStream>) {
        while let Some(Ok(_)) = ws.next().await {}
    }

    /// The sync request for account 41, carrying `ticket` where one is given.
    fn synced(ticket: Option<&str>) -> String {
        let mut body = serde_json::json!({"accounts": [41], "entityTypes": ENTITY_TYPES});
        if let Some(ticket) = ticket {
            body["p-ticket"] = ticket.into();
        }
        format!("user/syncrequest\n1\n\n{body}")
    }

    async fn read(ws: &mut tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>) -> String {
        loop {
            if let Message::Text(text) = ws.next().await.unwrap().unwrap()
                && text.as_str() != "[]"
            {
                return text.to_string();
            }
        }
    }

    /// The handshake and the sync answer on a fresh connection, which stays open.
    async fn synced_socket(
        listener: &TcpListener,
    ) -> tokio_tungstenite::WebSocketStream<tokio::net::TcpStream> {
        let (tcp, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
        ws.send(Message::text("o")).await.unwrap();
        read(&mut ws).await;
        ws.send(Message::text(r#"a[{"s":200,"i":0}]"#))
            .await
            .unwrap();
        read(&mut ws).await;
        ws.send(Message::text(r#"a[{"s":200,"i":1,"d":{}}]"#))
            .await
            .unwrap();
        ws
    }

    /// A socket that syncs, then says nothing at all, is redialled once its
    /// deadline has passed since the last frame, and the redial wakes.
    #[tokio::test]
    async fn a_silent_socket_redials_after_its_deadline() {
        let rest = MockServer::start().await;
        let session = session_on(&rest, "t1").await;
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v1/websocket", listener.local_addr().unwrap());
        let _still = hold_clock();
        // No floor, so the redial waits for the deadline alone.
        let mut woke = wake_within(session, url, 41, READ_DEADLINE, Duration::ZERO);

        let ws = synced_socket(&listener).await;
        tokio::time::timeout(HANG, woke.recv())
            .await
            .expect("the sync wakes")
            .unwrap();
        let began = tokio::time::Instant::now();
        // The floor of nothing is a timer too, due a millisecond after the deadline.
        advance(READ_DEADLINE - 2 * MS).await;
        settle().await;
        dials_after(2 * MS, &listener).await;
        settle().await;
        advance(MS).await;
        tokio::time::timeout(HANG, serve_once(&listener, &[]))
            .await
            .expect("the silent socket is redialled");
        assert_eq!(began.elapsed(), READ_DEADLINE + 2 * MS, "at the deadline");
        tokio::time::timeout(HANG, woke.recv())
            .await
            .expect("the redial wakes")
            .unwrap();
        drop(ws);
    }

    /// Heartbeats, which are frames, hold a socket past the deadline.
    #[tokio::test(start_paused = true)]
    async fn heartbeats_hold_the_socket_past_the_deadline() {
        let beats = futures_util::stream::iter(0..5).then(|_| async {
            tokio::time::sleep(READ_DEADLINE * 2 / 3).await;
            Ok(Message::text("h"))
        });
        let mut socket = Box::pin(beats.chain(futures_util::stream::pending()));
        let mut heard = tokio::time::Instant::now();
        for _ in 0..5 {
            let frame = next_frame(&mut socket, &mut heard, READ_DEADLINE).await;
            assert_eq!(frame, Ok(Message::text("h")), "a heartbeat holds it");
        }
        let lost = next_frame(&mut socket, &mut heard, READ_DEADLINE).await;
        assert!(lost.is_err(), "{lost:?}");
        assert_eq!(heard.elapsed(), READ_DEADLINE);
    }

    /// One [`sync`] carrying `ticket`, the venue answering each frame it sends with the next of
    /// `answers`: how it ended, and every frame but the beat it sent.
    async fn sync_answered(
        session: &Arc<Session>,
        tx: &broadcast::Sender<()>,
        ticket: Option<Value>,
        answers: &[&str],
    ) -> (Ended, Vec<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v1/websocket", listener.local_addr().unwrap());
        let (session, tx) = (session.clone(), tx.clone());
        let client = tokio::spawn(async move { sync(&session, &url, 41, &tx, HANG, ticket).await });
        let (tcp, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
        ws.send(Message::text("o")).await.unwrap();
        let mut sent = Vec::new();
        for answer in answers {
            sent.push(read(&mut ws).await);
            ws.send(Message::text(*answer)).await.unwrap();
        }
        let ended = client.await.unwrap();
        while let Some(Ok(frame)) = ws.next().await {
            if let Message::Text(text) = frame
                && text.as_str() != "[]"
            {
                sent.push(text.to_string());
            }
        }
        (ended, sent)
    }

    /// A connection that ends before its sync is answered never synced and wakes no one. A
    /// `p-ticket` where the sync answer belongs was not handled: its wait and its ticket are the
    /// next connection's. Past the subnet's 300 an hour no `syncrequest` leaves, and a 429 holds
    /// the session's every call.
    #[tokio::test]
    async fn a_sync_penalised_over_its_budget_or_answered_429_is_not_synced() {
        let rest = MockServer::start().await;
        let session = session_on(&rest, "t1").await;
        let (tx, mut rx) = broadcast::channel(8);
        let authorize = "authorize\n0\n\nt1".to_string();
        let authorized = r#"a[{"s":200,"i":0}]"#;

        let penalised = r#"a[{"s":200,"i":1,"d":{"p-ticket":"tk","p-time":5}}]"#;
        let (ended, sent) = sync_answered(&session, &tx, None, &[authorized, penalised]).await;
        assert!(!ended.synced, "{}", ended.why);
        assert!(ended.why.contains("penalised"), "{}", ended.why);
        assert_eq!(
            (ended.wait, ended.ticket.clone()),
            (Duration::from_secs(5), Some("tk".into()))
        );
        assert_eq!(sent, [authorize.clone(), synced(None)]);
        assert!(rx.try_recv().is_err(), "a penalised sync wakes no one");

        crate::session::tests::spend_syncs(&session);
        for ticket in [ended.ticket, None] {
            let (ended, sent) = sync_answered(&session, &tx, ticket.clone(), &[authorized]).await;
            assert!(!ended.synced, "{}", ended.why);
            assert!(ended.wait > Duration::ZERO, "{}", ended.why);
            assert_eq!(ended.ticket, ticket, "unsent, it rides on");
            assert_eq!(
                sent,
                std::slice::from_ref(&authorize),
                "no sync leaves a spent budget"
            );
        }

        let limited = r#"a[{"s":429,"i":0}]"#;
        let (ended, sent) = sync_answered(&session, &tx, None, &[limited]).await;
        assert!(!ended.synced, "{}", ended.why);
        assert_eq!(sent, [authorize]);
        let calls = rest.received_requests().await.unwrap().len();
        assert!(matches!(
            session.get("/order/list").await,
            Err(crate::TradovateError::Held { .. })
        ));
        assert_eq!(rest.received_requests().await.unwrap().len(), calls);
        assert!(rx.try_recv().is_err(), "none of them wakes");
    }

    /// A penalised sync is asked again only after its `p-time`, carrying its
    /// ticket.
    #[tokio::test]
    async fn a_penalised_sync_redials_after_its_wait_with_its_ticket() {
        let rest = MockServer::start().await;
        let session = session_on(&rest, "t1").await;
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v1/websocket", listener.local_addr().unwrap());
        let _still = hold_clock();
        let _woke = wake(session, url, 41);
        let (tcp, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
        ws.send(Message::text("o")).await.unwrap();
        read(&mut ws).await;
        ws.send(Message::text(r#"a[{"s":200,"i":0}]"#))
            .await
            .unwrap();
        read(&mut ws).await;
        ws.send(Message::text(
            r#"a[{"s":200,"i":1,"d":{"p-ticket":"tk","p-time":3}}]"#,
        ))
        .await
        .unwrap();
        hung_up(&mut ws).await;
        dials_after(Duration::from_secs(3), &listener).await;
        let (tcp, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
        ws.send(Message::text("o")).await.unwrap();
        read(&mut ws).await;
        ws.send(Message::text(r#"a[{"s":200,"i":0}]"#))
            .await
            .unwrap();
        assert_eq!(read(&mut ws).await, synced(Some("tk")));
    }

    /// Every redial is a `syncrequest`, 300 an hour on this /24.
    #[tokio::test]
    async fn a_synced_drop_redials_no_sooner_than_the_floor() {
        let rest = MockServer::start().await;
        let session = session_on(&rest, "t1").await;
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v1/websocket", listener.local_addr().unwrap());
        let _still = hold_clock();
        let _woke = wake(session, url, 41);
        serve_once(&listener, &[]).await;
        dials_after(SYNC_FLOOR, &listener).await;
        listener.accept().await.unwrap();
    }

    #[tokio::test]
    async fn each_props_frame_wakes_and_a_reconnect_wakes_once() {
        let rest = MockServer::start().await;
        let session = session_on(&rest, "t1").await;
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v1/websocket", listener.local_addr().unwrap());
        let mut woke = wake_within(session, url, 41, READ_DEADLINE, Duration::from_millis(10));
        let props = r#"a[{"e":"props","d":{"entityType":"order","eventType":"Updated","entity":{"id":1}}}]"#;
        let session_stats = r#"a[{"e":"props","d":{"entityType":"userSessionStats","eventType":"Updated","entity":{"id":2}}}]"#;

        // The sync answer, then one per `props` of a type reconcile reads.
        serve_once(&listener, &[props, session_stats, props]).await;
        serve_once(&listener, &[]).await;
        // A third dial comes only once the client is done with the second connection.
        listener.accept().await.unwrap();
        let mut woken = 0;
        while woke.try_recv().is_ok() {
            woken += 1;
        }
        assert_eq!(
            woken, 4,
            "three on the first connection (userSessionStats and the heartbeat wake nothing), one on the reconnect"
        );
    }

    /// A dropped receiver ends the task and lets its session go, so an
    /// unlinked arm's login can leave the table. The login dials only the
    /// loopback's discard port, which refuses.
    // Paused, so each look waits on no real time.
    #[tokio::test(start_paused = true)]
    async fn a_dropped_wake_lets_its_session_go() {
        let base = "http://127.0.0.1:9/v1";
        let session = Session::shared(base, crate::session::tests::login("wake", "pw"), None);
        let held = std::sync::Arc::downgrade(&session);
        drop(wake(session, crate::ws_url(base), 41));
        let released = async {
            while held.strong_count() > 0 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::time::timeout(HANG, released)
            .await
            .expect("the wake let its session go");
    }
}
