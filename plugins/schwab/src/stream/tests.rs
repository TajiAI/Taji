//! The streamer against a WebSocket on 127.0.0.1 whose address a wiremock
//! `userPreference` hands out: no Schwab host is dialled.

use std::time::Duration;

use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::traits::LiveStream;
use taji_plugin::vendor::brokerage::{BarEvent, DataProduct, InstrumentClass};
use taji_plugin::vendor::types::Timeframe;
use tokio::net::TcpListener;
use tokio::sync::{broadcast, mpsc};
use tokio_tungstenite::tungstenite::Message;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::http::tests::client;

/// Past this a wait is a hang, not a slow machine.
const HANG: Duration = Duration::from_secs(60);

/// Virtual time that moves only by [`advance`] until the guard drops: a blocking task holds tokio's auto-advance,
/// which would run timers past loopback IO still on its way.
fn hold_clock() -> std::sync::mpsc::Sender<()> {
    tokio::time::pause();
    let (hold, held) = std::sync::mpsc::channel();
    tokio::task::spawn_blocking(move || held.recv_timeout(HANG));
    hold
}

/// The held clock moved on `by`, and what that wakes run until it waits again.
async fn advance(by: Duration) {
    tokio::time::advance(by).await;
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
}

fn it(text: &str) -> Subject {
    text.parse().expect("an item")
}

/// One accepted socket: what the client sent, and a door to send it frames
/// (`None` closes it).
struct Conn {
    got: mpsc::UnboundedReceiver<Value>,
    push: mpsc::UnboundedSender<Option<String>>,
    /// Every request read off the socket so far, in order.
    seen: Vec<Value>,
    /// Those of `seen` no [`Conn::request`] has taken.
    pending: Vec<Value>,
}

impl Conn {
    /// The first request not yet taken for `service` `command`, whatever
    /// came before or beside it.
    async fn request(&mut self, service: &str, command: &str) -> Value {
        loop {
            if let Some(i) = self
                .pending
                .iter()
                .position(|r| r["service"] == service && r["command"] == command)
            {
                return self.pending.remove(i);
            }
            let message = tokio::time::timeout(HANG, self.got.recv())
                .await
                .expect("a request in time")
                .expect("the socket is open");
            let requests = message["requests"].as_array().cloned().unwrap_or_default();
            self.seen.extend(requests.iter().cloned());
            self.pending.extend(requests);
        }
    }

    fn send(&self, frame: &Value) {
        self.push.send(Some(frame.to_string())).expect("pushed");
    }

    async fn logged_in(&mut self) -> Value {
        let login = self.request("ADMIN", "LOGIN").await;
        self.send(&json!({"response": [{
            "service": "ADMIN", "command": "LOGIN", "requestid": login["requestid"],
            "content": {"code": 0, "msg": "server=test;status=PN"},
        }]}));
        login
    }
}

/// A streamer on 127.0.0.1 and the sign-in's `userPreference` naming it.
async fn streamer() -> (MockServer, mpsc::UnboundedReceiver<Conn>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let url = format!("ws://{}", listener.local_addr().expect("an addr"));
    let (conns, accepted) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok((tcp, _)) = listener.accept().await {
            let Ok(ws) = tokio_tungstenite::accept_async(tcp).await else {
                continue;
            };
            let (got_tx, got) = mpsc::unbounded_channel();
            let (push, mut pushed) = mpsc::unbounded_channel::<Option<String>>();
            let _ = conns.send(Conn {
                got,
                push,
                seen: Vec::new(),
                pending: Vec::new(),
            });
            tokio::spawn(async move {
                let (mut tx, mut rx) = ws.split();
                loop {
                    tokio::select! {
                        frame = rx.next() => match frame {
                            Some(Ok(Message::Text(text))) => {
                                let _ = got_tx.send(serde_json::from_str(text.as_str()).unwrap_or_default());
                            }
                            Some(Ok(_)) => {}
                            _ => return,
                        },
                        push = pushed.recv() => match push {
                            Some(Some(text)) => {
                                if tx.send(Message::text(text)).await.is_err() {
                                    return;
                                }
                            }
                            _ => {
                                let _ = tx.close().await;
                                return;
                            }
                        },
                    }
                }
            });
        }
    });
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/trader/v1/userPreference"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "streamerInfo": [{
                "streamerSocketUrl": url,
                "schwabClientCustomerId": "test-customer",
                "schwabClientCorrelId": "test-correl",
                "schwabClientChannel": "N9",
                "schwabClientFunctionId": "APIAPP",
            }],
        })))
        .mount(&server)
        .await;
    (server, accepted)
}

async fn next(conns: &mut mpsc::UnboundedReceiver<Conn>) -> Conn {
    tokio::time::timeout(HANG, conns.recv())
        .await
        .expect("a connection in time")
        .expect("the listener is up")
}

fn data(service: &str, content: &Value) -> Value {
    json!({"data": [{"service": service, "timestamp": 1_715_908_546_054_i64, "command": "SUBS", "content": [content]}]})
}

