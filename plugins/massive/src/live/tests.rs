use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use taji_brokerage::traits::LiveStream as _;
use taji_brokerage::{Access, BarEvent};
use taji_types::Timeframe;
use tokio::sync::{Notify, broadcast, mpsc};
use tokio_tungstenite::tungstenite::Message;

use super::{AM_GRACE, Channel, Cluster, HANDSHAKE, MassiveStream, READ_DEADLINE};
use crate::tests::HANG;
use taji_brokerage::egress::harness::fixed;

fn it(text: &str) -> taji_brokerage::Subject {
    text.parse().expect("an item")
}

const KEY: &str = "ms-FAKE-KEY";

/// 2026-09-29 13:30 UTC.
const MINUTE: i64 = 1_790_947_800;

/// A Massive socket on 127.0.0.1 that answers every auth with `auth`.
pub(crate) struct Fake {
    pub(crate) host: String,
    /// Each connection's request path.
    paths: Arc<Mutex<Vec<String>>>,
    /// Every text frame a client sent, in order.
    heard: Arc<Mutex<Vec<Value>>>,
    /// A pusher per authenticated connection, in order.
    conns: Arc<Mutex<Vec<mpsc::UnboundedSender<Message>>>>,
    /// Woken at each frame heard and each connection authenticated.
    moved: Arc<Notify>,
}

impl Fake {
    pub(crate) async fn new(auth: &'static str) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a local port");
        let host = format!("ws://{}", listener.local_addr().expect("bound"));
        let fake = Self {
            host,
            paths: Arc::default(),
            heard: Arc::default(),
            conns: Arc::default(),
            moved: Arc::default(),
        };
        let (paths, heard, conns, moved) = (
            fake.paths.clone(),
            fake.heard.clone(),
            fake.conns.clone(),
            fake.moved.clone(),
        );
        tokio::spawn(async move {
            while let Ok((sock, _)) = listener.accept().await {
                tokio::spawn(serve(
                    sock,
                    auth,
                    paths.clone(),
                    heard.clone(),
                    conns.clone(),
                    moved.clone(),
                ));
            }
        });
        fake
    }

    fn heard(&self) -> Vec<Value> {
        self.heard.lock().expect("heard").clone()
    }

    fn paths(&self) -> Vec<String> {
        self.paths.lock().expect("paths").clone()
    }

    /// `frame` to connection `n`.
    fn push(&self, n: usize, frame: Message) {
        let _ = self.conns.lock().expect("conns")[n].send(frame);
    }

    fn elements(&self, n: usize, elements: Value) {
        self.push(n, Message::text(elements.to_string()));
    }
}

async fn serve(
    sock: tokio::net::TcpStream,
    auth: &'static str,
    paths: Arc<Mutex<Vec<String>>>,
    heard: Arc<Mutex<Vec<Value>>>,
    conns: Arc<Mutex<Vec<mpsc::UnboundedSender<Message>>>>,
    moved: Arc<Notify>,
) {
    let seen = paths.clone();
    // tungstenite's callback signature, not ours.
    #[allow(clippy::result_large_err)]
    let callback = move |req: &tokio_tungstenite::tungstenite::handshake::server::Request, resp| {
        seen.lock().expect("paths").push(req.uri().to_string());
        Ok(resp)
    };
    let Ok(ws) = tokio_tungstenite::accept_hdr_async(sock, callback).await else {
        return;
    };
    let (mut tx, mut rx) = ws.split();
    let status = |status: &str, message: &str| {
        Message::text(json!([{"ev": "status", "status": status, "message": message}]).to_string())
    };
    let _ = tx.send(status("connected", "Connected Successfully")).await;
    let Some(Ok(Message::Text(text))) = rx.next().await else {
        return;
    };
    heard
        .lock()
        .expect("heard")
        .push(serde_json::from_str(text.as_str()).expect("json"));
    moved.notify_waiters();
    let _ = tx.send(status(auth, auth)).await;
    if auth != "auth_success" {
        let _ = tx.close().await;
        return;
    }
    let (push, mut pushed) = mpsc::unbounded_channel();
    conns.lock().expect("conns").push(push);
    moved.notify_waiters();
    loop {
        tokio::select! {
            frame = rx.next() => match frame {
                Some(Ok(Message::Text(text))) => {
                    heard
                        .lock()
                        .expect("heard")
                        .push(serde_json::from_str(text.as_str()).expect("json"));
                    moved.notify_waiters();
                }
                Some(Ok(_)) => {}
                _ => return,
            },
            Some(frame) = pushed.recv() => {
                let close = matches!(frame, Message::Close(_));
                let _ = tx.send(frame).await;
                if close {
                    return;
                }
            }
        }
    }
}

/// Until `done` holds of `fake`, looked at again each time it hears a frame
/// or authenticates a connection.
async fn settle(fake: &Fake, what: &str, done: impl Fn() -> bool) {
    let settled = async {
        loop {
            let moved = fake.moved.notified();
            if done() {
                return;
            }
            moved.await;
        }
    };
    tokio::time::timeout(HANG, settled)
        .await
        .unwrap_or_else(|_| panic!("never settled: {what}"));
}

/// The plane over [`KEY`], dialing `hosts`.
fn over(hosts: (String, String)) -> MassiveStream {
    let (_, login) = fixed("massive", &["key"], &[("key", KEY)]);
    MassiveStream::new(login, hosts)
}

/// AAPL's minutes off `fake`, a late `AM` waited for up to `grace`.
async fn minutes(fake: &Fake, grace: Duration) -> (MassiveStream, broadcast::Receiver<BarEvent>) {
    let (_, login) = fixed("massive", &["key"], &[("key", KEY)]);
    let hosts = (fake.host.clone(), fake.host.clone());
    let live = MassiveStream::with_waits(login, hosts, READ_DEADLINE, HANDSHAKE, grace);
    let bars = live
        .subscribe_bars(&it("equity:AAPL"), Timeframe::OneMinute, None)
        .await
        .expect("subscribed");
    settle(fake, "the subscribe", || subscribed(fake, "AM.AAPL,A.AAPL")).await;
    (live, bars)
}

fn stream(realtime: &Fake, delayed: &Fake) -> MassiveStream {
    over((realtime.host.clone(), delayed.host.clone()))
}

fn subscribed(fake: &Fake, params: &str) -> bool {
    fake.heard()
        .iter()
        .any(|frame| *frame == json!({"action": "subscribe", "params": params}))
}

async fn next<T: Clone>(rx: &mut broadcast::Receiver<T>) -> Option<T> {
    tokio::time::timeout(HANG, rx.recv())
        .await
        .expect("an event in time")
        .ok()
}

fn bar(event: BarEvent) -> (i64, [f64; 5], bool) {
    let BarEvent::Live(snap) = event else {
        panic!("a live bar");
    };
    let b = snap.bar;
    (
        b.time,
        [b.open, b.high, b.low, b.close, b.volume].map(taji_types::px::to_f64),
        snap.is_closed,
    )
}

/// `History` only where both hosts refuse the key: a connection held elsewhere
/// or a socket that never answered says nothing about the plan.
#[tokio::test]
async fn the_probe_reads_realtime_delayed_history_or_unknown() {
    let yes = Fake::new("auth_success").await;
    let no = Fake::new("auth_failed").await;
    let full = Fake::new("max_connections").await;
    assert_eq!(stream(&full, &yes).probe(Cluster::Options).await, None);
    assert!(yes.paths().is_empty(), "the delayed host is never asked");
    let (yes, no, nowhere) = (yes.host.as_str(), no.host.as_str(), "ws://127.0.0.1:9");
    for (case, realtime, delayed, access) in [
        ("real-time takes the key", yes, no, Some(Access::Realtime)),
        (
            "delayed alone takes it",
            no,
            yes,
            Some(Access::Delayed { late_s: 900 }),
        ),
        ("neither takes it", no, no, Some(Access::History)),
        ("delayed is unreachable", no, nowhere, None),
        ("real-time is unreachable", nowhere, no, None),
    ] {
        let live = over((realtime.into(), delayed.into()));
        assert_eq!(live.probe(Cluster::Stocks).await, access, "{case}");
    }
}

/// The server holds a dropped slot 10–30 s, so `max_connections` waits the
/// whole backoff where another loss starts at a second. A drop never ends the
/// cluster; only a session that stayed up starts the backoff over.
#[tokio::test]
async fn a_redial_waits_the_whole_backoff_once_full_and_starts_over_once_stable() {
    let full = Fake::new("max_connections").await;
    let live = over((full.host.clone(), full.host.clone()));
    let Err(why) = super::handshake(&live.0, &full.host, Cluster::Options).await else {
        panic!("the plan's connection is held elsewhere");
    };
    assert!(matches!(why, super::Session::Full(_)), "{why:?}");
    assert_eq!(super::redial_wait(1, &why), super::MAX_BACKOFF);
    let lost = super::Session::Lost("closed".into());
    assert_eq!(super::redial_wait(1, &lost), Duration::from_secs(1));

    assert_eq!(super::next_attempt(7, super::STABLE_SESSION), 1);
    let short = super::STABLE_SESSION - Duration::from_millis(1);
    assert_eq!(super::next_attempt(7, short), 8);
    assert_eq!(super::next_attempt(u32::MAX, Duration::ZERO), u32::MAX);
}