/// Schwab's chart `VOLUME` is a float that can miss its whole count
/// (24 of ~90 TSLA minutes on 2026-10-20): that bar too goes out closed, its
/// volume the nearest whole share.
#[tokio::test]
async fn login_presents_the_token_and_a_chart_frame_is_a_closed_bar() {
    let (server, mut conns) = streamer().await;
    let stream = SchwabStream::of(client(&server));
    let mut bars = stream
        .subscribe_bars(&it("equity:AAPL"), Timeframe::OneMinute, None)
        .await
        .expect("subscribed");
    let mut conn = next(&mut conns).await;
    let login = conn.logged_in().await;
    assert_eq!(login["parameters"]["Authorization"], "test-access");
    assert_eq!(login["parameters"]["SchwabClientChannel"], "N9");
    assert_eq!(login["parameters"]["SchwabClientFunctionId"], "APIAPP");
    assert_eq!(login["SchwabClientCustomerId"], "test-customer");
    let subs = conn.request("CHART_EQUITY", "SUBS").await;
    assert_eq!(subs["parameters"]["keys"], "AAPL");
    assert_eq!(subs["parameters"]["fields"], "0,1,2,3,4,5,6,7,8");
    conn.send(&data(
        "CHART_EQUITY",
        &json!({"seq": 0, "key": "AAPL", "1": 779, "2": 100.5, "3": 101.0, "4": 100.5,
                "5": 100.75, "6": 26.0, "7": 1_715_903_940_000_i64, "8": 19859}),
    ));
    let event = tokio::time::timeout(HANG, bars.recv())
        .await
        .expect("a bar in time")
        .expect("open");
    let BarEvent::Live(snapshot) = event else {
        panic!("{event:?}")
    };
    assert!(snapshot.is_closed);
    assert_eq!(snapshot.symbol, "AAPL");
    assert_eq!(snapshot.bar.time, 1_715_903_940);
    assert_eq!(snapshot.bar.close.to_string(), "100.75");
    conn.send(&data(
        "CHART_EQUITY",
        &json!({"seq": 0, "key": "AAPL", "1": 780, "2": 250.1, "3": 250.4, "4": 250.0,
                "5": 250.2, "6": 1234.0000001, "7": T0 * 1000, "8": 19859}),
    ));
    let missed = self::snapshot(&mut bars).await;
    assert!(missed.is_closed);
    assert_eq!(missed.bar.time, T0);
    assert_eq!(missed.bar.volume, rust_decimal::Decimal::from(1234));
    assert!(
        stream
            .subscribe_bars(&it("equity:AAPL"), Timeframe::FiveMinute, None)
            .await
            .is_err()
    );
}

/// A level-one frame carries only the fields that changed: each row out is
/// the whole quote so far, named.
#[tokio::test]
async fn a_quote_frame_merges_into_the_whole_quote() {
    let (server, mut conns) = streamer().await;
    let stream = SchwabStream::of(client(&server));
    let mut quotes = stream
        .subscribe(Service::LevelOneFutures, &it("future:ESZ26"))
        .expect("subscribed");
    let mut conn = next(&mut conns).await;
    conn.logged_in().await;
    let subs = conn.request("LEVELONE_FUTURES", "SUBS").await;
    assert_eq!(subs["parameters"]["keys"], "/ESZ26");
    conn.send(&data(
        "LEVELONE_FUTURES",
        &json!({"key": "/ESZ26", "1": 6000.25, "2": 6000.5}),
    ));
    conn.send(&data(
        "LEVELONE_FUTURES",
        &json!({"key": "/ESZ26", "3": 6000.5}),
    ));
    let first = quotes.recv().await.expect("a row");
    assert_eq!(first["BID_PRICE"], 6000.25);
    let second = quotes.recv().await.expect("a row");
    assert_eq!(
        (
            second["BID_PRICE"].clone(),
            second["ASK_PRICE"].clone(),
            second["LAST_PRICE"].clone()
        ),
        (json!(6000.25), json!(6000.5), json!(6000.5))
    );
    assert_eq!(second["key"], "/ESZ26");
}

#[tokio::test]
async fn a_book_frame_names_its_levels_and_account_activity_rides_the_correl_id() {
    let (server, mut conns) = streamer().await;
    let stream = SchwabStream::of(client(&server));
    let mut book = stream
        .subscribe(Service::NasdaqBook, &it("equity:AAPL"))
        .expect("subscribed");
    let mut conn = next(&mut conns).await;
    conn.logged_in().await;
    conn.request("NASDAQ_BOOK", "SUBS").await;
    let mut activity = stream.account_activity();
    let added = conn.request("ACCT_ACTIVITY", "ADD").await;
    assert_eq!(added["parameters"]["keys"], "test-correl");
    conn.send(&data(
        "NASDAQ_BOOK",
        &json!({"key": "AAPL", "1": 1_715_908_546_000_i64,
                "2": [{"0": 190.0, "1": 300, "2": 2, "3": [{"0": "NSDQ", "1": 200, "2": 7}]}],
                "3": [{"0": 190.1, "1": 100, "2": 1, "3": []}]}),
    ));
    let row = book.recv().await.expect("a book");
    assert_eq!(row["BIDS"][0]["BID_PRICE"], 190.0);
    assert_eq!(row["BIDS"][0]["NUM_BIDS"], 2);
    assert_eq!(row["BIDS"][0]["BIDS"][0]["EXCHANGE"], "NSDQ");
    assert_eq!(row["BIDS"][0]["BIDS"][0]["BID_VOLUME"], 200);
    assert_eq!(row["ASKS"][0]["ASK_PRICE"], 190.1);
    conn.send(&data(
        "ACCT_ACTIVITY",
        &json!({"seq": 1, "key": "test-correl", "1": "00001234", "2": "OrderEntryRequest", "3": "{}"}),
    ));
    let event = activity.recv().await.expect("an activity");
    assert_eq!(event["MESSAGE_TYPE"], "OrderEntryRequest");
}

/// A dropped socket is dialled again, logged in afresh, and every held
/// subscription sent again in one SUBS per service. Every connect, the first
/// and each redial, wakes an account-activity consumer, so its reconcile
/// reads what the gap missed.
#[tokio::test]
async fn a_lost_socket_reconnects_resubscribes_and_wakes_account_activity() {
    let (server, mut conns) = streamer().await;
    let stream = SchwabStream::of(client(&server));
    let mut quotes = stream
        .subscribe(Service::LevelOneEquities, &it("equity:AAPL"))
        .expect("subscribed");
    let mut activity = stream.account_activity();
    let heard = async |activity: &mut broadcast::Receiver<Value>| {
        let row = tokio::time::timeout(HANG, activity.recv())
            .await
            .expect("a wake")
            .expect("a row");
        assert_eq!(row["status"], "connected", "{row}");
    };
    let mut first = next(&mut conns).await;
    first.logged_in().await;
    first.request("LEVELONE_EQUITIES", "SUBS").await;
    first.request("ACCT_ACTIVITY", "SUBS").await;
    heard(&mut activity).await;
    let _more = stream
        .subscribe(Service::LevelOneEquities, &it("equity:MSFT"))
        .expect("subscribed");
    first.request("LEVELONE_EQUITIES", "ADD").await;
    first.push.send(None).expect("closed");
    let mut second = next(&mut conns).await;
    second.logged_in().await;
    let subs = second.request("LEVELONE_EQUITIES", "SUBS").await;
    let mut keys: Vec<&str> = subs["parameters"]["keys"]
        .as_str()
        .unwrap()
        .split(',')
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["AAPL", "MSFT"]);
    second.request("ACCT_ACTIVITY", "SUBS").await;
    heard(&mut activity).await;
    second.send(&data(
        "LEVELONE_EQUITIES",
        &json!({"key": "AAPL", "3": 190.5}),
    ));
    let row = tokio::time::timeout(HANG, quotes.recv())
        .await
        .expect("a row in time")
        .expect("open");
    assert_eq!(row["LAST_PRICE"], 190.5);
}

/// A feed that dropped and was redialled says so between the two sessions' trades: what
/// traded meanwhile is unknown. The new session's first quote states its trade again.
#[tokio::test]
async fn a_redialled_feed_says_it_broke() {
    use taji_plugin::vendor::{Source as _, TickAsk, TickEvent, tick_channel};
    let (server, mut conns) = streamer().await;
    let client = client(&server);
    let schwab = crate::source::Schwab::over(client.clone(), SchwabStream::of(client));
    let ask = TickAsk {
        class: InstrumentClass::Equity,
        product: DataProduct::Quotes,
        asked: it("equity:AAPL"),
        from: None,
        expiry: None,
        right: None,
        strike_min: None,
        strike_max: None,
        words: Default::default(),
        session: taji_plugin::vendor::brokerage::EquitySession::Regular,
    };
    let cx = taji_plugin::Cx::new(crate::ID, taji_plugin::Post::new(|_| {}));
    let (tx, mut rows) = tick_channel(8);
    let _task = schwab.open_ticks(&cx, &ask, tx).expect("opened");
    let mut heard = Vec::new();
    for _ in 0..2 {
        let mut conn = next(&mut conns).await;
        conn.logged_in().await;
        conn.request("LEVELONE_EQUITIES", "SUBS").await;
        conn.send(&data(
            "LEVELONE_EQUITIES",
            &json!({"key": "AAPL", "1": 100, "2": 102, "3": 101, "9": 1, "35": 1_715_908_546_000_i64}),
        ));
        loop {
            let row = tokio::time::timeout(HANG, rows.recv()).await;
            heard.push(match row.expect("a frame") {
                Ok(TickEvent::Trade(trade)) => format!("trade {}", trade.price),
                Ok(TickEvent::Quote(_)) => break,
                Ok(TickEvent::Shut(_)) => "shut".into(),
                other => format!("{other:?}"),
            });
        }
        conn.push.send(None).expect("closed");
    }
    assert_eq!(heard, ["trade 101", "shut", "trade 101"]);
}

/// A notice that ends the session (another login took it, code 12) is a
/// reconnect, logged in and subscribed afresh, never silence; one at each
/// connect is redialled further apart each time, never every second: two
/// clients would evict each other forever.
#[tokio::test]
async fn a_session_another_login_ends_at_each_connect_reconnects_and_backs_off() {
    let (server, mut conns) = streamer().await;
    let _held = hold_clock();
    let stream = SchwabStream::of(client(&server));
    let _quotes = stream
        .subscribe(Service::LevelOneEquities, &it("equity:AAPL"))
        .expect("subscribed");
    let mut conn = next(&mut conns).await;
    for wait in [1, 2].map(Duration::from_secs) {
        conn.logged_in().await;
        conn.request("LEVELONE_EQUITIES", "SUBS").await;
        let msft = stream
            .subscribe(Service::LevelOneEquities, &it("equity:MSFT"))
            .expect("subscribed");
        conn.send(&json!({"notify": [{"service": "ADMIN", "timestamp": 0,
            "content": {"code": 12, "msg": "Connection closed: another login"}}]}));
        while conn.got.recv().await.is_some() {}
        // The client hung up and waits; its redial starts by letting go of what nobody holds.
        drop(msft);
        advance(wait - Duration::from_millis(1)).await;
        assert_eq!(stream.spend().used, 2, "redialled inside {wait:?}");
        advance(Duration::from_millis(2)).await;
        assert_eq!(stream.spend().used, 1, "still waiting past {wait:?}");
        conn = next(&mut conns).await;
    }
}

/// A SUBS or ADD the streamer refuses lapses that request's consumers with
/// Schwab's words; the others it took stream on.
#[tokio::test]
async fn a_refused_subscription_lapses_its_consumers() {
    let (server, mut conns) = streamer().await;
    let stream = SchwabStream::of(client(&server));
    let mut aapl = stream
        .subscribe(Service::LevelOneEquities, &it("equity:AAPL"))
        .expect("subscribed");
    let mut conn = next(&mut conns).await;
    conn.logged_in().await;
    let subs = conn.request("LEVELONE_EQUITIES", "SUBS").await;
    let mut msft = stream
        .subscribe(Service::LevelOneEquities, &it("equity:MSFT"))
        .expect("subscribed");
    let added = conn.request("LEVELONE_EQUITIES", "ADD").await;
    let answer = |request: &Value, code: i64, msg: &str| {
        json!({"response": [{
            "service": "LEVELONE_EQUITIES", "command": request["command"],
            "requestid": request["requestid"], "content": {"code": code, "msg": msg},
        }]})
    };
    conn.send(&answer(&subs, 0, "SUBS command succeeded"));
    conn.send(&answer(&added, 19, "Reached symbol limit"));
    let row = tokio::time::timeout(HANG, msft.recv())
        .await
        .expect("a lapse in time")
        .expect("open");
    assert_eq!(row["status"], "lapsed", "{row}");
    assert!(
        row["message"]
            .as_str()
            .is_some_and(|why| why.contains("Reached symbol limit")),
        "{row}"
    );
    conn.send(&data(
        "LEVELONE_EQUITIES",
        &json!({"key": "AAPL", "3": 190.5}),
    ));
    let row = tokio::time::timeout(HANG, aapl.recv())
        .await
        .expect("a row in time")
        .expect("open");
    assert_eq!(row["LAST_PRICE"], 190.5);
}