/// Five minutes on one socket. A minute closes on its own `AM`, never on the
/// next one's first second, so a consumer's closed bar is the vendor's and not
/// the fold; an `AM` that never comes holds the next minute for the grace
/// alone. A 5m subscribe is refused.
#[tokio::test]
async fn seconds_fold_into_one_forming_minute_and_the_minute_closes_it() {
    let fake = Fake::new("auth_success").await;
    let (live, mut bars) = minutes(&fake, HANG).await;
    let refused = live
        .subscribe_bars(&it("equity:AAPL"), Timeframe::FiveMinute, None)
        .await;
    assert!(refused.is_err());
    let ms = MINUTE * 1000;
    for (case, elements, want) in [
        (
            "two seconds, the next minute's first held for their minute",
            json!([
                {"ev": "A", "sym": "AAPL", "o": 1.0, "h": 2.0, "l": 0.5, "c": 1.5, "v": 10, "s": ms + 1000, "e": ms + 2000},
                {"ev": "A", "sym": "AAPL", "o": 1.5, "h": 3.0, "l": 1.0, "c": 2.0, "v": 5, "s": ms + 2000, "e": ms + 3000},
                {"ev": "A", "sym": "AAPL", "o": 2.5, "h": 2.5, "l": 2.5, "c": 2.5, "v": 1, "s": ms + 60_000, "e": ms + 61_000},
                {"ev": "AM", "sym": "AAPL", "o": 1.0, "h": 3.0, "l": 0.5, "c": 2.0, "v": 15, "s": ms, "e": ms + 60_000},
            ]),
            vec![
                (MINUTE, [1.0, 2.0, 0.5, 1.5, 10.0], false),
                (MINUTE, [1.0, 3.0, 0.5, 2.0, 15.0], false),
                (MINUTE, [1.0, 3.0, 0.5, 2.0, 15.0], true),
                (MINUTE + 60, [2.5, 2.5, 2.5, 2.5, 1.0], false),
            ],
        ),
        (
            "a second late for its closed minute is dropped",
            json!([
                {"ev": "AM", "sym": "AAPL", "o": 2.5, "h": 2.5, "l": 2.5, "c": 2.5, "v": 1, "s": ms + 60_000},
                {"ev": "A", "sym": "AAPL", "o": 1.6, "h": 1.6, "l": 1.6, "c": 1.6, "v": 1, "s": ms + 119_000},
                {"ev": "A", "sym": "AAPL", "o": 1.0, "h": 2.0, "l": 0.5, "c": 1.5, "v": 10, "s": ms + 121_000},
            ]),
            vec![
                (MINUTE + 60, [2.5, 2.5, 2.5, 2.5, 1.0], true),
                (MINUTE + 120, [1.0, 2.0, 0.5, 1.5, 10.0], false),
            ],
        ),
    ] {
        eprintln!("case: {case}");
        fake.elements(0, elements);
        let mut got = Vec::new();
        for _ in 0..want.len() {
            got.push(bar(next(&mut bars).await.expect("a bar")));
        }
        assert_eq!(got, want, "{case}");
    }

    // The third minute's last second, then the fourth's first: held for `AM`.
    fake.elements(
        0,
        json!([
            {"ev": "A", "sym": "AAPL", "o": 1.5, "h": 1.5, "l": 1.5, "c": 1.5, "v": 1, "s": ms + 150_000, "e": ms + 151_000},
            {"ev": "A", "sym": "AAPL", "o": 2.5, "h": 2.5, "l": 2.5, "c": 2.5, "v": 1, "s": ms + 180_000, "e": ms + 181_000},
        ]),
    );
    assert_eq!(
        bar(next(&mut bars).await.expect("the fold")),
        (MINUTE + 120, [1.0, 2.0, 0.5, 1.5, 11.0], false)
    );
    // The minute's own bar comes next, so nothing went out before its `AM`.
    fake.elements(
        0,
        json!([{"ev": "AM", "sym": "AAPL", "o": 0.9, "h": 2.2, "l": 0.4, "c": 1.6, "v": 40, "vw": 1.3, "s": ms + 120_000, "e": ms + 180_000}]),
    );
    let closed = next(&mut bars).await.expect("the minute");
    let BarEvent::Live(snap) = &closed else {
        panic!("a live bar");
    };
    assert_eq!(snap.bar.vwap, Some(rust_decimal::Decimal::new(13, 1)));
    assert_eq!(
        bar(closed),
        (MINUTE + 120, [0.9, 2.2, 0.4, 1.6, 40.0], true)
    );
    assert_eq!(
        bar(next(&mut bars).await.expect("the next minute")),
        (MINUTE + 180, [2.5, 2.5, 2.5, 2.5, 1.0], false)
    );

    // A minute's `AM` never comes.
    let fake = Fake::new("auth_success").await;
    let (_live, mut bars) = minutes(&fake, Duration::from_millis(50)).await;
    for minute in [0, 60] {
        fake.elements(
            0,
            json!([{"ev": "A", "sym": "AAPL", "o": 2.5, "h": 2.5, "l": 2.5, "c": 2.5, "v": 1, "s": ms + minute * 1000}]),
        );
        assert_eq!(
            bar(next(&mut bars).await.expect("released")),
            (MINUTE + minute, [2.5, 2.5, 2.5, 2.5, 1.0], false)
        );
    }
}

/// A 1s subscription takes each `A` frame as a closed 1 s bar, shares the
/// ticker's `A` channel with a 1m one, and leaves it subscribed while the other
/// holds it.
#[tokio::test]
async fn a_one_second_subscription_fans_each_a_frame_as_a_closed_bar() {
    let fake = Fake::new("auth_success").await;
    let live = stream(&fake, &fake);
    let aapl = it("equity:AAPL");
    let mut seconds = live
        .subscribe_bars(&aapl, Timeframe::OneSecond, None)
        .await
        .expect("subscribed");
    settle(&fake, "the subscribe", || subscribed(&fake, "A.AAPL")).await;
    let mut minutes = live
        .subscribe_bars(&aapl, Timeframe::OneMinute, None)
        .await
        .expect("subscribed");
    settle(&fake, "the minute's AM", || subscribed(&fake, "AM.AAPL")).await;
    assert!(
        !subscribed(&fake, "AM.AAPL,A.AAPL"),
        "A is subscribed once: {:?}",
        fake.heard()
    );
    let ms = MINUTE * 1000;
    fake.elements(
        0,
        json!([
            {"ev": "A", "sym": "AAPL", "o": 1.0, "h": 2.0, "l": 0.5, "c": 1.5, "v": 10, "s": ms + 1000, "e": ms + 2000},
            {"ev": "A", "sym": "AAPL", "o": 1.5, "h": 3.0, "l": 1.0, "c": 2.0, "v": 5, "s": ms + 4000, "e": ms + 5000},
        ]),
    );
    let mut got = Vec::new();
    for _ in 0..2 {
        let event = next(&mut seconds).await.expect("a bar");
        let BarEvent::Live(snap) = &event else {
            panic!("a live bar");
        };
        assert_eq!(snap.timeframe, Timeframe::OneSecond);
        got.push(bar(event));
    }
    assert_eq!(
        got,
        [
            (MINUTE + 1, [1.0, 2.0, 0.5, 1.5, 10.0], true),
            (MINUTE + 4, [1.5, 3.0, 1.0, 2.0, 5.0], true),
        ]
    );
    let (minute, _, closed) = bar(next(&mut minutes).await.expect("a forming minute"));
    assert_eq!((minute, closed), (MINUTE, false), "the minute still folds");

    live.unsubscribe(&aapl, Timeframe::OneMinute)
        .await
        .expect("unsubscribed");
    settle(&fake, "the minute's AM leaves", || {
        fake.heard()
            .iter()
            .any(|f| *f == json!({"action": "unsubscribe", "params": "AM.AAPL"}))
    })
    .await;
    fake.elements(
        0,
        json!([{"ev": "A", "sym": "AAPL", "o": 2.0, "h": 2.0, "l": 2.0, "c": 2.0, "v": 1, "s": ms + 6000, "e": ms + 7000}]),
    );
    assert_eq!(
        bar(next(&mut seconds).await.expect("a bar")).0,
        MINUTE + 6,
        "the seconds channel outlives the minute's subscription"
    );
}