/// A lost socket is redialled 1 s, 2 s, … up to a minute apart, for as long
/// as a consumer holds it; only a dead sign-in stops it.
#[test]
fn reconnects_back_off_to_a_minute_and_never_give_up() {
    let lost = Session::Lost("dropped".into());
    assert_eq!(retry(1, &lost), Some(Duration::from_secs(1)));
    for attempt in 1..=1000 {
        let delay = retry(attempt, &lost).expect("never gives up");
        assert!(delay <= Duration::from_secs(60), "{attempt}: {delay:?}");
    }
    assert_eq!(retry(1000, &lost), Some(Duration::from_secs(60)));
    assert_eq!(retry(1, &Session::Relink), None);
}

/// A socket that answers nothing past its heartbeats is held, past the read
/// deadline too; one silent for the deadline is lost.
#[tokio::test(start_paused = true)]
async fn heartbeats_hold_the_socket_past_the_read_deadline() {
    let beat = json!({"notify": [{"heartbeat": "1715908546000"}]}).to_string();
    let beats = futures_util::stream::iter(0..5).then(|_| async {
        tokio::time::sleep(READ_DEADLINE * 2 / 3).await;
        Ok(Message::text(beat.as_str()))
    });
    let mut socket = Box::pin(beats.chain(futures_util::stream::pending()));
    let mut heard = tokio::time::Instant::now();
    for _ in 0..5 {
        let frame = next_frame(&mut socket, &mut heard, READ_DEADLINE).await;
        assert!(frame.is_ok(), "a heartbeat holds the socket");
    }
    let lost = next_frame(&mut socket, &mut heard, READ_DEADLINE).await;
    assert!(matches!(lost, Err(Session::Lost(_))));
    assert_eq!(heard.elapsed(), READ_DEADLINE);
}

/// A socket silent for the read deadline is redialled.
#[tokio::test]
async fn a_silent_socket_is_redialled_at_the_read_deadline() {
    let (server, mut conns) = streamer().await;
    let _held = hold_clock();
    let stream = SchwabStream::of(client(&server));
    let _quotes = stream
        .subscribe(Service::LevelOneEquities, &it("equity:AAPL"))
        .expect("subscribed");
    let mut first = next(&mut conns).await;
    first.logged_in().await;
    first.request("LEVELONE_EQUITIES", "SUBS").await;
    let (began, ms) = (tokio::time::Instant::now(), Duration::from_millis(1));
    advance(READ_DEADLINE + ms).await;
    while first.got.recv().await.is_some() {}
    advance(BASE_BACKOFF + ms).await;
    let mut second = next(&mut conns).await;
    let waited = READ_DEADLINE + BASE_BACKOFF + 2 * ms;
    assert_eq!(began.elapsed(), waited, "not at the deadline");
    second.logged_in().await;
    second.request("LEVELONE_EQUITIES", "SUBS").await;
}

#[test]
fn a_symbol_schwab_cannot_spell_is_refused() {
    let stream = SchwabStream::of(crate::SchwabClient::new(
        "http://127.0.0.1:9",
        crate::TokenStore::new(crate::auth::tests::login(None), "http://127.0.0.1:9"),
    ));
    assert!(
        stream
            .subscribe(Service::LevelOneEquities, &it("crypto:BTC/USD"))
            .is_err()
    );
    assert!(
        stream
            .subscribe(Service::ChartEquity, &it("equity:AAPL"))
            .is_err()
    );
}

/// Every field schwab-py numbers for a level-one service is named here, its
/// last by its own number.
#[test]
fn every_level_one_field_is_named() {
    for (service, last, name) in [
        (
            Service::LevelOneEquities,
            51,
            "POST_MARKET_NET_CHANGE_PERCENT",
        ),
        (Service::LevelOneOptions, 55, "EXERCISE_TYPE"),
        (Service::LevelOneFutures, 40, "SETTLEMENT_DATE"),
        (Service::LevelOneFuturesOptions, 31, "EXCHANGE_NAME"),
    ] {
        let row = label(service, &json!({"key": "K", last.to_string(): 1}));
        assert_eq!(row[name], 1, "{service:?}: {row}");
    }
}

/// A screener subscribes on its own key (`<index>_<sort>_<frequency>`) and
/// its rows are named; an unknown key word is refused before any frame.
#[tokio::test]
async fn a_screener_subscribes_on_its_key_and_its_rows_are_named() {
    let (server, mut conns) = streamer().await;
    let stream = SchwabStream::of(client(&server));
    let mut rows = stream
        .screener(Service::ScreenerEquity, "$SPX", "VOLUME", 60)
        .expect("subscribed");
    let mut conn = next(&mut conns).await;
    conn.logged_in().await;
    let subs = conn.request("SCREENER_EQUITY", "SUBS").await;
    assert_eq!(subs["parameters"]["keys"], "$SPX_VOLUME_60");
    conn.send(&data(
        "SCREENER_EQUITY",
        &json!({"key": "$SPX_VOLUME_60", "1": 1_715_908_546_000_i64, "2": "VOLUME", "3": 60,
                "4": [{"symbol": "AAPL", "volume": 1000}]}),
    ));
    let row = tokio::time::timeout(HANG, rows.recv())
        .await
        .expect("a row in time")
        .expect("open");
    assert_eq!(row["SORT_FIELD"], "VOLUME");
    assert_eq!(row["ITEMS"][0]["symbol"], "AAPL");
    assert!(
        stream
            .screener(Service::ScreenerOption, "$SPX", "SIDEWAYS", 60)
            .is_err()
    );
    assert!(
        stream
            .screener(Service::LevelOneEquities, "$SPX", "VOLUME", 60)
            .is_err()
    );
}