/// Real-time refusing the key moves ticks to the delayed host; bars lapse
/// rather than arrive 15 minutes late. The open socket answers the probe, no
/// second one dialled.
#[tokio::test]
async fn a_realtime_refusal_lapses_bars_and_moves_ticks_and_the_probe_to_delayed() {
    let no = Fake::new("auth_failed").await;
    let delayed = Fake::new("auth_success").await;
    let live = stream(&no, &delayed);
    let mut bars = live
        .subscribe_bars(&it("equity:AAPL"), Timeframe::OneMinute, None)
        .await
        .expect("subscribed");
    let mut trades = live
        .subscribe_ticks(Channel::Trade, &it("equity:AAPL"))
        .expect("subscribed");
    assert!(next(&mut bars).await.is_none(), "the bars lapsed");
    settle(&delayed, "ticks on delayed", || {
        subscribed(&delayed, "T.AAPL")
    })
    .await;
    assert!(
        delayed
            .heard()
            .iter()
            .all(|f| !f["params"].as_str().unwrap_or_default().contains("AM.AAPL")),
        "no bars on delayed: {:?}",
        delayed.heard()
    );
    let t = json!({"ev": "T", "sym": "AAPL", "p": 1.5, "t": 1});
    delayed.elements(0, json!([t]));
    assert_eq!(next(&mut trades).await, Some(t));
    assert!(
        live.subscribe_bars(&it("equity:MSFT"), Timeframe::OneMinute, None)
            .await
            .is_err(),
        "a delayed socket takes no bars"
    );
    assert_eq!(
        live.probe(Cluster::Stocks).await,
        Some(Access::Delayed { late_s: 900 })
    );
    assert_eq!(no.paths().len(), 1, "real-time was asked once, at open");
    assert_eq!(delayed.paths().len(), 1, "no second socket");
}

#[tokio::test]
async fn each_channel_is_its_clusters_code_and_reaches_its_own_consumer() {
    assert_eq!(Channel::AggMin.code(Cluster::Crypto), Some("XA"));
    assert_eq!(Channel::AggSec.code(Cluster::Crypto), Some("XAS"));
    assert_eq!(Channel::Value.code(Cluster::Indices), Some("V"));
    assert_eq!(Channel::Value.code(Cluster::Stocks), None);
    assert_eq!(Channel::Luld.code(Cluster::Options), None);

    let fake = Fake::new("auth_success").await;
    let live = stream(&fake, &fake);
    let tick = |channel, item: &str| {
        live.subscribe_ticks(channel, &it(item))
            .expect("subscribed")
    };
    let mut trades = tick(Channel::Trade, "equity:AAPL");
    settle(&fake, "stocks", || subscribed(&fake, "T.AAPL")).await;
    let mut quotes = tick(Channel::Quote, "equity:AAPL");
    let mut luld = tick(Channel::Luld, "equity:AAPL");
    let mut noi = tick(Channel::Noi, "equity:AAPL");
    settle(&fake, "the rest of stocks", || {
        subscribed(&fake, "NOI.AAPL")
    })
    .await;
    let mut value = tick(Channel::Value, "index:SPX");
    settle(&fake, "indices", || subscribed(&fake, "V.I:SPX")).await;
    assert_eq!(fake.paths(), ["/stocks", "/indices"]);

    let t = json!({"ev": "T", "sym": "AAPL", "p": 1.5, "s": 100, "t": 1});
    let q = json!({"ev": "Q", "sym": "AAPL", "bp": 1.4, "ap": 1.6, "t": 2});
    let l = json!({"ev": "LULD", "T": "AAPL", "h": 2.0, "l": 1.0, "t": 3});
    let n = json!({"ev": "NOI", "T": "AAPL", "i": 5, "t": 4});
    let other = json!({"ev": "T", "sym": "MSFT", "p": 9.0, "t": 5});
    fake.elements(0, json!([other, t, q, l, n]));
    let v = json!({"ev": "V", "T": "I:SPX", "val": 5000.1, "t": 6});
    fake.elements(1, json!([v]));
    assert_eq!(next(&mut trades).await, Some(t));
    assert_eq!(next(&mut quotes).await, Some(q));
    assert_eq!(next(&mut luld).await, Some(l));
    assert_eq!(next(&mut noi).await, Some(n));
    assert_eq!(next(&mut value).await, Some(v));
    assert!(trades.try_recv().is_err(), "MSFT is nobody's");
}