/// A chart row reads its price as the vendor's number's shortest text; a
/// fractional volume is rounded to whole shares.
#[test]
fn a_chart_row_reads_exactly_and_a_share_is_whole() {
    let read = |volume: f64| {
        chart_bar(&json!({
            "CHART_TIME_MILLIS": 1_790_947_800_000_i64,
            "OPEN_PRICE": 1234.5678901, "HIGH_PRICE": 1234.5678901,
            "LOW_PRICE": 1234.5678901, "CLOSE_PRICE": 1234.5678901,
            "VOLUME": volume,
        }))
    };
    let bar = read(100.0).expect("a whole share count");
    assert_eq!(bar.close.to_string(), "1234.5678901");
    assert_eq!(read(10.5).expect("a bar").volume.to_string(), "10");
    for class in [InstrumentClass::Equity, InstrumentClass::Future] {
        crate::source::tests::holds(class, DataProduct::Bars, std::slice::from_ref(&bar));
    }
}

/// A minute's open, in UTC seconds.
const T0: i64 = 1_790_947_800;

/// A `LEVELONE_EQUITIES` content element from field names.
fn l1(key: &str, fields: &[(&str, Value)]) -> Value {
    named(LEVELONE_EQUITIES, key, fields)
}

/// A content element of the service numbering `names`, from field names.
fn named(names: &[&str], key: &str, fields: &[(&str, Value)]) -> Value {
    let mut row = json!({"key": key});
    for (name, value) in fields {
        let n = names.iter().position(|f| f == name).expect("a field");
        row[n.to_string()] = value.clone();
    }
    row
}

/// A trade: its last price, its time `at` seconds past [`T0`], the day's
/// volume.
fn trade(key: &str, last: f64, at: i64, total: i64) -> Value {
    data(
        "LEVELONE_EQUITIES",
        &l1(
            key,
            &[
                ("LAST_PRICE", json!(last)),
                ("TRADE_TIME_MILLIS", json!((T0 + at) * 1000)),
                ("TOTAL_VOLUME", json!(total)),
            ],
        ),
    )
}

fn chart_row(key: &str, minute: i64, ohlcv: [f64; 5]) -> Value {
    let [o, h, l, c, v] = ohlcv;
    data(
        "CHART_EQUITY",
        &json!({"seq": 0, "key": key, "1": 1, "2": o, "3": h, "4": l, "5": c, "6": v,
                "7": minute * 1000, "8": 19859}),
    )
}

async fn snapshot(
    bars: &mut broadcast::Receiver<BarEvent>,
) -> taji_plugin::vendor::types::BarSnapshot {
    let event = tokio::time::timeout(HANG, bars.recv())
        .await
        .expect("a bar in time")
        .expect("open");
    let BarEvent::Live(snapshot) = event else {
        panic!("{event:?}")
    };
    snapshot
}

fn ohlcv(bar: &taji_plugin::vendor::types::BarSnapshot) -> [String; 5] {
    let b = &bar.bar;
    [b.open, b.high, b.low, b.close, b.volume].map(|d| d.normalize().to_string())
}

/// A chart subscription and its level-one trades on the one socket, past
/// the level-one snapshot that sets the volume baseline.
/// The wall clock a minute into [`T0`].
fn at_t0() -> i64 {
    T0 + 60
}

type Charted = (
    MockServer,
    SchwabStream,
    Conn,
    broadcast::Receiver<BarEvent>,
);

async fn charted(key: &str) -> Charted {
    charted_within(key, CHART_GRACE).await
}

/// [`charted`], a chart row warned of past `grace`.
async fn charted_within(key: &str, grace: Duration) -> Charted {
    let (server, mut conns) = streamer().await;
    let stream = SchwabStream::clocked(client(&server), READ_DEADLINE, grace, at_t0);
    let bars = stream
        .subscribe_bars(&it(&format!("equity:{key}")), Timeframe::OneMinute, None)
        .await
        .expect("subscribed");
    let mut conn = next(&mut conns).await;
    conn.logged_in().await;
    assert_eq!(
        conn.request("CHART_EQUITY", "SUBS").await["parameters"]["keys"],
        key
    );
    let quotes = conn.request("LEVELONE_EQUITIES", "SUBS").await;
    assert_eq!(quotes["parameters"]["keys"], key);
    conn.send(&data(
        "LEVELONE_EQUITIES",
        &l1(
            key,
            &[
                ("BID_PRICE", json!(98.9)),
                ("ASK_PRICE", json!(99.1)),
                ("LAST_PRICE", json!(99.0)),
                ("TRADE_TIME_MILLIS", json!((T0 - 30) * 1000)),
                ("TOTAL_VOLUME", json!(900)),
            ],
        ),
    ));
    (server, stream, conn, bars)
}

/// Level-one trades form the minute (open, high, low, close; volume off
/// `TOTAL_VOLUME`), sent forming; a bid or ask moving alone sends nothing;
/// the chart row is the minute's truth and seals it, so a late trade
/// stamped in it is dropped and its volume counts to no later minute. A
/// minute whose chart row never comes is never closed off its trades: the
/// next forms meanwhile, the next chart row seals both, and only chart rows
/// go out closed (the relay drops the held partial: `closes_every_bar`).
/// `TOTAL_VOLUME` dropping mid-minute (a session reset) re-bases the
/// minute's volume, which keeps what it counted.
#[tokio::test]
async fn level_one_trades_form_each_minute_and_only_a_chart_row_closes_it() {
    let (_server, _stream, conn, mut bars) = charted("AAPL").await;
    conn.send(&trade("AAPL", 100.0, 5, 1000));
    let first = snapshot(&mut bars).await;
    assert!(!first.is_closed);
    assert_eq!(first.bar.time, T0);
    assert_eq!(ohlcv(&first), ["100", "100", "100", "100", "100"]);
    conn.send(&data(
        "LEVELONE_EQUITIES",
        &l1("AAPL", &[("BID_PRICE", json!(99.9))]),
    ));
    conn.send(&trade("AAPL", 101.0, 20, 1300));
    let second = snapshot(&mut bars).await;
    assert_eq!(
        ohlcv(&second),
        ["100", "101", "100", "101", "400"],
        "no frame for the bid"
    );
    conn.send(&trade("AAPL", 99.5, 40, 1350));
    let third = snapshot(&mut bars).await;
    assert!(!third.is_closed);
    assert_eq!(ohlcv(&third), ["100", "101", "99.5", "99.5", "450"]);
    conn.send(&chart_row("AAPL", T0, [100.0, 101.2, 99.4, 99.6, 460.0]));
    let closed = snapshot(&mut bars).await;
    assert!(closed.is_closed);
    assert_eq!(closed.bar.time, T0);
    assert_eq!(ohlcv(&closed), ["100", "101.2", "99.4", "99.6", "460"]);
    conn.send(&trade("AAPL", 102.0, 58, 1360));
    conn.send(&trade("AAPL", 100.5, 62, 1400));
    let next_minute = snapshot(&mut bars).await;
    assert!(!next_minute.is_closed);
    assert_eq!(next_minute.bar.time, T0 + 60, "the late trade sent nothing");
    assert_eq!(
        ohlcv(&next_minute),
        ["100.5", "100.5", "100.5", "100.5", "40"]
    );

    // T0 + 60's chart row never comes.
    conn.send(&trade("AAPL", 100.5, 125, 1410));
    let forming = snapshot(&mut bars).await;
    assert!(!forming.is_closed);
    assert_eq!(forming.bar.time, T0 + 120);
    conn.send(&chart_row(
        "AAPL",
        T0 + 120,
        [100.4, 100.6, 100.4, 100.5, 12.0],
    ));
    let closed = snapshot(&mut bars).await;
    assert!(closed.is_closed);
    assert_eq!(
        closed.bar.time,
        T0 + 120,
        "the chart's own minute, never T0 + 60's partial"
    );
    conn.send(&trade("AAPL", 100.75, 185, 1510));
    let next = snapshot(&mut bars).await;
    assert!(!next.is_closed);
    assert_eq!(next.bar.time, T0 + 180);

    assert_eq!(ohlcv(&next)[4], "100");
    conn.send(&trade("AAPL", 100.1, 190, 50));
    assert_eq!(ohlcv(&snapshot(&mut bars).await)[4], "100");
    conn.send(&trade("AAPL", 100.2, 195, 80));
    assert_eq!(ohlcv(&snapshot(&mut bars).await)[4], "130");
}

/// The first row after subscribing or a connect is the day so far: it sets
/// the volume baseline and forms no bar, so the first trade's minute counts
/// only what traded since. A minute forming when the socket dropped starts
/// over, what the gap traded in no bar.
#[tokio::test]
async fn a_connects_first_row_only_sets_the_baseline_and_the_minute_starts_over() {
    let (server, mut conns) = streamer().await;
    let stream = SchwabStream::clocked(client(&server), READ_DEADLINE, CHART_GRACE, at_t0);
    let mut bars = stream
        .subscribe_bars(&it("equity:AAPL"), Timeframe::OneMinute, None)
        .await
        .expect("subscribed");
    let mut conn = next(&mut conns).await;
    conn.logged_in().await;
    conn.request("LEVELONE_EQUITIES", "SUBS").await;
    conn.send(&trade("AAPL", 100.0, 5, 5_000_000));
    conn.send(&trade("AAPL", 100.25, 7, 5_000_100));
    let first = snapshot(&mut bars).await;
    assert_eq!(first.bar.time, T0, "the snapshot formed nothing");
    assert_eq!(
        ohlcv(&first),
        ["100.25", "100.25", "100.25", "100.25", "100"]
    );
    conn.push.send(None).expect("closed");
    let mut second = next(&mut conns).await;
    second.logged_in().await;
    second.request("LEVELONE_EQUITIES", "SUBS").await;
    second.send(&trade("AAPL", 101.0, 20, 5_005_000));
    second.send(&trade("AAPL", 101.5, 25, 5_005_100));
    let reformed = snapshot(&mut bars).await;
    assert!(!reformed.is_closed);
    assert_eq!(
        ohlcv(&reformed),
        ["101.5", "101.5", "101.5", "101.5", "100"]
    );
}

/// The next minute forms on its first trade, never held for the last
/// minute's chart row (2026-10-21: a held bar reads as lag). That row, within
/// the grace or past it and warned of, lands after it, closed, sends no frame
/// but its own, and the minute forming goes on from where it was.
#[tokio::test]
async fn the_next_minute_forms_before_the_last_ones_chart_row_however_late_that_lands() {
    for (case, grace) in [
        ("within the grace", CHART_GRACE),
        ("past the grace", Duration::ZERO),
    ] {
        eprintln!("case: {case}");
        let (_server, _stream, conn, mut bars) = charted_within("AAPL", grace).await;
        conn.send(&trade("AAPL", 100.0, 30, 1000));
        assert_eq!(snapshot(&mut bars).await.bar.time, T0, "{case}");
        conn.send(&trade("AAPL", 100.5, 61, 1010));
        let first = snapshot(&mut bars).await;
        assert!(!first.is_closed, "{case}: T0+60 forms before T0's close");
        assert_eq!(first.bar.time, T0 + 60, "{case}");
        assert_eq!(
            ohlcv(&first),
            ["100.5", "100.5", "100.5", "100.5", "10"],
            "{case}"
        );
        conn.send(&trade("AAPL", 100.75, 62, 1020));
        let second = snapshot(&mut bars).await;
        assert!(!second.is_closed, "{case}: still sent");
        assert_eq!(
            ohlcv(&second),
            ["100.5", "100.75", "100.5", "100.75", "20"],
            "{case}"
        );
        conn.send(&chart_row("AAPL", T0, [100.0, 100.0, 100.0, 100.0, 100.0]));
        let closed = snapshot(&mut bars).await;
        assert!(closed.is_closed, "{case}");
        assert_eq!(
            closed.bar.time, T0,
            "{case}: the late close, after T0+60's frames"
        );
        conn.send(&trade("AAPL", 100.25, 63, 1030));
        let on = snapshot(&mut bars).await;
        assert!(!on.is_closed, "{case}");
        assert_eq!(
            ohlcv(&on),
            ["100.5", "100.75", "100.25", "100.25", "30"],
            "{case}: the seal kept the minute forming"
        );
    }
}