/// An error ends the one subscription it names, `T.AAPL` and not `T.A`, one
/// channel of a ticker and not its other; an unnamed one the oldest subscribe
/// still waiting, not the newest. A bar consumer hears its channel close, a
/// minute in progress or not. The socket lives on.
#[tokio::test]
async fn an_error_lapses_exactly_the_subscription_it_answers_and_the_socket_lives() {
    let fake = Fake::new("auth_success").await;
    let live = stream(&fake, &fake);
    let tick = |channel, item: &str| {
        live.subscribe_ticks(channel, &it(item))
            .expect("subscribed")
    };
    let print = |sym: &str| json!({"ev": "T", "sym": sym, "p": 1.5, "t": 1});
    let mut lives = tick(Channel::Trade, "equity:A");
    settle(&fake, "T.A", || subscribed(&fake, "T.A")).await;
    let mut refused = tick(Channel::Trade, "equity:AAPL");
    settle(&fake, "T.AAPL", || subscribed(&fake, "T.AAPL")).await;
    let refusal = "not authorized: T.AAPL";
    fake.elements(
        0,
        json!([{"ev": "status", "status": "error", "message": refusal}]),
    );
    let lapse = next(&mut refused).await.expect("the lapse");
    assert_eq!(
        (lapse["status"].clone(), lapse["message"].clone()),
        (json!("error"), json!(refusal))
    );
    assert_eq!(next(&mut refused).await, None, "then closed");
    fake.elements(0, json!([print("A")]));
    assert_eq!(next(&mut lives).await, Some(print("A")), "T.A lives");

    let mut trades = tick(Channel::Trade, "equity:AAPL");
    let mut luld = tick(Channel::Luld, "equity:AAPL");
    settle(&fake, "LULD.AAPL", || subscribed(&fake, "LULD.AAPL")).await;
    let refusal = "Your plan doesn't include LULD.AAPL";
    fake.elements(
        0,
        json!([{"ev": "status", "status": "error", "message": refusal}]),
    );
    let lapse = next(&mut luld).await.expect("the lapse");
    assert_eq!(
        (lapse["status"].clone(), lapse["message"].clone()),
        (json!("error"), json!(refusal))
    );
    assert_eq!(next(&mut luld).await, None, "then closed");
    fake.elements(
        0,
        json!([
            // `T.A` and `T.AAPL` still wait.
            {"ev": "status", "status": "success", "message": "subscribed"},
            {"ev": "status", "status": "success", "message": "subscribed"},
            print("AAPL"),
        ]),
    );
    assert_eq!(next(&mut trades).await, Some(print("AAPL")), "T.AAPL lives");

    let mut luld = tick(Channel::Luld, "equity:MSFT");
    let mut bars = live
        .subscribe_bars(&it("equity:MSFT"), Timeframe::OneMinute, None)
        .await
        .expect("subscribed");
    settle(&fake, "AM", || subscribed(&fake, "AM.MSFT,A.MSFT")).await;
    let ms = MINUTE * 1000;
    fake.elements(
        0,
        json!([
            {"ev": "status", "status": "error", "message": "not authorized"},
            {"ev": "status", "status": "success", "message": "subscribed"},
            {"ev": "status", "status": "success", "message": "subscribed"},
        ]),
    );
    assert_eq!(next(&mut luld).await.expect("the lapse")["status"], "error");
    fake.elements(
        0,
        json!([{"ev": "AM", "sym": "MSFT", "o": 1.0, "h": 1.0, "l": 1.0, "c": 1.0, "v": 1, "s": ms}]),
    );
    assert!(bar(next(&mut bars).await.expect("AM lives")).2, "AM lives");

    fake.elements(
        0,
        json!([{"ev": "A", "sym": "MSFT", "o": 1.0, "h": 2.0, "l": 0.5, "c": 1.5, "v": 10, "s": ms + 60_000}]),
    );
    next(&mut bars).await.expect("the fold");
    fake.elements(
        0,
        json!([{"ev": "status", "status": "error", "message": "not authorized: AM.MSFT"}]),
    );
    assert!(next(&mut bars).await.is_none(), "closed");
    fake.elements(0, json!([print("AAPL")]));
    assert_eq!(next(&mut trades).await, Some(print("AAPL")), "the socket");
    assert_eq!(fake.paths().len(), 1);
}

/// The key rides the auth frame of each dial and never its URL. A close
/// redials its cluster alone, on that cluster's status alone, and resubscribes
/// what is held; `end` lapses every fan-out.
#[tokio::test]
async fn a_closed_cluster_redials_and_resubscribes_what_is_held_until_the_end() {
    let fake = Fake::new("auth_success").await;
    let live = stream(&fake, &fake);
    let (aapl, btc) = (it("equity:AAPL"), it("crypto:BTC/USD"));
    let mut stock_status = live.stream_status_rx(&aapl).expect("stocks status");
    let mut crypto_status = live.stream_status_rx(&btc).expect("crypto status");
    let mut trades = live
        .subscribe_ticks(Channel::Trade, &aapl)
        .expect("subscribed");
    settle(&fake, "trades", || subscribed(&fake, "T.AAPL")).await;
    assert_eq!(fake.paths(), ["/stocks"]);
    assert!(fake.paths().iter().all(|p| !p.contains(KEY)));
    assert_eq!(fake.heard()[0], json!({"action": "auth", "params": KEY}));

    let mut bars = live
        .subscribe_bars(&it("equity:MSFT"), Timeframe::OneMinute, None)
        .await
        .expect("subscribed");
    settle(&fake, "bars", || subscribed(&fake, "AM.MSFT,A.MSFT")).await;
    let before = fake.heard().len();
    fake.push(0, Message::Close(None));
    settle(&fake, "the reconnect", || {
        fake.conns.lock().expect("conns").len() == 2
    })
    .await;
    settle(&fake, "the resubscribe", || fake.heard().len() > before + 2).await;
    let heard = fake.heard();
    assert_eq!(heard[before], json!({"action": "auth", "params": KEY}));
    // One frame per subscription, so an error that follows names one.
    let mut frames: Vec<&str> = heard[before + 1..]
        .iter()
        .map(|f| f["params"].as_str().expect("params"))
        .collect();
    frames.sort_unstable();
    assert_eq!(frames, ["AM.MSFT,A.MSFT", "T.AAPL"]);
    let t = json!({"ev": "T", "sym": "AAPL", "p": 1.5, "t": 1});
    fake.elements(1, json!([t]));
    assert_eq!(next(&mut trades).await, Some(t));

    let _c = live
        .subscribe_ticks(Channel::Trade, &btc)
        .expect("crypto subscribed");
    settle(&fake, "crypto subscribe", || {
        subscribed(&fake, "XT.BTC-USD")
    })
    .await;
    assert_eq!(fake.paths(), ["/stocks", "/stocks", "/crypto"]);
    // Drain the Connected events and the stocks' reconnect.
    while stock_status.try_recv().is_ok() {}
    while crypto_status.try_recv().is_ok() {}
    // Drop only the crypto socket (connection 2).
    fake.push(2, Message::Close(None));
    let ev = next(&mut crypto_status).await.expect("status");
    assert_eq!(ev, super::StreamStatus::Reconnecting);
    assert!(
        matches!(
            stock_status.try_recv(),
            Err(tokio::sync::broadcast::error::TryRecvError::Empty)
        ),
        "stocks status must not report crypto's Reconnecting"
    );

    live.end("a new key");
    let lapse = next(&mut trades).await.expect("the lapse");
    assert_eq!(lapse["message"], "a new key");
    assert_eq!(next(&mut trades).await, None);
    assert!(next(&mut bars).await.is_none());
    assert!(live.subscribe_ticks(Channel::Trade, &aapl).is_err());
}

/// A REST row and a socket's aggregate read a price f64 cannot hold as its
/// text; a share's fractional volume is rounded (half to even), a pair's kept.
#[test]
fn an_aggregate_reads_exactly_and_a_share_is_whole() {
    use crate::InstrumentClass;
    use rust_decimal::Decimal;
    let row = |v: f64| json!({"t": MINUTE * 1000, "o": 1234.5678901, "h": 1234.5678901, "l": 0.1, "c": 0.3, "v": v});
    let bar = crate::row_bar(&row(100.0), InstrumentClass::Equity, false).unwrap();
    assert_eq!(bar.open.to_string(), "1234.5678901");
    assert_eq!(bar.close.to_string(), "0.3");
    let rounded = |v: f64| {
        crate::row_bar(&row(v), InstrumentClass::Equity, false)
            .unwrap()
            .volume
    };
    assert_eq!(rounded(10.5), Decimal::from(10));
    assert_eq!(rounded(8452.014341), Decimal::from(8452));
    let coin = crate::row_bar(&row(0.25), InstrumentClass::Crypto, false).unwrap();
    assert_eq!(coin.volume, Decimal::new(25, 2));

    let read = |volume: Value, pair: Option<&str>| {
        let mut element = json!({
            "s": MINUTE * 1000, "o": 1234.5678901, "h": 1234.5678901,
            "l": 1234.5678901, "c": 1234.5678901, "v": volume,
        });
        if let Some(pair) = pair {
            element["pair"] = json!(pair);
        }
        super::bar(&element)
    };
    let bar = read(json!(100), None).expect("a whole share count");
    assert_eq!(bar.close.to_string(), "1234.5678901");
    assert_eq!(read(json!(10.5), None).unwrap().volume.to_string(), "10");
    assert_eq!(
        read(json!(0.25), Some("BTC-USD"))
            .unwrap()
            .volume
            .to_string(),
        "0.25"
    );
}