/// Bars and quotes share the one session; unsubscribing a chart drops its
/// level-one trades unless a quote consumer still holds them.
#[tokio::test]
async fn a_chart_unsubscribed_lets_go_of_its_trades_unless_quotes_hold_them() {
    let (server, mut conns) = streamer().await;
    let stream = SchwabStream::of(client(&server));
    let _quotes = stream
        .subscribe(Service::LevelOneEquities, &it("equity:AAPL"))
        .expect("subscribed");
    let mut conn = next(&mut conns).await;
    conn.logged_in().await;
    conn.request("LEVELONE_EQUITIES", "SUBS").await;
    let _aapl = stream
        .subscribe_bars(&it("equity:AAPL"), Timeframe::OneMinute, None)
        .await
        .expect("subscribed");
    let _msft = stream
        .subscribe_bars(&it("equity:MSFT"), Timeframe::OneMinute, None)
        .await
        .expect("subscribed");
    assert_eq!(
        conn.request("CHART_EQUITY", "ADD").await["parameters"]["keys"],
        "AAPL"
    );
    assert_eq!(
        conn.request("CHART_EQUITY", "ADD").await["parameters"]["keys"],
        "MSFT"
    );
    assert_eq!(
        conn.request("LEVELONE_EQUITIES", "ADD").await["parameters"]["keys"],
        "MSFT"
    );
    assert!(conns.try_recv().is_err(), "one stream session");
    stream
        .unsubscribe(&it("equity:MSFT"), Timeframe::OneMinute)
        .await
        .expect("unsubscribed");
    assert_eq!(
        conn.request("CHART_EQUITY", "UNSUBS").await["parameters"]["keys"],
        "MSFT"
    );
    assert_eq!(
        conn.request("LEVELONE_EQUITIES", "UNSUBS").await["parameters"]["keys"],
        "MSFT"
    );
    stream
        .unsubscribe(&it("equity:AAPL"), Timeframe::OneMinute)
        .await
        .expect("unsubscribed");
    assert_eq!(
        conn.request("CHART_EQUITY", "UNSUBS").await["parameters"]["keys"],
        "AAPL"
    );
    let _book = stream
        .subscribe(Service::NasdaqBook, &it("equity:AAPL"))
        .expect("subscribed");
    conn.request("NASDAQ_BOOK", "ADD").await;
    assert!(
        !conn.seen.iter().any(|r| r["service"] == "LEVELONE_EQUITIES"
            && r["command"] == "UNSUBS"
            && r["parameters"]["keys"] == "AAPL"),
        "the quote consumer still holds AAPL's level one"
    );
    assert!(conns.try_recv().is_err(), "one stream session");
}

/// Only an advancing trade time is a trade: overnight, yesterday's last
/// trade and a volume reset send nothing, nor a trade a minute behind the
/// clock or a volume that moves alone.
#[tokio::test]
async fn only_a_trade_time_advancing_near_the_clock_forms_the_minute() {
    let (server, mut conns) = streamer().await;
    let stream = SchwabStream::clocked(client(&server), READ_DEADLINE, CHART_GRACE, at_t0);
    let mut bars = stream
        .subscribe_bars(&it("equity:AAPL"), Timeframe::OneMinute, None)
        .await
        .expect("subscribed");
    let mut conn = next(&mut conns).await;
    conn.logged_in().await;
    conn.request("LEVELONE_EQUITIES", "SUBS").await;
    let yesterday = -86_400 + 19 * 60;
    conn.send(&trade("AAPL", 99.0, yesterday, 50_000_000));
    conn.send(&data(
        "LEVELONE_EQUITIES",
        &l1("AAPL", &[("TOTAL_VOLUME", json!(0))]),
    ));
    conn.send(&trade("AAPL", 99.1, yesterday + 30, 10));
    conn.send(&data(
        "LEVELONE_EQUITIES",
        &l1(
            "AAPL",
            &[("TOTAL_VOLUME", json!(20)), ("LAST_PRICE", json!(99.2))],
        ),
    ));
    conn.send(&trade("AAPL", 100.0, 5, 30));
    let first = snapshot(&mut bars).await;
    assert_eq!(first.bar.time, T0);
    assert_eq!(ohlcv(&first), ["100", "100", "100", "100", "10"]);
    conn.send(&data(
        "LEVELONE_EQUITIES",
        &l1("AAPL", &[("TOTAL_VOLUME", json!(40))]),
    ));
    conn.send(&data(
        "LEVELONE_EQUITIES",
        &l1("AAPL", &[("LAST_PRICE", json!(101.0))]),
    ));
    conn.send(&trade("AAPL", 100.5, 8, 45));
    let second = snapshot(&mut bars).await;
    assert_eq!(
        ohlcv(&second),
        ["100", "100.5", "100", "100.5", "25"],
        "neither the volume nor the price moving alone was a trade"
    );
}