/// The `stream` row counts the distinct symbols the key's sockets carry, a
/// symbol's trades and quotes once, and none once every consumer is gone.
#[tokio::test]
async fn the_stream_row_counts_the_distinct_symbols_it_carries() {
    let fake = Fake::new("auth_success").await;
    let live = stream(&fake, &fake);
    let row = live.spend();
    assert_eq!(
        (row.name.as_str(), row.kind, row.used, row.quota),
        ("stream", taji_brokerage::queue::LimitKind::Symbols, 0, None)
    );
    let aapl = it("equity:AAPL");
    let trades = live
        .subscribe_ticks(Channel::Trade, &aapl)
        .expect("subscribed");
    let quotes = live
        .subscribe_ticks(Channel::Quote, &aapl)
        .expect("subscribed");
    let msft = (live.subscribe_ticks(Channel::Trade, &it("equity:MSFT"))).expect("subscribed");
    assert_eq!((live.spend().used, live.spend().quota), (2, None));
    drop((trades, quotes, msft));
    // Paused, so each look waits on no real time.
    tokio::time::pause();
    for _ in 0..1500 {
        if live.spend().used == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        live.spend().used,
        0,
        "the pruned subscriptions leave the count"
    );
    let option = it("option:SPY251219C00650000");
    let _quotes = live
        .subscribe_ticks(Channel::Quote, &option)
        .expect("subscribed");
    assert_eq!(
        (live.spend().used, live.spend().quota),
        (1, Some(1_000)),
        "the options socket alone: its published contracts"
    );
}

/// A socket that authenticates and then says nothing (a half-open connection
/// after sleep or a network change) is redialled.
#[tokio::test]
async fn a_silent_socket_is_redialled() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a local port");
    let host = format!("ws://{}", listener.local_addr().expect("bound"));
    let (_, login) = fixed("massive", &["key"], &[("key", KEY)]);
    let live = MassiveStream::with_waits(
        login,
        (host.clone(), host),
        Duration::from_millis(300),
        HANDSHAKE,
        AM_GRACE,
    );
    let _trades = live
        .subscribe_ticks(Channel::Trade, &it("equity:AAPL"))
        .expect("subscribed");

    let (tcp, _) = listener.accept().await.expect("a dial");
    let mut silent = tokio_tungstenite::accept_async(tcp)
        .await
        .expect("a handshake");
    let status = |status: &str| {
        Message::text(json!([{"ev": "status", "status": status, "message": status}]).to_string())
    };
    silent.send(status("connected")).await.expect("sent");
    silent.next().await.expect("the auth").expect("a frame");
    silent.send(status("auth_success")).await.expect("sent");

    let redial = tokio::time::timeout(HANG, listener.accept()).await;
    assert!(redial.is_ok(), "a silent socket is redialled");
    drop(silent);
}

/// A feed that dropped and was redialled says so between the two sessions' prints: what
/// printed meanwhile is unknown.
#[tokio::test]
async fn a_redialled_feed_says_it_broke() {
    use taji_plugin::vendor::{Source as _, TickAsk, TickEvent, tick_channel};
    let fake = Fake::new("auth_success").await;
    let massive = crate::source::Massive::default();
    massive.seat_stream(stream(&fake, &fake));
    let ask = TickAsk {
        class: crate::InstrumentClass::Equity,
        product: taji_brokerage::DataProduct::Trades,
        asked: it("equity:AAPL"),
        from: None,
        expiry: None,
        right: None,
        strike_min: None,
        strike_max: None,
        words: Default::default(),
        session: taji_brokerage::EquitySession::Regular,
    };
    let cx = taji_plugin::Cx::new(crate::ID, taji_plugin::Post::new(|_| {}));
    let (tx, mut rows) = tick_channel(8);
    let _task = massive.open_ticks(&cx, &ask, tx).expect("opened");
    let mut heard = Vec::new();
    for (n, price) in [101, 102].into_iter().enumerate() {
        settle(&fake, "a dial", || {
            fake.conns.lock().expect("conns").len() == n + 1
        })
        .await;
        fake.elements(
            n,
            json!([{"ev": "T", "sym": "AAPL", "p": price, "s": 1, "t": 1}]),
        );
        let last = format!("print {price}");
        while heard.last() != Some(&last) {
            let next = tokio::time::timeout(HANG, rows.recv()).await;
            heard.push(match next.expect("a frame") {
                Ok(TickEvent::Trade(print)) => format!("print {}", print.price),
                Ok(TickEvent::Shut(_)) => "shut".into(),
                other => format!("{other:?}"),
            });
        }
        fake.push(n, Message::Close(None));
    }
    assert_eq!(heard, ["print 101", "shut", "print 102"]);
}