/// A front future (`@ES`, Schwab's `/ES`) forms and closes off rows keyed
/// by the front or by the contract it resolves to (`/ESZ26`).
#[tokio::test]
async fn a_front_future_forms_off_rows_keyed_by_it_or_its_contract() {
    let (server, mut conns) = streamer().await;
    let stream = SchwabStream::clocked(client(&server), READ_DEADLINE, CHART_GRACE, at_t0);
    let mut bars = stream
        .subscribe_bars(&it("continuous:@ES"), Timeframe::OneMinute, None)
        .await
        .expect("subscribed");
    let mut conn = next(&mut conns).await;
    conn.logged_in().await;
    assert_eq!(
        conn.request("CHART_FUTURES", "SUBS").await["parameters"]["keys"],
        "/ES"
    );
    assert_eq!(
        conn.request("LEVELONE_FUTURES", "SUBS").await["parameters"]["keys"],
        "/ES"
    );
    let futures = |key: &str, last: f64, at: i64, total: i64| {
        data(
            "LEVELONE_FUTURES",
            &named(
                LEVELONE_FUTURES,
                key,
                &[
                    ("LAST_PRICE", json!(last)),
                    ("TRADE_TIME_MILLIS", json!((T0 + at) * 1000)),
                    ("TOTAL_VOLUME", json!(total)),
                ],
            ),
        )
    };
    conn.send(&futures("/ES", 6000.0, -30, 100_000));
    conn.send(&futures("/ESZ26", 6000.25, 5, 100_040));
    let forming = snapshot(&mut bars).await;
    assert!(!forming.is_closed);
    assert_eq!(forming.symbol, "@ES");
    assert_eq!(
        ohlcv(&forming),
        ["6000.25", "6000.25", "6000.25", "6000.25", "40"]
    );
    conn.send(&futures("/ES", 6000.5, 9, 100_050));
    assert_eq!(ohlcv(&snapshot(&mut bars).await)[3], "6000.5");
    conn.send(&data(
        "CHART_FUTURES",
        &json!({"key": "/ESZ26", "1": T0 * 1000, "2": 6000.0, "3": 6000.75, "4": 5999.75,
                "5": 6000.5, "6": 61.0}),
    ));
    let closed = snapshot(&mut bars).await;
    assert!(closed.is_closed);
    assert_eq!(closed.bar.time, T0);
    conn.send(&data(
        "CHART_FUTURES",
        &json!({"key": "/ES", "1": (T0 + 60) * 1000, "2": 6000.5, "3": 6000.5, "4": 6000.5,
                "5": 6000.5, "6": 3.0}),
    ));
    assert_eq!(snapshot(&mut bars).await.bar.time, T0 + 60);
}

/// The prune keeps a chart's level one after a quote consumer drops it
/// without unsubscribing, the trades still forming the minute; once the
/// chart goes the same way, both are let go.
#[tokio::test]
async fn the_prune_keeps_a_held_charts_level_one() {
    let (server, mut conns) = streamer().await;
    let stream = SchwabStream::clocked(client(&server), READ_DEADLINE, CHART_GRACE, at_t0);
    let quotes = stream
        .subscribe(Service::LevelOneEquities, &it("equity:AAPL"))
        .expect("subscribed");
    let _book = stream
        .subscribe(Service::NasdaqBook, &it("equity:AAPL"))
        .expect("subscribed");
    let mut bars = stream
        .subscribe_bars(&it("equity:AAPL"), Timeframe::OneMinute, None)
        .await
        .expect("subscribed");
    let mut conn = next(&mut conns).await;
    conn.logged_in().await;
    conn.request("CHART_EQUITY", "SUBS").await;
    drop(quotes);
    let pruned = async || {
        tokio::time::pause();
        tokio::time::advance(PRUNE).await;
        tokio::time::resume();
    };
    pruned().await;
    conn.send(&trade("AAPL", 100.0, 1, 900));
    conn.send(&trade("AAPL", 100.0, 5, 1000));
    let forming = snapshot(&mut bars).await;
    assert_eq!(
        ohlcv(&forming)[4],
        "100",
        "the trades still reach the chart"
    );
    assert!(
        !conn
            .seen
            .iter()
            .any(|r| r["service"] == "LEVELONE_EQUITIES" && r["command"] == "UNSUBS"),
        "the held chart keeps its level one"
    );
    drop(bars);
    pruned().await;
    conn.request("CHART_EQUITY", "UNSUBS").await;
    assert_eq!(
        conn.request("LEVELONE_EQUITIES", "UNSUBS").await["parameters"]["keys"],
        "AAPL"
    );
}

/// The `stream` row counts the distinct symbols the socket carries: a chart
/// and its level-one trades once, account activity and a screener not at all;
/// none once every consumer is gone.
#[tokio::test]
async fn the_stream_row_counts_the_distinct_symbols_it_carries() {
    let (server, mut conns) = streamer().await;
    let stream = SchwabStream::of(client(&server));
    let row = stream.spend();
    assert_eq!(
        (row.name.as_str(), row.kind, row.used, row.quota),
        (
            "stream",
            taji_plugin::vendor::brokerage::queue::LimitKind::Symbols,
            0,
            None
        )
    );
    let bars = stream
        .subscribe_bars(&it("equity:AAPL"), Timeframe::OneMinute, None)
        .await
        .expect("subscribed");
    let book = (stream.subscribe(Service::NasdaqBook, &it("equity:MSFT"))).expect("subscribed");
    let activity = stream.account_activity();
    let screener =
        (stream.screener(Service::ScreenerEquity, "$SPX", "VOLUME", 5)).expect("subscribed");
    next(&mut conns).await.logged_in().await;
    assert_eq!(stream.spend().used, 2);
    drop((bars, book, activity, screener));
    stream
        .unsubscribe(&it("equity:AAPL"), Timeframe::OneMinute)
        .await
        .expect("unsubscribed");
    // Paused, so each look waits on no real time.
    tokio::time::pause();
    for _ in 0..1500 {
        if stream.spend().used == 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the pruned subscriptions never left the count");
}
