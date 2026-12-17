//! The stream against a fake md socket and a fake REST host: no credential,
//! no network, no venue.

use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use rust_decimal::Decimal;
use serde_json::json;
use taji_brokerage::Subject;
use taji_brokerage::queue::LimitKind;
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
use tokio_tungstenite::tungstenite::http::HeaderValue;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use taji_plugin::vendor::captured::{DEVICE_TOKEN, REFRESH_TOKEN};

const WAIT: Duration = Duration::from_secs(5);

/// One accepted md connection and its upgrade's headers.
struct Peer {
    ws: WebSocketStream<TcpStream>,
    protocol: String,
    origin: String,
}

impl Peer {
    /// The next client frame but a keepalive.
    async fn recv(&mut self) -> Value {
        self.recv_within(WAIT).await
    }

    /// The next client frame but a keepalive, each frame within `wait`.
    async fn recv_within(&mut self, wait: Duration) -> Value {
        loop {
            let message = tokio::time::timeout(wait, self.ws.next())
                .await
                .expect("a client frame")
                .expect("the socket is up")
                .expect("a frame");
            if let Message::Text(text) = message {
                let frame: Value = serde_json::from_str(text.as_str()).unwrap();
                if frame["type"] != "KEEPALIVE" {
                    return frame;
                }
            }
        }
    }

    async fn send(&mut self, frame: Value) {
        self.ws
            .send(Message::text(frame.to_string()))
            .await
            .unwrap();
    }

    /// The server's side of the handshake, `UNAUTHORIZED` first as measured;
    /// `authorize` false stops there. The `FEED_SETUP`s it took, in order.
    async fn handshake(&mut self, authorize: bool) -> Vec<Value> {
        assert_eq!(self.recv().await["type"], "SETUP");
        let auth = self.recv().await;
        assert_eq!(
            (auth["type"].as_str(), auth["token"].as_str()),
            (Some("AUTH"), Some("dx-token"))
        );
        self.send(json!({"type": "SETUP", "channel": 0, "keepaliveTimeout": 60, "acceptKeepaliveTimeout": 60, "version": "1.0-2.8.6", "source": "rh_md"})).await;
        self.send(json!({"type": "AUTH_STATE", "channel": 0, "state": "UNAUTHORIZED"}))
            .await;
        if !authorize {
            return Vec::new();
        }
        self.send(json!({"type": "AUTH_STATE", "channel": 0, "state": "AUTHORIZED"}))
            .await;
        for _ in Kind::ALL {
            let request = self.recv().await;
            assert_eq!(request["type"], "CHANNEL_REQUEST");
            self.send(json!({"type": "CHANNEL_OPENED", "channel": request["channel"], "service": "FEED", "version": 1, "parameters": {"contract": "AUTO", "subFormat": "LIST"}})).await;
        }
        let mut setups = Vec::new();
        for _ in Kind::ALL {
            let setup = self.recv().await;
            assert_eq!(setup["type"], "FEED_SETUP");
            setups.push(setup);
        }
        setups
    }

    async fn rows(&mut self, channel: u64, rows: Value) {
        self.send(json!({"type": "FEED_DATA", "channel": channel, "data": rows}))
            .await;
    }
}

/// A fake md socket: each connection it accepts, handed over.
async fn md() -> (String, mpsc::UnboundedReceiver<Peer>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "ws://{}/marketdata/streaming/legend/v2/",
        listener.local_addr().unwrap()
    );
    let (tx, rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok((tcp, _)) = listener.accept().await {
            let mut headers = (String::new(), String::new());
            let seen = &mut headers;
            // tungstenite's callback signature, not ours.
            #[allow(clippy::result_large_err)]
            let callback = |req: &Request, mut resp: Response| {
                let header = |name: &str| {
                    req.headers()
                        .get(name)
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or_default()
                        .to_string()
                };
                *seen = (header("sec-websocket-protocol"), header("origin"));
                resp.headers_mut()
                    .insert("sec-websocket-protocol", HeaderValue::from_static("bearer"));
                Ok(resp)
            };
            let ws = tokio_tungstenite::accept_hdr_async(tcp, callback)
                .await
                .unwrap();
            let (protocol, origin) = headers;
            let _ = tx.send(Peer {
                ws,
                protocol,
                origin,
            });
        }
    });
    (url, rx)
}

/// A REST host that grants and hands out a streaming token for `md`.
async fn rest(md: &str, grant: ResponseTemplate) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/oauth2/token/"))
        .respond_with(grant)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/marketdata/token/v1/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": "SUCCESS",
            "data": {"status": "SUCCESS", "data": {
                "token": "dx-token", "wss_url": md, "expiration": "x",
                "ttl_ms": "14400000", "dxfeed_id": "x",
            }},
        })))
        .mount(&server)
        .await;
    server
}

fn granted() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "access_token": "access-1", "refresh_token": "refresh-2", "expires_in": 734_000,
    }))
}

async fn stream(server: &MockServer, md: &str) -> RhWebStream {
    let (_, login) = taji_brokerage::egress::harness::fixed(
        "robinhood-web",
        &[DEVICE_TOKEN, REFRESH_TOKEN],
        &[(DEVICE_TOKEN, "device-1"), (REFRESH_TOKEN, "refresh-1")],
    );
    let client = WebClient::new(login).unwrap().at(&server.uri(), md);
    RhWebStream::new(Arc::new(client))
}

async fn peer(peers: &mut mpsc::UnboundedReceiver<Peer>) -> Peer {
    tokio::time::timeout(WAIT, peers.recv())
        .await
        .expect("a dial")
        .expect("the fake socket runs")
}

fn subject(text: &str) -> Subject {
    text.parse().unwrap()
}

async fn bar(rx: &mut broadcast::Receiver<BarEvent>) -> BarSnapshot {
    match tokio::time::timeout(WAIT, rx.recv())
        .await
        .unwrap()
        .unwrap()
    {
        BarEvent::Live(snapshot) => snapshot,
        other => panic!("{other:?}"),
    }
}

fn candle(time_ms: i64, flags: u64, close: f64) -> Value {
    json!({"close": close, "eventFlags": flags, "eventSymbol": "AAPL{=m,tho=false,a=m}", "eventType": "Candle", "eventTime": 0, "high": close, "impVolatility": "NaN", "low": close, "open": close, "openInterest": "NaN", "time": time_ms, "volume": 100.0, "vwap": close, "sequence": 0, "count": 3})
}

/// `server` lists `/MNQ` on `XCME`.
async fn list_mnq(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path("/arsenal/v1/futures/products"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"results": [
            {"id": "mnq-id", "symbol": "/MNQ:XCME", "displaySymbol": "/MNQ"},
        ]})))
        .mount(server)
        .await;
}

#[tokio::test]
async fn spellings_come_off_the_typed_item() {
    let (md, _peers) = md().await;
    let server = rest(&md, granted()).await;
    list_mnq(&server).await;
    let stream = stream(&server, &md).await;
    let spelled = |text: &str| stream.spell(&subject(text)).ok();
    let of = Series::Instrument;
    assert_eq!(
        spelled("equity:AAPL"),
        Some(("AAPL".into(), of(InstrumentClass::Equity)))
    );
    assert_eq!(
        spelled("index:$SPX"),
        Some(("SPX".into(), of(InstrumentClass::Index)))
    );
    assert_eq!(
        spelled("option:SPXW261104C07690000"),
        Some((".SPXW261104C7690".into(), of(InstrumentClass::Option)))
    );
    assert_eq!(
        spelled("option:SPY260116P00450500"),
        Some((".SPY260116P450.5".into(), of(InstrumentClass::Option)))
    );
    assert_eq!(
        spelled("crypto:BTC/USD"),
        Some(("BTC/USD:CXBITS".into(), of(InstrumentClass::Crypto)))
    );
    assert_eq!(spelled("forex:EUR/USD"), None);
    assert_eq!(spelled("continuous:@MNQ"), None, "its exchange is unread");
    assert_eq!(spelled("future:MNQZ26"), None, "its exchange is unread");
    stream
        .client()
        .unwrap()
        .futures_product("MNQ")
        .await
        .unwrap();
    assert_eq!(
        spelled("future:MNQZ26"),
        Some(("/MNQZ26:XCME".into(), of(InstrumentClass::Future)))
    );
    for front in ["continuous:@MNQ", "continuous:MNQ1!", "continuous:MNQ.c.0"] {
        assert_eq!(
            spelled(front),
            Some(("/MNQ:XCME".into(), Series::FuturesRoot)),
            "{front}"
        );
    }
    let later = stream.spell(&subject("continuous:MNQ2!")).unwrap_err();
    assert!(
        matches!(&later, BrokerageError::Unsupported(why) if why == "continuous:MNQ2!: only the front contract trades; pick a dated contract"),
        "{later:?}"
    );
}

/// The upgrade, the handshake and every subscription frame `peer` takes
/// until `n` entries are added, each `(channel, entry)`, by channel.
async fn added(peer: &mut Peer, n: usize) -> Vec<(u64, Value)> {
    let mut adds = Vec::new();
    while adds.len() < n {
        let sub = peer.recv().await;
        assert_eq!(sub["type"], "FEED_SUBSCRIPTION", "{sub}");
        for add in sub["add"].as_array().unwrap() {
            adds.push((sub["channel"].as_u64().unwrap(), add.clone()));
        }
    }
    adds.sort_by_key(|(channel, _)| *channel);
    adds
}

/// An underlying's `Underlying` and `Series` ride channels 19 and 21 with the
/// fields the web app asks; a `Summary` asks its `dayId` and close type; each row
/// reaches its own consumer.
#[tokio::test]
async fn an_underlyings_iv_and_series_ride_their_channels_and_reach_their_consumers() {
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    let stream = stream(&server, &md).await;
    let spx = subject("index:$SPX");
    let mut rxs = stream
        .subscribe_ticks_all(&[
            (Feed::Summary, &spx),
            (Feed::Underlying, &spx),
            (Feed::Series, &spx),
        ])
        .await
        .unwrap();
    let mut peer = peer(&mut peers).await;
    let setups = peer.handshake(true).await;
    let setup = |channel: u64| {
        (setups.iter())
            .find(|setup| setup["channel"] == channel)
            .unwrap()
            .clone()
    };
    assert_eq!(
        (setup(19), setup(21)),
        (
            json!({"type": "FEED_SETUP", "channel": 19, "acceptAggregationPeriod": 0.25, "acceptEventFields": {"Underlying": ["callVolume", "eventSymbol", "eventType", "putVolume", "time", "volatility"]}}),
            json!({"type": "FEED_SETUP", "channel": 21, "acceptAggregationPeriod": 0.25, "acceptEventFields": {"Series": ["eventSymbol", "eventType", "expiration", "volatility"]}}),
        )
    );
    let summary = setup(15);
    let fields = summary["acceptEventFields"]["Summary"].as_array().unwrap();
    assert!(fields.contains(&json!("dayId")) && fields.contains(&json!("dayClosePriceType")));
    let adds = added(&mut peer, 3).await;
    assert_eq!(
        adds,
        [
            (15, json!({"type": "Summary", "symbol": "SPX"})),
            (19, json!({"type": "Underlying", "symbol": "SPX"})),
            (21, json!({"type": "Series", "symbol": "SPX"})),
        ]
    );

    let summary = json!({"dayClosePrice": 7_400.5, "dayClosePriceType": "FINAL", "dayHighPrice": 7_420.0, "dayId": 20_800, "dayLowPrice": 7_390.0, "dayOpenPrice": 7_395.0, "eventSymbol": "SPX", "eventType": "Summary"});
    let underlying = json!({"callVolume": 1_200_000.0, "eventSymbol": "SPX", "eventType": "Underlying", "putVolume": 1_500_000.0, "time": 1_800_000_000_000_i64, "volatility": 0.17});
    let series = json!({"eventSymbol": "SPX", "eventType": "Series", "expiration": 20_807, "volatility": 0.19});
    for (channel, row) in [(15, &summary), (19, &underlying), (21, &series)] {
        peer.rows(channel, json!([row])).await;
    }
    for (rx, want) in rxs.iter_mut().zip([summary, underlying, series]) {
        match next_tick(rx).await {
            Tick::Rows(rows) => assert_eq!(rows, [want]),
            other => panic!("{other:?}"),
        }
    }
}

/// A front continuous's `Summary` is its root series', as the web app asks it.
#[tokio::test]
async fn a_continuouss_summary_is_its_roots() {
    let (stream, mut peer, _kept) = mnq().await;
    let _day = stream
        .subscribe_ticks(Feed::Summary, &subject("continuous:@MNQ"))
        .await
        .unwrap();
    assert_eq!(
        peer.recv().await,
        json!({"type": "FEED_SUBSCRIPTION", "channel": 15, "add": [{"type": "Summary", "symbol": "/MNQ:XCME{cfmc=category}"}]})
    );
}

/// A pair's quotes, prints, 1m bars, a history read and its book each send
/// The web app's entry on its own channel, and each frame reaches its consumer.
#[tokio::test]
async fn a_pairs_reads_each_send_the_web_apps_entry_and_their_rows_reach_their_consumer() {
    const BTC: &str = "BTC/USD:CXBITS";
    const BTC_1M: &str = "BTC/USD:CXBITS{=m,a=m}";
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    let stream = Arc::new(stream(&server, &md).await);
    let btc = subject("crypto:BTC/USD");
    let mut quotes = stream.subscribe_ticks(Feed::Quotes, &btc).await.unwrap();
    let mut prints = stream.subscribe_ticks(Feed::Trades, &btc).await.unwrap();
    let mut book = stream.subscribe_ticks(Feed::Depth, &btc).await.unwrap();
    let mut bars = stream
        .subscribe_bars(&btc, Timeframe::OneMinute, None)
        .await
        .unwrap();
    let mut peer = peer(&mut peers).await;
    peer.handshake(true).await;
    let adds = added(&mut peer, 4).await;
    let minute = adds[2].1["fromTime"].as_i64().unwrap();
    assert_eq!(
        adds,
        [
            (1, json!({"type": "Quote", "symbol": BTC})),
            (3, json!({"type": "Trade", "symbol": BTC})),
            (
                7,
                json!({"type": "Candle", "symbol": BTC_1M, "fromTime": minute, "instrumentType": "crypto"})
            ),
            (
                11,
                json!({"type": "Order", "symbol": BTC, "source": "AGGREGATE"})
            ),
        ]
    );
    let reader = stream.clone();
    let history: Read = tokio::spawn(async move {
        reader
            .get_bars(&subject("crypto:BTC/USD"), Timeframe::OneMinute, T, T + 120)
            .await
    });
    assert_eq!(
        peer.recv().await,
        json!({"type": "FEED_SUBSCRIPTION", "channel": 9, "add": [
            {"type": "Candle", "symbol": BTC_1M, "fromTime": T * 1000, "instrumentType": "crypto"},
        ]})
    );

    let quote = json!({"askPrice": 101_234.5, "askSize": 0.1, "askTime": 0, "bidPrice": 101_230.0, "bidSize": 0.2, "bidTime": 0, "eventSymbol": BTC, "eventType": "Quote"});
    let print = json!({"price": 101_232.0, "size": 0.01, "dayVolume": "NaN", "eventSymbol": BTC, "eventType": "Trade", "time": 1800000000000_i64});
    let order = json!({"eventFlags": 4, "eventSymbol": BTC, "eventType": "Order", "index": "1", "side": "BUY", "sequence": 0, "price": 101_230.0, "size": 0.2, "time": 1800000000000_i64});
    let row = |time: i64, flags: u64, close: f64| json!({"close": close, "eventFlags": flags, "eventSymbol": BTC_1M, "eventType": "Candle", "eventTime": 0, "high": close, "impVolatility": "NaN", "low": close, "open": close, "openInterest": "NaN", "time": time, "volume": 1.5, "vwap": close, "sequence": 0, "count": 9});
    peer.rows(1, json!([quote.clone()])).await;
    peer.rows(3, json!([print.clone()])).await;
    peer.rows(11, json!([order.clone()])).await;
    peer.rows(7, json!([row(minute, 0, 7.0)])).await;
    peer.rows(
        9,
        json!([
            row((T + 60) * 1000, 4, 2.0),
            row(T * 1000, 0, 1.0),
            row((T - 60) * 1000, 10, 0.5)
        ]),
    )
    .await;
    for (rx, want) in [
        (&mut quotes, quote),
        (&mut prints, print),
        (&mut book, order),
    ] {
        match tokio::time::timeout(WAIT, rx.recv())
            .await
            .unwrap()
            .unwrap()
        {
            Tick::Rows(rows) => assert_eq!(rows, [want]),
            other => panic!("{other:?}"),
        }
    }
    let live = bar(&mut bars).await;
    assert_eq!(
        (live.symbol.as_str(), live.bar.time, live.bar.close),
        ("BTC/USD", minute / 1000, Decimal::from(7))
    );
    assert_eq!(answered(history).await, Ok(vec![(T, 1.0), (T + 60, 2.0)]));
}

/// What a test keeps alive beside its stream and peer: the REST host, the
/// fake socket and the quote subscription holding the socket open.
type Kept = (
    MockServer,
    mpsc::UnboundedReceiver<Peer>,
    broadcast::Receiver<Tick>,
);

/// A stream with `/MNQ`'s product read and its socket up, held open by an
/// AAPL quote whose `add` the peer has taken.
async fn mnq() -> (Arc<RhWebStream>, Peer, Kept) {
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    list_mnq(&server).await;
    let stream = Arc::new(stream(&server, &md).await);
    stream
        .client()
        .unwrap()
        .futures_product("MNQ")
        .await
        .unwrap();
    let held = held_open(&stream).await;
    let mut peer = peer(&mut peers).await;
    peer.handshake(true).await;
    assert_eq!(peer.recv().await["channel"], 1);
    (stream, peer, (server, peers, held))
}

/// A front continuous charts its root's series, live and history, typed
/// `futures_product`; an unsubscribe's `remove` repeats the live `add`.
#[tokio::test]
async fn a_front_continuous_charts_its_roots_series_live_and_history() {
    let (stream, mut peer, _kept) = mnq().await;
    let front = subject("continuous:@MNQ");
    let _bars = stream
        .subscribe_bars(&front, Timeframe::OneMinute, None)
        .await
        .unwrap();
    let live = peer.recv().await;
    let minute = live["add"][0]["fromTime"].as_i64().unwrap();
    let add = json!({"type": "Candle", "symbol": "/MNQ:XCME{=m,tho=false,a=m,cfmc=category}", "fromTime": minute, "instrumentType": "futures_product"});
    assert_eq!(
        live,
        json!({"type": "FEED_SUBSCRIPTION", "channel": 7, "add": [add.clone()]})
    );
    for (timeframe, period) in [(Timeframe::FiveMinute, "5m"), (Timeframe::Daily, "d")] {
        let reader = stream.clone();
        let _read = tokio::spawn(async move {
            reader
                .get_bars(&subject("continuous:@MNQ"), timeframe, T, T + 600)
                .await
        });
        assert_eq!(
            peer.recv().await,
            json!({"type": "FEED_SUBSCRIPTION", "channel": 9, "add": [{
                "type": "Candle",
                "symbol": format!("/MNQ:XCME{{={period},tho=false,a=m,cfmc=category}}"),
                "fromTime": T * 1000,
                "instrumentType": "futures_product",
            }]})
        );
    }
    stream
        .unsubscribe(&front, Timeframe::OneMinute)
        .await
        .unwrap();
    assert_eq!(
        peer.recv().await,
        json!({"type": "FEED_SUBSCRIPTION", "channel": 7, "remove": [add]})
    );
}

/// A front continuous's live root-series rows reach its bars consumer: the
/// attributes, `cfmc=category` among them, cut off the `eventSymbol`, each
/// bar under the item's key.
#[tokio::test]
async fn a_root_series_candle_reaches_the_continuouss_bars_consumer() {
    let (stream, mut peer, _kept) = mnq().await;
    let mut bars = stream
        .subscribe_bars(&subject("continuous:@MNQ"), Timeframe::OneMinute, None)
        .await
        .unwrap();
    let minute = peer.recv().await["add"][0]["fromTime"].as_i64().unwrap();
    let row = json!({"close": 25_000.25, "eventFlags": 0, "eventSymbol": "/MNQ:XCME{=m,tho=false,a=m,cfmc=category}", "eventType": "Candle", "eventTime": 0, "high": 25_001.0, "impVolatility": "NaN", "low": 24_999.5, "open": 25_000.0, "openInterest": "NaN", "time": minute, "volume": 120.0, "vwap": "NaN", "sequence": 0, "count": 40});
    peer.rows(7, json!([row])).await;
    let live = bar(&mut bars).await;
    assert_eq!(
        (live.symbol.as_str(), live.bar.time, live.is_closed),
        ("@MNQ", minute / 1000, false)
    );
    assert_eq!(live.bar.close, Decimal::new(2_500_025, 2));
}

/// A front continuous's prints are its root series' `Trade`, as the web app asks
/// them, and their rows reach the consumer; its quotes and book are its
/// contract's, refused with nothing sent.
#[tokio::test]
async fn a_continuouss_prints_are_its_roots_trade_and_its_quotes_and_book_are_refused() {
    const ROOT: &str = "/MNQ:XCME{cfmc=category}";
    let (stream, mut peer, _kept) = mnq().await;
    let front = subject("continuous:@MNQ");
    for feed in [Feed::Quotes, Feed::Depth] {
        let refused = stream.subscribe_ticks(feed, &front).await.unwrap_err();
        assert!(
            matches!(&refused, BrokerageError::Unsupported(why) if why == "continuous:@MNQ: its quotes and book are its contract's; read its instrument"),
            "{feed:?}: {refused:?}"
        );
    }
    let mut prints = stream.subscribe_ticks(Feed::Trades, &front).await.unwrap();
    assert_eq!(
        peer.recv().await,
        json!({"type": "FEED_SUBSCRIPTION", "channel": 3, "add": [{"type": "Trade", "symbol": ROOT}]}),
        "the next frame is the prints': the refusals sent nothing"
    );
    let print = json!({"price": 25_000.25, "size": 1.0, "dayVolume": 81_234.0, "eventSymbol": ROOT, "eventType": "Trade", "time": 1_800_000_000_000_i64});
    peer.rows(3, json!([print.clone()])).await;
    match tokio::time::timeout(WAIT, prints.recv())
        .await
        .unwrap()
        .unwrap()
    {
        Tick::Rows(rows) => assert_eq!(rows, [print]),
        other => panic!("{other:?}"),
    }
    let later = stream
        .subscribe_bars(&subject("continuous:MNQ2!"), Timeframe::OneMinute, None)
        .await
        .unwrap_err();
    assert!(matches!(later, BrokerageError::Unsupported(_)), "{later:?}");
}

/// A dated future's book is its Globex orders; an index has none.
#[tokio::test]
async fn a_futures_book_is_globexs_and_an_index_has_none() {
    let (stream, mut peer, _kept) = mnq().await;
    let _book = stream
        .subscribe_ticks(Feed::Depth, &subject("future:MNQZ26"))
        .await
        .unwrap();
    assert_eq!(
        peer.recv().await,
        json!({"type": "FEED_SUBSCRIPTION", "channel": 11, "add": [
            {"type": "Order", "symbol": "/MNQZ26:XCME", "source": "GLBX"},
        ]})
    );
    let refused = stream
        .subscribe_ticks(Feed::Depth, &subject("index:$SPX"))
        .await
        .unwrap_err();
    assert!(
        matches!(&refused, BrokerageError::Unsupported(why) if why == "robinhood-web streams no book for index:$SPX"),
        "{refused:?}"
    );
}

/// A future's ticks read its root's product themselves: a root no product
/// names is refused with nothing dialled, a listed one's contract asked.
#[tokio::test]
async fn a_futures_ticks_read_its_product_first() {
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    list_mnq(&server).await;
    let stream = stream(&server, &md).await;
    let refused = stream
        .subscribe_ticks(Feed::Quotes, &subject("future:MESZ26"))
        .await
        .unwrap_err();
    assert!(
        matches!(&refused, BrokerageError::NotFound(_)),
        "{refused:?}"
    );
    assert!(peers.try_recv().is_err(), "nothing dialled");
    let _quotes = stream
        .subscribe_ticks(Feed::Quotes, &subject("future:MNQZ26"))
        .await
        .unwrap();
    let mut peer = peer(&mut peers).await;
    peer.handshake(true).await;
    assert_eq!(
        peer.recv().await,
        json!({"type": "FEED_SUBSCRIPTION", "channel": 1, "reset": true, "add": [
            {"type": "Quote", "symbol": "/MNQZ26:XCME"},
        ]})
    );
}

/// A future's 1m bars read its root's product first, then ask the contract's
/// candles as a dated future.
#[tokio::test]
async fn a_futures_bars_read_its_product_and_ask_the_contracts_candles() {
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    list_mnq(&server).await;
    let stream = stream(&server, &md).await;
    let _bars = stream
        .subscribe_bars(&subject("future:MNQZ26"), Timeframe::OneMinute, None)
        .await
        .unwrap();
    let mut peer = peer(&mut peers).await;
    peer.handshake(true).await;
    let add = &peer.recv().await["add"][0];
    assert_eq!(
        (add["symbol"].as_str(), add["instrumentType"].as_str()),
        (Some("/MNQZ26:XCME{=m,tho=false,a=m}"), Some("future"))
    );
}

#[tokio::test]
async fn bars_are_the_vendors_candles_each_sent_forming() {
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    let stream = stream(&server, &md).await;
    let mut rx = stream
        .subscribe_bars(&subject("equity:AAPL"), Timeframe::OneMinute, None)
        .await
        .unwrap();
    let mut peer = peer(&mut peers).await;
    assert_eq!(peer.protocol, "bearer, access-1");
    assert_eq!(peer.origin, "https://robinhood.com");
    peer.handshake(true).await;
    let sub = peer.recv().await;
    assert_eq!(
        (
            sub["type"].as_str(),
            sub["channel"].as_u64(),
            sub["reset"].as_bool()
        ),
        (Some("FEED_SUBSCRIPTION"), Some(7), Some(true))
    );
    let add = &sub["add"][0];
    assert_eq!(
        (add["symbol"].as_str(), add["instrumentType"].as_str()),
        (Some("AAPL{=m,tho=false,a=m}"), Some("equity"))
    );
    let minute = add["fromTime"].as_i64().unwrap();
    assert_eq!(minute % 60_000, 0, "from the forming minute");

    peer.rows(7, json!([candle(minute, 4, 1.0), {"close": "NaN", "eventFlags": 10, "eventSymbol": "AAPL{=m,tho=false,a=m}", "eventType": "Candle", "eventTime": 0, "high": "NaN", "low": "NaN", "open": "NaN", "time": minute - 600_000, "volume": "NaN", "count": 0}])).await;
    peer.rows(
        7,
        json!([
            candle(minute, 0, 2.0),
            candle(minute - 60_000, 0, 9.0),
            candle(minute + 60_000, 0, 3.0)
        ]),
    )
    .await;
    let mut seen = Vec::new();
    for _ in 0..4 {
        seen.push(bar(&mut rx).await);
    }
    let closes: Vec<(i64, Decimal, bool)> = seen
        .iter()
        .map(|s| (s.bar.time, s.bar.close, s.is_closed))
        .collect();
    let at = minute / 1000;
    assert_eq!(
        closes,
        [
            (at, Decimal::ONE, false),
            (at, Decimal::TWO, false),
            (at, Decimal::TWO, true),
            (at + 60, Decimal::from(3), false)
        ],
        "the end marker and the older minute's revision are not bars"
    );
    assert!(seen.iter().all(|s| s.symbol == "AAPL"));
}

/// The minute forming at subscribe closes on its last row when the next
/// minute's first comes, as every later one: the hub never confirms its
/// promotion of a window begun before its relay opened. A redial forgets the
/// held minute: rows were missed.
#[tokio::test]
async fn the_minute_forming_at_subscribe_closes_when_the_next_opens() {
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    let stream = stream(&server, &md).await;
    let mut rx = stream
        .subscribe_bars(&subject("equity:AAPL"), Timeframe::OneMinute, None)
        .await
        .unwrap();
    let mut first = peer(&mut peers).await;
    first.handshake(true).await;
    let minute = first.recv().await["add"][0]["fromTime"].as_i64().unwrap();
    first.rows(7, json!([candle(minute, 4, 1.0), {"close": "NaN", "eventFlags": 10, "eventSymbol": "AAPL{=m,tho=false,a=m}", "eventType": "Candle", "eventTime": 0, "high": "NaN", "low": "NaN", "open": "NaN", "time": minute - 600_000, "volume": "NaN", "count": 0}])).await;
    first.rows(7, json!([candle(minute, 0, 1.5)])).await;
    first
        .rows(7, json!([candle(minute + 60_000, 0, 2.0)]))
        .await;
    let mut seen = Vec::new();
    for _ in 0..3 {
        let s = bar(&mut rx).await;
        seen.push((s.bar.time, s.bar.close, s.is_closed));
    }
    let at = minute / 1000;
    let half = Decimal::new(15, 1);
    assert_eq!(
        seen,
        [
            (at, Decimal::ONE, false),
            (at, half, false),
            (at, half, true)
        ]
    );
    let s = bar(&mut rx).await;
    assert_eq!((s.bar.time, s.is_closed), (at + 60, false));
    drop(first);
    let mut second = peer(&mut peers).await;
    second.handshake(true).await;
    let _ = second.recv().await;
    second
        .rows(7, json!([candle(minute + 120_000, 0, 3.0)]))
        .await;
    let s = bar(&mut rx).await;
    assert_eq!(
        (s.bar.time, s.is_closed),
        (at + 120, false),
        "a minute held across a redial is not closed"
    );
}

/// A live chain's attach of N contracts over K feeds adds on the open socket
/// as one `FEED_SUBSCRIPTION` per channel holding the N entries: a frame
/// names one channel, so K frames, not N x K.
#[tokio::test]
async fn an_attach_of_contracts_and_feeds_sends_one_frame_per_channel() {
    const STRIKES: [&str; 3] = ["07690000", "07700000", "07710000"];
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    let stream = stream(&server, &md).await;
    let _aapl = stream
        .subscribe_ticks(Feed::Quotes, &subject("equity:AAPL"))
        .await
        .unwrap();
    let mut peer = peer(&mut peers).await;
    peer.handshake(true).await;
    peer.recv().await;

    let items = STRIKES.map(|strike| subject(&format!("option:SPXW261104C{strike}")));
    let feeds = [Feed::Quotes, Feed::Trades, Feed::Greeks, Feed::Summary];
    let asks: Vec<(Feed, &Subject)> = (items.iter())
        .flat_map(|item| feeds.map(|feed| (feed, item)))
        .collect();
    let _rxs = stream.subscribe_ticks_all(&asks).await.unwrap();

    let mut frames = Vec::new();
    for _ in feeds {
        let frame = peer.recv().await;
        assert_eq!(frame["type"], "FEED_SUBSCRIPTION", "{frame}");
        frames.push((
            frame["channel"].as_u64().unwrap(),
            frame["add"].as_array().unwrap().len(),
        ));
    }
    frames.sort_unstable();
    assert_eq!(frames, [(1, 3), (3, 3), (13, 3), (15, 3)]);
    assert!(
        tokio::time::timeout(Duration::from_millis(300), peer.recv_within(WAIT))
            .await
            .is_err(),
        "a frame past the K channels"
    );
}

#[tokio::test]
async fn ticks_are_the_vendors_rows_and_an_equitys_prints_hold_both_kinds() {
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    let stream = stream(&server, &md).await;
    let mut prints = stream
        .subscribe_ticks(Feed::Trades, &subject("equity:BE"))
        .await
        .unwrap();
    let mut peer = peer(&mut peers).await;
    peer.handshake(true).await;
    let mut channels = [peer.recv().await, peer.recv().await].map(|sub| {
        (
            sub["channel"].as_u64().unwrap(),
            sub["add"][0]["symbol"].as_str().unwrap().to_string(),
        )
    });
    channels.sort();
    assert_eq!(channels, [(3, "BE".to_string()), (5, "BE".to_string())]);

    let mut quotes = stream
        .subscribe_ticks(Feed::Quotes, &subject("option:SPXW261104C07690000"))
        .await
        .unwrap();
    let sub = peer.recv().await;
    assert_eq!(
        sub,
        json!({"type": "FEED_SUBSCRIPTION", "channel": 1, "add": [{"type": "Quote", "symbol": ".SPXW261104C7690"}]})
    );

    let quote = json!({"askPrice": 0.65, "askSize": "NaN", "askTime": 0, "bidPrice": 0.6, "bidSize": "NaN", "bidTime": 0, "eventSymbol": ".SPXW261104C7690", "eventType": "Quote"});
    let print = json!({"price": 100.05, "dayVolume": 1000.0, "eventSymbol": "BE", "eventType": "TradeETH", "time": 1800000000000_i64});
    peer.rows(1, json!([quote.clone()])).await;
    peer.rows(5, json!([print.clone()])).await;
    match tokio::time::timeout(WAIT, quotes.recv())
        .await
        .unwrap()
        .unwrap()
    {
        Tick::Rows(rows) => assert_eq!(rows, std::slice::from_ref(&quote)),
        other => panic!("{other:?}"),
    }
    match tokio::time::timeout(WAIT, prints.recv())
        .await
        .unwrap()
        .unwrap()
    {
        Tick::Rows(rows) => assert_eq!(rows, std::slice::from_ref(&print)),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn an_unsubscribe_repeats_the_candles_add() {
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    let stream = stream(&server, &md).await;
    let _aapl = stream
        .subscribe_bars(&subject("equity:AAPL"), Timeframe::OneMinute, None)
        .await
        .unwrap();
    let mut peer = peer(&mut peers).await;
    peer.handshake(true).await;
    let _ = peer.recv().await;
    let _spx = stream
        .subscribe_bars(&subject("index:$SPX"), Timeframe::OneMinute, None)
        .await
        .unwrap();
    let added = peer.recv().await["add"][0].clone();
    assert_eq!(added["symbol"], "SPX{=m,tho=false,a=m}");
    stream
        .unsubscribe(&subject("index:$SPX"), Timeframe::OneMinute)
        .await
        .unwrap();
    let removed = peer.recv().await;
    assert_eq!(removed["remove"], json!([added]));
}

#[tokio::test]
async fn a_spent_sign_in_ends_the_stream_with_one_grant() {
    let (md, mut peers) = md().await;
    let server = rest(
        &md,
        ResponseTemplate::new(400).set_body_json(json!({"error": "invalid_grant"})),
    )
    .await;
    let stream = stream(&server, &md).await;
    let mut quotes = stream
        .subscribe_ticks(Feed::Quotes, &subject("equity:AAPL"))
        .await
        .unwrap();
    match tokio::time::timeout(WAIT, quotes.recv())
        .await
        .unwrap()
        .unwrap()
    {
        Tick::Ended(lost) => assert!(lost.spent(), "{lost}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(
        stream.ended(&subject("equity:AAPL")).as_deref(),
        Some(SPENT)
    );
    assert!(matches!(
        stream
            .subscribe_ticks(Feed::Quotes, &subject("equity:AAPL"))
            .await,
        Err(BrokerageError::Auth(_))
    ));
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(
        server.received_requests().await.unwrap().len(),
        1,
        "no retry loop"
    );
    assert!(peers.try_recv().is_err(), "nothing dialled");
}

#[tokio::test]
async fn a_dropped_socket_redials_and_sends_every_held_entry() {
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    let stream = stream(&server, &md).await;
    let mut status = stream.stream_status_rx(&subject("equity:AAPL")).unwrap();
    let _quotes = stream
        .subscribe_ticks(Feed::Quotes, &subject("equity:AAPL"))
        .await
        .unwrap();
    let mut first = peer(&mut peers).await;
    first.handshake(true).await;
    let _ = first.recv().await;
    drop(first);
    let mut second = peer(&mut peers).await;
    second.handshake(true).await;
    assert_eq!(
        second.recv().await,
        json!({"type": "FEED_SUBSCRIPTION", "channel": 1, "reset": true, "add": [{"type": "Quote", "symbol": "AAPL"}]})
    );
    let mut seen = Vec::new();
    while let Ok(next) = status.try_recv() {
        seen.push(next);
    }
    assert!(seen.contains(&StreamStatus::Reconnecting), "{seen:?}");
}

/// The md socket's `Cap` place: held while it is open, freed for the
/// redial when it drops, and freed when the stream ends.
#[tokio::test]
async fn the_socket_holds_its_cap_while_open_and_frees_it_on_drop() {
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    let stream = stream(&server, &md).await;
    let held = |stream: &RhWebStream| stream.client().unwrap().open_socket().is_err();
    assert!(!held(&stream));
    let _quotes = stream
        .subscribe_ticks(Feed::Quotes, &subject("equity:AAPL"))
        .await
        .unwrap();
    let mut first = peer(&mut peers).await;
    first.handshake(true).await;
    assert!(held(&stream));
    drop(first);
    let mut second = peer(&mut peers).await;
    second.handshake(true).await;
    assert!(held(&stream), "the redial took the freed place");
    stream.end("done");
    tokio::time::timeout(WAIT, async {
        while held(&stream) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the ended socket frees its place");
}

/// The `stream` row counts the distinct symbols the socket carries, a quote
/// and a book of one symbol once, and none once every consumer is gone.
#[tokio::test]
async fn the_stream_row_counts_the_distinct_symbols_it_carries() {
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    let stream = stream(&server, &md).await;
    let row = stream.spend();
    assert_eq!(
        (row.name.as_str(), row.kind, row.used, row.quota),
        ("stream", LimitKind::Symbols, 0, None)
    );
    let aapl = subject("equity:AAPL");
    let quotes = stream.subscribe_ticks(Feed::Quotes, &aapl).await.unwrap();
    let book = stream.subscribe_ticks(Feed::Depth, &aapl).await.unwrap();
    let msft = (stream.subscribe_ticks(Feed::Quotes, &subject("equity:MSFT")))
        .await
        .unwrap();
    peer(&mut peers).await.handshake(true).await;
    assert_eq!(stream.spend().used, 2);
    assert!(
        stream
            .client()
            .unwrap()
            .spend()
            .iter()
            .all(|s| s.name != "md_socket"),
        "the one socket is no row"
    );
    drop((quotes, book, msft));
    tokio::time::timeout(PRUNE * 3, async {
        while stream.spend().used != 0 {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the pruned subscriptions leave the count");
}

#[tokio::test]
async fn an_unauthorized_that_stands_redials_on_a_new_token() {
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    let stream = stream(&server, &md).await;
    let _quotes = stream
        .subscribe_ticks(Feed::Quotes, &subject("equity:AAPL"))
        .await
        .unwrap();
    let mut first = peer(&mut peers).await;
    first.handshake(false).await;
    let mut second = tokio::time::timeout(Duration::from_secs(10), peers.recv())
        .await
        .expect("a redial past the 5 s grace")
        .unwrap();
    second.handshake(true).await;
    let tokens = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == "/marketdata/token/v1/")
        .count();
    assert_eq!(tokens, 2, "the refused token is fetched anew");
    drop(first);
}

#[tokio::test]
async fn a_silent_peer_is_dropped_at_the_bound_and_redialled() {
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    let stream = stream(&server, &md).await;
    let mut status = stream.stream_status_rx(&subject("equity:AAPL")).unwrap();
    let _quotes = stream
        .subscribe_ticks(Feed::Quotes, &subject("equity:AAPL"))
        .await
        .unwrap();
    let mut first = peer(&mut peers).await;
    first.handshake(true).await;
    let _ = first.recv().await;
    tokio::time::pause();
    tokio::time::advance(dxlink::SILENCE - Duration::from_secs(5)).await;
    assert!(peers.try_recv().is_err(), "not yet silent");
    tokio::time::advance(Duration::from_secs(10)).await;
    tokio::time::resume();
    let mut second = peer(&mut peers).await;
    second.handshake(true).await;
    assert_eq!(
        second.recv().await,
        json!({"type": "FEED_SUBSCRIPTION", "channel": 1, "reset": true, "add": [{"type": "Quote", "symbol": "AAPL"}]})
    );
    let mut seen = Vec::new();
    while let Ok(next) = status.try_recv() {
        seen.push(next);
    }
    assert!(seen.contains(&StreamStatus::Reconnecting), "{seen:?}");
    drop(first);
}

#[tokio::test]
async fn a_channel_zero_error_redials_on_a_new_token() {
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    let stream = stream(&server, &md).await;
    let _quotes = stream
        .subscribe_ticks(Feed::Quotes, &subject("equity:AAPL"))
        .await
        .unwrap();
    let mut first = peer(&mut peers).await;
    first.handshake(true).await;
    let _ = first.recv().await;
    first
        .send(json!({"type": "ERROR", "channel": 0, "error": "UNAUTHORIZED", "message": "session refused"}))
        .await;
    let mut second = peer(&mut peers).await;
    second.handshake(true).await;
    let tokens = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == "/marketdata/token/v1/")
        .count();
    assert_eq!(tokens, 2, "the refused session's token is fetched anew");
    drop(first);
}

/// A minute start, 2026-11-04 21:00 UTC.
const T: i64 = 1_793_826_000;

/// SPX's 1m spelling, live's and history's alike.
const SPX_1M: &str = "SPX{=m,tho=false,a=m}";

/// One SPX 1m history row starting at `time` (epoch seconds).
fn spx(time: i64, flags: u64, close: f64) -> Value {
    json!({"close": close, "eventFlags": flags, "eventSymbol": SPX_1M, "eventType": "Candle", "eventTime": 0, "high": close, "impVolatility": "NaN", "low": close, "open": close, "openInterest": "NaN", "time": time * 1000, "volume": "NaN", "vwap": "NaN", "sequence": 0, "count": 0})
}

/// A snapshot's end marker, as measured: `NaN` prices, the remove bit set.
fn spx_end(time: i64, flags: u64) -> Value {
    json!({"close": "NaN", "eventFlags": flags, "eventSymbol": SPX_1M, "eventType": "Candle", "eventTime": 0, "high": "NaN", "low": "NaN", "open": "NaN", "time": time * 1000, "volume": "NaN", "count": 0})
}

type Read = tokio::task::JoinHandle<Result<Vec<OHLCV>, BrokerageError>>;

/// SPX's 1m bars over `[from, to)`, asked now and answered on its own task.
fn read(stream: &RhWebStream, from: i64, to: i64) -> Read {
    let spelled = stream.spell(&subject("index:$SPX")).unwrap();
    let asked = stream.history(spelled, Timeframe::OneMinute, (from, to));
    tokio::spawn(answer(asked, Timeframe::OneMinute))
}

async fn answered(read: Read) -> Result<Vec<(i64, f64)>, String> {
    tokio::time::timeout(WAIT, read)
        .await
        .expect("an answer")
        .expect("the read ran")
        .map(|bars| {
            bars.iter()
                .map(|bar| (bar.time, bar.close.try_into().unwrap()))
                .collect()
        })
        .map_err(|e| e.to_string())
}

/// A quote subscription, so the socket outlives the reads and their
/// `remove`s go out: no prune closes it first.
async fn held_open(stream: &RhWebStream) -> broadcast::Receiver<Tick> {
    stream
        .subscribe_ticks(Feed::Quotes, &subject("equity:AAPL"))
        .await
        .unwrap()
}

fn history_add(from: i64) -> Value {
    json!([{"type": "Candle", "symbol": SPX_1M, "fromTime": from * 1000, "instrumentType": "index"}])
}

#[tokio::test]
async fn a_snapshot_answers_its_bars_ascending_then_removes_its_add() {
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    let stream = Arc::new(stream(&server, &md).await);
    let _quotes = held_open(&stream).await;
    let bars = read(&stream, T, T + 180);
    let mut peer = peer(&mut peers).await;
    peer.handshake(true).await;
    assert_eq!(peer.recv().await["channel"], 1);
    assert_eq!(
        peer.recv().await,
        json!({"type": "FEED_SUBSCRIPTION", "channel": 9, "reset": true, "add": history_add(T)})
    );
    peer.rows(
        9,
        json!([
            spx(T + 180, 4, 4.0),
            spx(T + 120, 0, 3.0),
            spx(T + 60, 0, 2.0)
        ]),
    )
    .await;
    peer.rows(9, json!([spx(T, 0, 1.0), spx_end(T - 60, 10)]))
        .await;
    assert_eq!(
        answered(bars).await,
        Ok(vec![(T, 1.0), (T + 60, 2.0), (T + 120, 3.0)]),
        "ascending, the row at the read's end dropped"
    );
    assert_eq!(
        peer.recv().await,
        json!({"type": "FEED_SUBSCRIPTION", "channel": 9, "remove": history_add(T)})
    );
}

#[tokio::test]
async fn a_snipped_end_completes_the_read() {
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    let stream = Arc::new(stream(&server, &md).await);
    let bars = read(&stream, T - 600, T + 60);
    let mut peer = peer(&mut peers).await;
    peer.handshake(true).await;
    let _add = peer.recv().await;
    peer.rows(9, json!([spx(T, 4, 1.0), spx_end(T - 60, 18)]))
        .await;
    assert_eq!(answered(bars).await, Ok(vec![(T, 1.0)]));
}

#[tokio::test]
async fn a_dropped_socket_fails_the_pending_read() {
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    let stream = Arc::new(stream(&server, &md).await);
    let bars = read(&stream, T, T + 60);
    let mut peer = peer(&mut peers).await;
    peer.handshake(true).await;
    let _add = peer.recv().await;
    peer.rows(9, json!([spx(T, 4, 1.0)])).await;
    drop(peer);
    assert_eq!(
        answered(bars).await,
        Err("provider: robinhood-web: the md socket dropped mid-snapshot".into())
    );
}

#[tokio::test]
async fn reads_of_one_symbol_share_one_add_and_each_answers_its_window() {
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    let stream = Arc::new(stream(&server, &md).await);
    let _quotes = held_open(&stream).await;
    let wide = read(&stream, T, T + 180);
    let mut peer = peer(&mut peers).await;
    peer.handshake(true).await;
    assert_eq!(peer.recv().await["channel"], 1);
    assert_eq!(peer.recv().await["add"], history_add(T));
    let narrow = read(&stream, T + 60, T + 120);
    peer.rows(
        9,
        json!([
            spx(T + 120, 4, 3.0),
            spx(T + 60, 0, 2.0),
            spx(T, 0, 1.0),
            spx_end(T - 60, 10)
        ]),
    )
    .await;
    assert_eq!(
        answered(wide).await,
        Ok(vec![(T, 1.0), (T + 60, 2.0), (T + 120, 3.0)])
    );
    assert_eq!(answered(narrow).await, Ok(vec![(T + 60, 2.0)]));
    assert_eq!(
        peer.recv().await["remove"],
        history_add(T),
        "the next frame is the one remove, no second add"
    );
}

/// A read from earlier than the snapshot in flight waits for it, then is
/// the next snapshot's, from its own start; a row or an end come before that
/// one begins is none of its.
#[tokio::test]
async fn an_earlier_read_is_the_next_snapshot_from_its_start() {
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    let stream = Arc::new(stream(&server, &md).await);
    let late = read(&stream, T, T + 120);
    let mut peer = peer(&mut peers).await;
    peer.handshake(true).await;
    let _add = peer.recv().await;
    let early = read(&stream, T - 60, T + 120);
    peer.rows(
        9,
        json!([spx(T + 60, 4, 2.0), spx(T, 0, 1.0), spx_end(T - 60, 10)]),
    )
    .await;
    assert_eq!(answered(late).await, Ok(vec![(T, 1.0), (T + 60, 2.0)]));
    assert_eq!(peer.recv().await["remove"], history_add(T));
    assert_eq!(peer.recv().await["add"], history_add(T - 60));
    peer.rows(9, json!([spx(T + 60, 0, 9.0), spx_end(T - 60, 10)]))
        .await;
    peer.rows(
        9,
        json!([
            spx(T + 60, 4, 2.0),
            spx(T, 0, 1.0),
            spx(T - 60, 0, 0.5),
            spx_end(T - 120, 10)
        ]),
    )
    .await;
    assert_eq!(
        answered(early).await,
        Ok(vec![(T - 60, 0.5), (T, 1.0), (T + 60, 2.0)])
    );
}

/// Live 1m and a 1m history read share an `eventSymbol`: each row reaches
/// only its own channel's consumer.
#[tokio::test]
async fn a_row_reaches_only_its_channels_consumer() {
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    let stream = Arc::new(stream(&server, &md).await);
    let mut live = stream
        .subscribe_bars(&subject("index:$SPX"), Timeframe::OneMinute, None)
        .await
        .unwrap();
    let mut peer = peer(&mut peers).await;
    peer.handshake(true).await;
    let live_add = peer.recv().await;
    assert_eq!(
        (
            live_add["channel"].as_u64(),
            live_add["add"][0]["symbol"].as_str()
        ),
        (Some(7), Some(SPX_1M))
    );
    let minute = live_add["add"][0]["fromTime"].as_i64().unwrap() / 1000;
    let bars = read(&stream, minute - 60, minute + 60);
    assert_eq!(peer.recv().await["channel"], 9);
    peer.rows(9, json!([spx(minute, 4, 2.0)])).await;
    peer.rows(7, json!([spx(minute, 0, 7.0)])).await;
    peer.rows(
        9,
        json!([spx(minute - 60, 0, 1.0), spx_end(minute - 120, 10)]),
    )
    .await;
    assert_eq!(
        answered(bars).await,
        Ok(vec![(minute - 60, 1.0), (minute, 2.0)])
    );
    let seen = bar(&mut live).await;
    assert_eq!((seen.bar.time, seen.bar.close), (minute, Decimal::from(7)));
    assert!(
        matches!(live.try_recv(), Err(broadcast::error::TryRecvError::Empty)),
        "no history row on the live stream"
    );
}

#[tokio::test]
async fn an_idle_snapshot_fails_at_history_idle() {
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    let stream = Arc::new(stream(&server, &md).await);
    let bars = read(&stream, T, T + 60);
    let mut peer = peer(&mut peers).await;
    peer.handshake(true).await;
    let _add = peer.recv().await;
    tokio::time::pause();
    tokio::time::advance(HISTORY_IDLE - Duration::from_secs(5)).await;
    assert!(!bars.is_finished(), "not yet idle");
    tokio::time::advance(Duration::from_secs(10)).await;
    tokio::time::resume();
    assert_eq!(
        answered(bars).await,
        Err("provider: robinhood-web: no history row for 30 s".into())
    );
    let closed = tokio::time::timeout(WAIT, async {
        while let Some(Ok(message)) = peer.ws.next().await {
            if let Message::Close(_) = message {
                break;
            }
        }
    })
    .await;
    assert!(
        closed.is_ok(),
        "no read or subscription left: the socket closes"
    );
}

#[tokio::test]
async fn totalview_orders_ride_their_own_channel_to_depth_alone() {
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    let stream = stream(&server, &md).await;
    let mut depth = stream
        .subscribe_ticks(Feed::Depth, &subject("equity:AAPL"))
        .await
        .unwrap();
    let mut quotes = stream
        .subscribe_ticks(Feed::Quotes, &subject("equity:AAPL"))
        .await
        .unwrap();
    let mut peer = peer(&mut peers).await;
    peer.handshake(true).await;
    let mut subs = Vec::new();
    while subs.len() < 2 {
        let sub = peer.recv().await;
        for add in sub["add"].as_array().unwrap() {
            subs.push((sub["channel"].as_u64().unwrap(), add.clone()));
        }
    }
    subs.sort_by_key(|(channel, _)| *channel);
    assert_eq!(
        subs,
        [
            (1, json!({"type": "Quote", "symbol": "AAPL"})),
            (
                11,
                json!({"type": "Order", "symbol": "AAPL", "source": "NTV"})
            )
        ]
    );

    let order = json!({"eventFlags": 0, "eventSymbol": "AAPL", "eventType": "Order", "index": "10000000000000003", "side": "SELL", "sequence": 1, "price": 100.5, "size": 100.0, "time": 1793922826112_i64});
    let quote = json!({"askPrice": 100.5, "askSize": 1.0, "askTime": 0, "bidPrice": 100.0, "bidSize": 1.0, "bidTime": 0, "eventSymbol": "AAPL", "eventType": "Quote"});
    peer.rows(11, json!([order.clone()])).await;
    peer.rows(1, json!([quote.clone()])).await;
    match tokio::time::timeout(WAIT, depth.recv())
        .await
        .unwrap()
        .unwrap()
    {
        Tick::Rows(rows) => assert_eq!(rows, std::slice::from_ref(&order)),
        other => panic!("{other:?}"),
    }
    match tokio::time::timeout(WAIT, quotes.recv())
        .await
        .unwrap()
        .unwrap()
    {
        Tick::Rows(rows) => assert_eq!(
            rows,
            std::slice::from_ref(&quote),
            "an order never reaches quotes"
        ),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_book_joined_while_held_asks_its_snapshot_again_and_a_quote_does_not() {
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    let stream = stream(&server, &md).await;
    let _depth = stream
        .subscribe_ticks(Feed::Depth, &subject("equity:AAPL"))
        .await
        .unwrap();
    let _quotes = stream
        .subscribe_ticks(Feed::Quotes, &subject("equity:AAPL"))
        .await
        .unwrap();
    let mut peer = peer(&mut peers).await;
    peer.handshake(true).await;
    peer.recv().await;
    peer.recv().await;

    let _joined = stream
        .subscribe_ticks(Feed::Depth, &subject("equity:AAPL"))
        .await
        .unwrap();
    let order = json!({"type": "Order", "symbol": "AAPL", "source": "NTV"});
    assert_eq!(
        peer.recv().await,
        json!({"type": "FEED_SUBSCRIPTION", "channel": 11, "remove": [order]})
    );
    assert_eq!(
        peer.recv().await,
        json!({"type": "FEED_SUBSCRIPTION", "channel": 11, "add": [order]})
    );

    let _rejoined = stream
        .subscribe_ticks(Feed::Quotes, &subject("equity:AAPL"))
        .await
        .unwrap();
    let _next = stream
        .subscribe_ticks(Feed::Trades, &subject("equity:MSFT"))
        .await
        .unwrap();
    let next = peer.recv().await;
    assert_eq!(
        next["add"][0]["symbol"], "MSFT",
        "a quote join sends nothing: {next}"
    );
}

#[tokio::test]
async fn a_frame_of_orders_reaches_depth_as_one_rows() {
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    let stream = stream(&server, &md).await;
    let mut depth = stream
        .subscribe_ticks(Feed::Depth, &subject("equity:AAPL"))
        .await
        .unwrap();
    let mut peer = peer(&mut peers).await;
    peer.handshake(true).await;
    peer.recv().await;
    let orders: Vec<Value> = (0..2_000)
        .map(|i| json!({"eventFlags": 0, "eventSymbol": "AAPL", "eventType": "Order", "index": i.to_string(), "side": "BUY", "sequence": 0, "price": 164.0, "size": 1.0, "time": 1793922826112_i64}))
        .collect();
    peer.rows(11, Value::Array(orders.clone())).await;
    let tick = tokio::time::timeout(WAIT, depth.recv()).await.unwrap();
    match tick {
        Ok(Tick::Rows(rows)) => assert_eq!(rows, orders),
        other => panic!("{other:?}"),
    }
}

/// A future's history reads its root's product first, then snapshots the
/// contract's candles as a dated future, every session.
#[tokio::test]
async fn a_futures_history_reads_its_product_and_snapshots_the_contracts_candles() {
    const MNQ_5M: &str = "/MNQZ26:XCME{=5m,tho=false,a=m}";
    let row = |time: i64, flags: u64, close: f64| json!({"close": close, "eventFlags": flags, "eventSymbol": MNQ_5M, "eventType": "Candle", "eventTime": 0, "high": close, "impVolatility": "NaN", "low": close, "open": close, "openInterest": "NaN", "time": time * 1000, "volume": 7.0, "vwap": close, "sequence": 0, "count": 1});
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    list_mnq(&server).await;
    let stream = Arc::new(stream(&server, &md).await);
    let reader = stream.clone();
    let bars: Read = tokio::spawn(async move {
        reader
            .get_bars(&subject("future:MNQZ26"), Timeframe::FiveMinute, T, T + 600)
            .await
    });
    let mut peer = peer(&mut peers).await;
    peer.handshake(true).await;
    assert_eq!(
        peer.recv().await,
        json!({"type": "FEED_SUBSCRIPTION", "channel": 9, "reset": true, "add": [
            {"type": "Candle", "symbol": MNQ_5M, "fromTime": T * 1000, "instrumentType": "future"},
        ]})
    );
    peer.rows(
        9,
        json!([row(T + 300, 4, 2.0), row(T, 0, 1.0), row(T - 300, 10, 0.5)]),
    )
    .await;
    assert_eq!(answered(bars).await, Ok(vec![(T, 1.0), (T + 300, 2.0)]));
}

/// An equity's 24h hour is asked on the socket, as its extended one is: the
/// `tho=false` candles hold the overnight hours (AAPL's 1h first at 01:00Z).
#[tokio::test]
async fn an_equity_hour_in_the_24h_session_is_asked_native() {
    const AAPL_1H: &str = "AAPL{=h,tho=false,a=m}";
    let row = |time: i64, flags: u64, close: f64| json!({"close": close, "eventFlags": flags, "eventSymbol": AAPL_1H, "eventType": "Candle", "eventTime": 0, "high": close, "impVolatility": "NaN", "low": close, "open": close, "openInterest": "NaN", "time": time * 1000, "volume": 7.0, "vwap": close, "sequence": 0, "count": 1});
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    let stream = Arc::new(stream(&server, &md).await);
    let reader = stream.clone();
    let bars: Read = tokio::spawn(async move {
        reader
            .get_bars_session(
                &subject("equity:AAPL"),
                Timeframe::OneHour,
                T,
                T + 7_200,
                Adjustment::SplitSpinoff,
                EquitySession::H24,
            )
            .await
    });
    let mut peer = peer(&mut peers).await;
    peer.handshake(true).await;
    let add = &peer.recv().await["add"][0];
    assert_eq!(
        (add["symbol"].as_str(), add["fromTime"].as_i64()),
        (Some(AAPL_1H), Some(T * 1000))
    );
    peer.rows(
        9,
        json!([
            row(T + 3_600, 4, 2.0),
            row(T, 0, 1.0),
            row(T - 3_600, 10, 0.5)
        ]),
    )
    .await;
    assert_eq!(answered(bars).await, Ok(vec![(T, 1.0), (T + 3_600, 2.0)]));
}

/// An equity's TotalView book, a pair's book and the equity's quotes, each
/// held on an open socket whose peer took their adds.
async fn two_books() -> (
    Peer,
    [broadcast::Receiver<Tick>; 3],
    (RhWebStream, MockServer, mpsc::UnboundedReceiver<Peer>),
) {
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    let stream = stream(&server, &md).await;
    let mut rxs = Vec::new();
    for (feed, item) in [
        (Feed::Depth, "equity:AAPL"),
        (Feed::Depth, "crypto:BTC/USD"),
        (Feed::Quotes, "equity:AAPL"),
    ] {
        rxs.push(stream.subscribe_ticks(feed, &subject(item)).await.unwrap());
    }
    let mut peer = peer(&mut peers).await;
    peer.handshake(true).await;
    added(&mut peer, 3).await;
    let Ok(rxs) = rxs.try_into() else {
        unreachable!("three subscriptions")
    };
    (peer, rxs, (stream, server, peers))
}

fn order_of(symbol: &str) -> Value {
    json!({"eventFlags": 0, "eventSymbol": symbol, "eventType": "Order", "index": "1", "side": "BUY", "sequence": 0, "price": 1.0, "size": 1.0, "time": 1793922826112_i64})
}

fn quote_of(symbol: &str) -> Value {
    json!({"askPrice": 2.0, "askSize": 1.0, "askTime": 0, "bidPrice": 1.0, "bidSize": 1.0, "bidTime": 0, "eventSymbol": symbol, "eventType": "Quote"})
}

async fn next_tick(rx: &mut broadcast::Receiver<Tick>) -> Tick {
    tokio::time::timeout(WAIT, rx.recv())
        .await
        .expect("a tick")
        .expect("the fan-out runs")
}

async fn order_error(peer: &mut Peer) {
    peer.send(
        json!({"type": "ERROR", "channel": 11, "error": "BAD_ACTION", "message": "feed refused"}),
    )
    .await;
}

/// The `Order` channel's `ERROR`, then the client reopening channel 11
/// alone: its `CHANNEL_REQUEST` answered, its `FEED_SETUP`, and one reset
/// `FEED_SUBSCRIPTION` adding both books again.
async fn errored_and_reopened(peer: &mut Peer) {
    order_error(peer).await;
    let request = peer.recv().await;
    assert_eq!(
        (request["type"].as_str(), request["channel"].as_u64()),
        (Some("CHANNEL_REQUEST"), Some(11)),
        "{request}"
    );
    peer.send(json!({"type": "CHANNEL_OPENED", "channel": 11, "service": "FEED", "version": 1, "parameters": {"contract": "AUTO", "subFormat": "LIST"}})).await;
    let setup = peer.recv().await;
    assert_eq!(
        (setup["type"].as_str(), setup["channel"].as_u64()),
        (Some("FEED_SETUP"), Some(11)),
        "{setup}"
    );
    let mut sub = peer.recv().await;
    let mut adds = sub["add"].as_array().cloned().unwrap_or_default();
    adds.sort_by_key(|add| add["symbol"].as_str().unwrap_or_default().to_string());
    sub["add"] = adds.into();
    assert_eq!(
        sub,
        json!({"type": "FEED_SUBSCRIPTION", "channel": 11, "reset": true, "add": [
            {"type": "Order", "symbol": "AAPL", "source": "NTV"},
            {"type": "Order", "symbol": "BTC/USD:CXBITS", "source": "AGGREGATE"},
        ]})
    );
}

/// One `ERROR` on the `Order` channel every class's book shares reopens that
/// channel alone: both books stream on after it, and the quotes on their own
/// channel never pause, the socket never redialled.
#[tokio::test]
async fn an_order_channel_error_reopens_that_channel_and_both_books_stream_on() {
    let (mut peer, [mut aapl, mut btc, mut quotes], (_stream, _server, mut peers)) =
        two_books().await;
    errored_and_reopened(&mut peer).await;
    peer.rows(1, json!([quote_of("AAPL")])).await;
    let tick = next_tick(&mut quotes).await;
    assert!(
        matches!(&tick, Tick::Rows(rows) if *rows == [quote_of("AAPL")]),
        "{tick:?}"
    );
    peer.rows(11, json!([order_of("AAPL"), order_of("BTC/USD:CXBITS")]))
        .await;
    for (rx, symbol) in [(&mut aapl, "AAPL"), (&mut btc, "BTC/USD:CXBITS")] {
        let tick = next_tick(rx).await;
        assert!(
            matches!(&tick, Tick::Rows(rows) if *rows == [order_of(symbol)]),
            "{tick:?}"
        );
    }
    assert!(peers.try_recv().is_err(), "no redial");
}

/// A channel reopens once a connection: its rows since do not arm a second
/// retry, so its next `ERROR` lapses its books with the vendor's words, the
/// quotes streaming on.
#[tokio::test]
async fn a_second_order_channel_error_after_rows_lapses_both_books() {
    let (mut peer, [mut aapl, mut btc, mut quotes], _kept) = two_books().await;
    errored_and_reopened(&mut peer).await;
    peer.rows(11, json!([order_of("AAPL")])).await;
    assert!(matches!(next_tick(&mut aapl).await, Tick::Rows(_)));
    order_error(&mut peer).await;
    let words = Lost::Over("BAD_ACTION: feed refused".into());
    for rx in [&mut aapl, &mut btc] {
        let tick = next_tick(rx).await;
        assert!(
            matches!(&tick, Tick::Ended(why) if *why == words),
            "{tick:?}"
        );
    }
    peer.rows(1, json!([quote_of("AAPL")])).await;
    let tick = next_tick(&mut quotes).await;
    assert!(
        matches!(&tick, Tick::Rows(rows) if *rows == [quote_of("AAPL")]),
        "{tick:?}"
    );
}

/// A reopened channel the socket never answers `CHANNEL_OPENED` on within
/// the handshake's bound lapses its books; the quotes stream on.
#[tokio::test]
async fn a_reopen_with_no_open_within_the_handshake_lapses_both_books() {
    let (mut peer, [mut aapl, mut btc, mut quotes], _kept) = two_books().await;
    order_error(&mut peer).await;
    let request = peer.recv().await;
    assert_eq!(
        request["type"].as_str(),
        Some("CHANNEL_REQUEST"),
        "{request}"
    );
    tokio::time::pause();
    for rx in [&mut aapl, &mut btc] {
        let tick = tokio::time::timeout(dxlink::HANDSHAKE + 2 * PRUNE, rx.recv())
            .await
            .expect("a lapse")
            .expect("the fan-out runs");
        assert!(matches!(&tick, Tick::Ended(Lost::Over(_))), "{tick:?}");
    }
    tokio::time::resume();
    peer.rows(1, json!([quote_of("AAPL")])).await;
    let tick = next_tick(&mut quotes).await;
    assert!(
        matches!(&tick, Tick::Rows(rows) if *rows == [quote_of("AAPL")]),
        "{tick:?}"
    );
}

/// A REST host listing `$SPX`'s chains, SPXW's 2026-12-08 expiry a call and
/// a put at 7410 and a call at 7415.
async fn spx_chain(md: &str) -> MockServer {
    let server = rest(md, granted()).await;
    let body = |at: &str, body: Value| {
        Mock::given(method("GET"))
            .and(path(at.to_string()))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
    };
    body("/indexes/", json!({"next": null, "results": [
        {"id": "spx-id", "symbol": "SPX", "state": "active", "tradable_chain_ids": ["chain-spx", "chain-spxw"]},
    ]}))
    .mount(&server)
    .await;
    let chain = |id: &str, symbol: &str, dates: &[&str]| {
        json!({"id": id, "symbol": symbol, "expiration_dates": dates,
            "trade_value_multiplier": "100.0000", "can_open_position": true, "settle_on_open": false,
            "min_ticks_multileg": {"above_tick": "0.05", "below_tick": "0.05", "cutoff_price": null}})
    };
    body(
        "/options/chains/",
        json!({"next": null, "results": [
            chain("chain-spx", "SPX", &["2026-12-18"]),
            chain("chain-spxw", "SPXW", &["2026-12-08", "2026-12-18"]),
        ]}),
    )
    .mount(&server)
    .await;
    let contract = |kind: &str, strike: u32| {
        json!({"id": format!("{kind}-{strike}"), "chain_id": "chain-spxw", "chain_symbol": "SPXW",
            "expiration_date": "2026-12-08", "strike_price": format!("{strike}.0000"), "type": kind,
            "state": "active", "tradability": "tradable", "trade_value_multiplier": "100.0000",
            "min_ticks": {"above_tick": "0.10", "below_tick": "0.05", "cutoff_price": "3.00"}})
    };
    body(
        "/options/instruments/",
        json!({"next": null, "results": [
            contract("call", 7410), contract("put", 7410), contract("call", 7415),
        ]}),
    )
    .mount(&server)
    .await;
    server
}

/// Each entry the `FEED_SUBSCRIPTION`s `peer` takes remove, until `n`, by channel.
async fn removed(peer: &mut Peer, n: usize) -> Vec<(u64, Value)> {
    let mut removes = Vec::new();
    while removes.len() < n {
        // A remove goes out at the next prune, up to `PRUNE` away: past `recv`'s `WAIT`.
        let sub = peer.recv_within(PRUNE * 3).await;
        for remove in sub["remove"].as_array().into_iter().flatten() {
            removes.push((sub["channel"].as_u64().unwrap(), remove.clone()));
        }
    }
    removes.sort_by_key(|(channel, _)| *channel);
    removes
}

/// A live chain of `$SPX` narrowed to the 7410 calls of 2026-12-08 subscribes
/// that contract's `Quote`, `Trade`, `Greeks` and `Summary`, as the web app's
/// chain does; four rows shaped as the HAR's fill one row; dropped, it removes all four.
#[tokio::test(flavor = "multi_thread")]
async fn a_live_chain_streams_each_contracts_quote_trade_greeks_and_summary() {
    use taji_brokerage::DataProduct;
    use taji_plugin::vendor::{Source as _, TickAsk, TickEvent, tick_channel};
    const C7410: &str = ".SPXW261208C7410";
    let (md, mut peers) = md().await;
    let server = spx_chain(&md).await;
    let (_tmp, store) = taji_trading::hub::fake::store();
    let client = source::test_client(&server.uri(), &md);
    let (hub, web) = source::web_hub(client, tokio::runtime::Handle::current(), store);
    let cx = taji_trading::hub::fake::cx(&hub, provider());
    let ask = |class, product, asked: &str| TickAsk {
        class,
        product,
        asked: subject(asked),
        from: None,
        expiry: None,
        right: None,
        strike_min: None,
        strike_max: None,
        words: BTreeMap::new(),
        session: EquitySession::Regular,
    };
    let (held_tx, _held) = tick_channel(16);
    let aapl = ask(InstrumentClass::Equity, DataProduct::Quotes, "equity:AAPL");
    let _aapl = web.open_ticks(&cx, &aapl, held_tx).unwrap();
    let mut peer = peer(&mut peers).await;
    peer.handshake(true).await;
    added(&mut peer, 3).await;

    let chain = TickAsk {
        expiry: Some("2026-12-08".parse().unwrap()),
        right: Some(OptionRight::Call),
        strike_min: Some(Decimal::from(7410)),
        strike_max: Some(Decimal::from(7410)),
        ..ask(InstrumentClass::Option, DataProduct::Chains, "index:$SPX")
    };
    let (tx, mut rx) = tick_channel(16);
    let task = web.open_ticks(&cx, &chain, tx).unwrap();
    let entry = |kind: &str| json!({"type": kind, "symbol": C7410});
    let four = vec![
        (1, entry("Quote")),
        (3, entry("Trade")),
        (13, entry("Greeks")),
        (15, entry("Summary")),
    ];
    assert_eq!(added(&mut peer, 4).await, four);

    for (channel, row) in [
        (
            1,
            json!({"askPrice": 41.0, "askSize": "NaN", "askTime": 0, "bidPrice": 40.0, "bidSize": "NaN", "bidTime": 0, "eventSymbol": C7410, "eventType": "Quote"}),
        ),
        (
            13,
            json!({"delta": 0.5, "eventSymbol": C7410, "eventType": "Greeks", "gamma": 0.004, "volatility": 0.25, "rho": 0.5, "theta": -4.0, "time": 1800000001000_i64, "vega": 3.0}),
        ),
        (
            3,
            json!({"price": 40.25, "dayVolume": 1000.0, "eventSymbol": C7410, "eventType": "Trade", "time": 1799999998000_i64}),
        ),
        (
            15,
            json!({"dayClosePrice": 40.25, "dayLowPrice": 25.0, "dayOpenPrice": 30.0, "dayHighPrice": 50.0, "eventSymbol": C7410, "eventType": "Summary", "prevDayClosePrice": 45.0, "prevDayVolume": 100.0, "openInterest": 100}),
        ),
    ] {
        peer.rows(channel, json!([row])).await;
    }
    let mut last = None;
    for _ in 0..4 {
        match tokio::time::timeout(WAIT, rx.recv())
            .await
            .unwrap()
            .unwrap()
        {
            TickEvent::Batch(batch) => last = Some(batch),
            other => panic!("{other:?}"),
        }
    }
    let rows = taji_brokerage::read::chain_rows(&last.unwrap()).unwrap();
    let [row] = rows.as_slice() else {
        panic!("one row: {rows:?}")
    };
    let starts = |figure: Option<Decimal>, digits: &str| {
        figure.is_some_and(|figure| figure.to_string().starts_with(digits))
    };
    assert_eq!(row.contract, "SPXW261208C07410000");
    assert_eq!(
        (row.bid, row.ask, row.mid, row.last),
        (
            Some("40.0".parse().unwrap()),
            Some("41.0".parse().unwrap()),
            Some("40.5".parse().unwrap()),
            Some("40.25".parse().unwrap())
        )
    );
    assert_eq!((row.volume, row.open_interest), (Some(1000), Some(100)));
    let ladder = |rungs: &[(&str, &str)]| {
        Some(taji_brokerage::facts::Ticks(
            (rungs.iter())
                .map(|(from, increment)| taji_brokerage::facts::Rung {
                    from: from.parse().unwrap(),
                    increment: increment.parse().unwrap(),
                })
                .collect(),
        ))
    };
    assert_eq!(
        (&row.facts.ticks, &row.facts.spread_ticks),
        (
            &ladder(&[("0", "0.05"), ("3", "0.10")]),
            &ladder(&[("0", "0.05")])
        )
    );
    assert!(starts(row.iv, "0.25"), "{:?}", row.iv);
    assert!(starts(row.delta, "0.5"), "{:?}", row.delta);
    assert!(starts(row.theta, "-4"), "{:?}", row.theta);
    assert!(starts(row.vega, "3"), "{:?}", row.vega);
    assert!(starts(row.rho, "0.5"), "{:?}", row.rho);

    task.abort();
    drop(rx);
    assert_eq!(removed(&mut peer, 4).await, four);
}

/// A live `statistics` stream of `$SPX` subscribes `SPX`'s `Summary`,
/// `Underlying` and `Series`; each md frame is one batch whose rows name
/// `$SPX`; dropped, it removes all three.
#[tokio::test(flavor = "multi_thread")]
async fn a_live_statistics_stream_frames_each_md_frame_as_a_batch_naming_the_asked_item() {
    use taji_brokerage::DataProduct;
    use taji_plugin::vendor::{Source as _, TickAsk, TickEvent, tick_channel};
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    let (_tmp, store) = taji_trading::hub::fake::store();
    let client = source::test_client(&server.uri(), &md);
    let (hub, web) = source::web_hub(client, tokio::runtime::Handle::current(), store);
    let cx = taji_trading::hub::fake::cx(&hub, provider());
    let ask = |class, product, asked: &str| TickAsk {
        class,
        product,
        asked: subject(asked),
        from: None,
        expiry: None,
        right: None,
        strike_min: None,
        strike_max: None,
        words: BTreeMap::new(),
        session: EquitySession::Regular,
    };
    let (held_tx, _held) = tick_channel(16);
    let aapl = ask(InstrumentClass::Equity, DataProduct::Quotes, "equity:AAPL");
    let _aapl = web.open_ticks(&cx, &aapl, held_tx).unwrap();
    let mut peer = peer(&mut peers).await;
    peer.handshake(true).await;
    added(&mut peer, 3).await;

    let (tx, mut rx) = tick_channel(16);
    let spx = ask(
        InstrumentClass::Index,
        DataProduct::Statistics,
        "index:$SPX",
    );
    let task = web.open_ticks(&cx, &spx, tx).unwrap();
    let three = vec![
        (15, json!({"type": "Summary", "symbol": "SPX"})),
        (19, json!({"type": "Underlying", "symbol": "SPX"})),
        (21, json!({"type": "Series", "symbol": "SPX"})),
    ];
    assert_eq!(added(&mut peer, 3).await, three);

    peer.rows(15, json!([{"eventSymbol": "SPX", "eventType": "Summary", "dayId": 20_800, "dayOpenPrice": 7_395.0, "dayHighPrice": 7_420.0, "dayLowPrice": 7_390.0, "dayClosePrice": 7_400.5, "dayClosePriceType": "INDICATIVE"}]))
        .await;
    peer.rows(
        21,
        json!([
            {"eventSymbol": "SPX", "eventType": "Series", "expiration": 20_807, "volatility": 0.19},
            {"eventSymbol": "SPX", "eventType": "Series", "expiration": 20_814, "volatility": 0.21},
        ]),
    )
    .await;
    // Each row's `(symbol, stat, ts_ref)`.
    let rows_of = |batch: &arrow::array::RecordBatch| {
        use arrow::array::{Array as _, AsArray as _};
        let text = |name: &str| {
            batch
                .column_by_name(name)
                .unwrap()
                .as_string::<i32>()
                .clone()
        };
        let (symbol, stat) = (text("symbol"), text("stat"));
        let ts_ref = batch
            .column_by_name("ts_ref")
            .unwrap()
            .as_primitive::<arrow::datatypes::Int64Type>()
            .clone();
        (0..batch.num_rows())
            .map(|i| {
                (
                    symbol.value(i).to_string(),
                    stat.value(i).to_string(),
                    ts_ref.is_valid(i).then(|| ts_ref.value(i)),
                )
            })
            .collect::<Vec<_>>()
    };
    let mut frames = Vec::new();
    for _ in 0..2 {
        match tokio::time::timeout(WAIT, rx.recv())
            .await
            .unwrap()
            .unwrap()
        {
            TickEvent::Batch(batch) => frames.push(rows_of(&batch)),
            other => panic!("{other:?}"),
        }
    }
    frames.sort_by_key(Vec::len);
    let day_ns = 86_400 * 1_000_000_000_i64;
    let row = |stat: &str, ts_ref: i64| ("$SPX".to_string(), stat.to_string(), Some(ts_ref));
    assert_eq!(
        frames,
        [
            vec![
                row("expiry_iv", 20_807 * day_ns),
                row("expiry_iv", 20_814 * day_ns)
            ],
            vec![
                row("open", 20_800 * day_ns),
                row("high", 20_800 * day_ns),
                row("low", 20_800 * day_ns)
            ],
        ],
        "the close is not final: no close row"
    );

    task.abort();
    drop(rx);
    assert_eq!(removed(&mut peer, 3).await, three);
}

/// An option's live quote states its sides' sizes in contracts: the md socket's `Quote` states
/// `NaN` for every option (the 2026-12-03 HAR), so they are `marketdata/options/`'s, each kept
/// only while its side stands at the price that read stated.
#[tokio::test(flavor = "multi_thread")]
async fn an_options_live_quote_states_the_sizes_marketdata_options_does() {
    use taji_brokerage::DataProduct;
    use taji_plugin::vendor::{Source as _, TickAsk, TickEvent, tick_channel};
    const C100: &str = ".AAPL261218C100";
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    let body = |at: &str, body: Value| {
        Mock::given(method("GET"))
            .and(path(at.to_string()))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
    };
    body("/options/instruments/", json!({"next": null, "results": [
        {"id": "c100-id", "chain_id": "chain-aapl", "chain_symbol": "AAPL", "expiration_date": "2026-12-18",
            "strike_price": "100.0000", "type": "call", "state": "active", "tradability": "tradable",
            "trade_value_multiplier": "100.0000"},
    ]}))
    .mount(&server)
    .await;
    body("/marketdata/options/", json!({"results": [
        {"instrument_id": "c100-id", "bid_price": "2.0000", "bid_size": 10, "ask_price": "2.1000",
            "ask_size": 20, "updated_at": "2026-12-04T16:00:00Z"},
    ]}))
    .mount(&server)
    .await;
    let (_tmp, store) = taji_trading::hub::fake::store();
    let client = source::test_client(&server.uri(), &md);
    let (hub, web) = source::web_hub(client, tokio::runtime::Handle::current(), store);
    let cx = taji_trading::hub::fake::cx(&hub, provider());
    let ask = TickAsk {
        class: InstrumentClass::Option,
        product: DataProduct::Quotes,
        asked: subject("option:AAPL261218C00100000"),
        from: None,
        expiry: None,
        right: None,
        strike_min: None,
        strike_max: None,
        words: BTreeMap::new(),
        session: EquitySession::Regular,
    };
    let (tx, mut rx) = tick_channel(16);
    let task = web.open_ticks(&cx, &ask, tx).unwrap();
    let mut peer = peer(&mut peers).await;
    peer.handshake(true).await;
    added(&mut peer, 2).await;
    let quote = |bid: f64| json!({"askPrice": 2.1, "askSize": "NaN", "askTime": 0, "bidPrice": bid, "bidSize": "NaN", "bidTime": 0, "eventSymbol": C100, "eventType": "Quote"});
    let d = |text: &str| Some(text.parse::<Decimal>().unwrap());
    // Each side's size once its price is the read's: the quote again when the read lands.
    let sized = async {
        loop {
            if let TickEvent::Quote(q) = rx.recv().await.unwrap()
                && q.bid_size.is_some()
            {
                return q;
            }
        }
    };
    peer.rows(1, json!([quote(2.0)])).await;
    let q = tokio::time::timeout(WAIT, sized)
        .await
        .expect("a sized quote");
    assert_eq!(
        (q.bid_price, q.bid_size, q.ask_price, q.ask_size),
        (d("2.0"), d("10"), d("2.1"), d("20"))
    );
    // A side off the read's price states no size: the size was another price's.
    peer.rows(1, json!([quote(2.05)])).await;
    let moved = tokio::time::timeout(WAIT, async {
        loop {
            if let TickEvent::Quote(q) = rx.recv().await.unwrap()
                && q.bid_price == d("2.05")
            {
                return q;
            }
        }
    })
    .await
    .expect("the moved quote");
    assert_eq!((moved.bid_size, moved.ask_size), (None, d("20")));
    task.abort();
}

/// A now `statistics` read of `$SPX` subscribes its `optstat` and its daily
/// candles, each on its own channel; its answer holds the `optstat` figures
/// and each session's `iv`, and each subscription is removed once answered.
#[tokio::test(flavor = "multi_thread")]
async fn a_statistics_read_takes_the_optstat_row_and_the_daily_candles() {
    use taji_brokerage::DataProduct;
    use taji_brokerage::reference::Stat;
    use taji_plugin::vendor::{Source as _, TickAsk, Unit, tick_channel};
    const DAILY: &str = "SPX{=d,a=m}";
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    let (_tmp, store) = taji_trading::hub::fake::store();
    let client = source::test_client(&server.uri(), &md);
    let (hub, web) = source::web_hub(client, tokio::runtime::Handle::current(), store);
    let cx = taji_trading::hub::fake::cx(&hub, provider());
    let aapl = TickAsk {
        class: InstrumentClass::Equity,
        product: DataProduct::Quotes,
        asked: subject("equity:AAPL"),
        from: None,
        expiry: None,
        right: None,
        strike_min: None,
        strike_max: None,
        words: BTreeMap::new(),
        session: EquitySession::Regular,
    };
    let (held_tx, _held) = tick_channel(16);
    let _aapl = web.open_ticks(&cx, &aapl, held_tx).unwrap();
    let mut peer = peer(&mut peers).await;
    peer.handshake(true).await;
    added(&mut peer, 3).await;

    let ask = Unit {
        product: DataProduct::Statistics,
        class: InstrumentClass::Index,
        asked: Some(subject("index:$SPX")),
        // As `get/statistics` asks it: `from` required, `to` through now.
        from: Some(taji_plugin::clock::now().as_second() - 30 * 86_400),
        to: Some(taji_plugin::vendor::brokerage::read::open_end(
            taji_plugin::clock::now().as_second(),
        )),
        limit: None,
        words: BTreeMap::new(),
        refresh: false,
    };
    let read = {
        let (web, cx, ask) = (web.clone(), cx.clone(), ask.clone());
        tokio::spawn(async move { web.raw_read(&cx, &ask).await })
    };
    let adds = added(&mut peer, 2).await;
    assert_eq!(
        (adds[0].0, &adds[0].1["type"], &adds[0].1["symbol"]),
        (9, &json!("Candle"), &json!(DAILY))
    );
    assert_eq!(adds[0].1["instrumentType"], "index");
    let optstat = json!({"type": "Configuration", "symbol": "SPX{type=optstat}"});
    assert_eq!(adds[1], (17, optstat.clone()));

    let now = taji_plugin::clock::now().as_second();
    let yesterday = now - now.rem_euclid(86_400) - 86_400;
    let day = |time: i64, flags: u64, iv: Value| json!({"close": 6850.0, "eventFlags": flags, "eventSymbol": DAILY, "eventType": "Candle", "eventTime": 0, "high": 6860.0, "impVolatility": iv, "low": 6840.0, "open": 6845.0, "openInterest": "NaN", "time": time * 1000, "volume": "NaN", "vwap": "NaN", "sequence": 0, "count": 0});
    peer.rows(
        17,
        json!([{"eventSymbol": "SPX{type=optstat}", "eventType": "Configuration",
        "attachment": {"iv": 0.25, "ivPercentile": 50.0, "hv": "NaN"}}]),
    )
    .await;
    peer.rows(
        9,
        json!([
            day(yesterday, 4, json!(0.18)),
            day(yesterday - 86_400, 0, json!(0.17)),
            {"close": "NaN", "eventFlags": 10, "eventSymbol": DAILY, "eventType": "Candle", "time": (yesterday - 2 * 86_400) * 1000}
        ]),
    )
    .await;
    let raw = tokio::time::timeout(WAIT, read)
        .await
        .expect("an answer")
        .unwrap()
        .expect("a raw read")
        .expect("read");
    assert_eq!(raw.format, source::STATISTICS_FORMAT);
    let body = (source::FACTS.parse)(raw.format, &raw.pages, &ask, now).unwrap();
    let rows: Vec<(Option<Stat>, i64, Decimal)> = source::statistics_rows(&body, now)
        .iter()
        .map(|row| (row.stat, row.ts_event / 1_000_000_000, row.price.unwrap()))
        .collect();
    let d = |text: &str| text.parse::<Decimal>().unwrap();
    assert_eq!(
        rows,
        [
            (Some(Stat::Iv), now, d("0.25")),
            (Some(Stat::IvPercentile), now, d("50")),
            (Some(Stat::Iv), yesterday - 86_400, d("0.17")),
            (Some(Stat::Iv), yesterday, d("0.18")),
        ]
    );
    let removes = removed(&mut peer, 2).await;
    assert_eq!((removes[0].0, &removes[0].1["symbol"]), (9, &json!(DAILY)));
    assert_eq!(removes[1], (17, optstat));
}

/// A past `statistics` read with no `from` reaches back a year from its `to`
/// word, and asks no now `optstat`.
#[tokio::test]
async fn a_past_statistics_read_reaches_back_from_its_instant() {
    use taji_brokerage::DataProduct;
    use taji_plugin::vendor::{Source as _, TickAsk, Unit, tick_channel};
    const DAILY: &str = "SPX{=d,a=m}";
    const AT: i64 = 1_748_822_400; // 2025-06-02 00:00 UTC
    let (md, mut peers) = md().await;
    let server = rest(&md, granted()).await;
    let (_tmp, store) = taji_trading::hub::fake::store();
    let client = source::test_client(&server.uri(), &md);
    let (hub, web) = source::web_hub(client, tokio::runtime::Handle::current(), store);
    let cx = taji_trading::hub::fake::cx(&hub, provider());
    let aapl = TickAsk {
        class: InstrumentClass::Equity,
        product: DataProduct::Quotes,
        asked: subject("equity:AAPL"),
        from: None,
        expiry: None,
        right: None,
        strike_min: None,
        strike_max: None,
        words: BTreeMap::new(),
        session: EquitySession::Regular,
    };
    let (held_tx, _held) = tick_channel(16);
    let _aapl = web.open_ticks(&cx, &aapl, held_tx).unwrap();
    let mut peer = peer(&mut peers).await;
    peer.handshake(true).await;
    added(&mut peer, 3).await;

    let ask = Unit {
        product: DataProduct::Statistics,
        class: InstrumentClass::Index,
        asked: Some(subject("index:$SPX")),
        from: None,
        to: None,
        limit: None,
        words: [("to".to_string(), AT.to_string())].into(),
        refresh: false,
    };
    let read = {
        let (web, cx, ask) = (web.clone(), cx.clone(), ask.clone());
        tokio::spawn(async move { web.raw_read(&cx, &ask).await })
    };
    let adds = added(&mut peer, 1).await;
    assert_eq!(
        (adds[0].0, &adds[0].1["symbol"], &adds[0].1["fromTime"]),
        (9, &json!(DAILY), &json!((AT - 365 * 86_400) * 1000))
    );
    let day = AT - 86_400;
    peer.rows(
        9,
        json!([{"close": 5900.0, "eventFlags": 4, "eventSymbol": DAILY, "eventType": "Candle", "eventTime": 0, "high": 5910.0, "impVolatility": 0.16, "low": 5890.0, "open": 5895.0, "openInterest": "NaN", "time": day * 1000, "volume": "NaN", "vwap": "NaN", "sequence": 0, "count": 0},
        {"close": "NaN", "eventFlags": 10, "eventSymbol": DAILY, "eventType": "Candle", "time": (day - 86_400) * 1000}]),
    )
    .await;
    tokio::time::timeout(WAIT, read)
        .await
        .expect("an answer before any optstat wait")
        .unwrap()
        .expect("a raw read")
        .expect("read");
    let removes = removed(&mut peer, 1).await;
    assert_eq!((removes[0].0, &removes[0].1["symbol"]), (9, &json!(DAILY)));
}

/// The link's risk line and the plugin page both say the route is unofficial, in words that say so plainly.
#[test]
fn the_manifest_and_the_page_say_it_is_unofficial() {
    for (name, text) in [
        ("taji-plugin.toml", include_str!("../taji-plugin.toml")),
        ("README.md", include_str!("../README.md")),
    ] {
        for words in [
            "Uses Robinhood's web API",
            "not officially supported by Robinhood",
        ] {
            assert!(text.contains(words), "{name} lacks {words:?}");
        }
    }
}

/// A window stream and the window's side of it: its orders and its `down`.
fn window() -> (
    RhWebStream,
    mpsc::UnboundedReceiver<Control>,
    Arc<Mutex<Option<String>>>,
) {
    let (orders, rx) = mpsc::unbounded_channel();
    let down = Arc::new(Mutex::new(None));
    let end = WindowEnd {
        orders,
        down: down.clone(),
    };
    (RhWebStream::window(end), rx, down)
}

async fn window_bars(stream: &RhWebStream, text: &str) -> broadcast::Receiver<BarEvent> {
    (stream.subscribe_bars(&subject(text), Timeframe::OneMinute, None))
        .await
        .unwrap()
}

/// The `Add` the window was ordered, each entry's kind and symbol.
fn ordered(orders: &mut mpsc::UnboundedReceiver<Control>) -> Vec<(Kind, String)> {
    match orders.try_recv() {
        Ok(Control::Add(entries)) => (entries.into_iter())
            .map(|entry| (entry.kind, entry.symbol))
            .collect(),
        Ok(Control::Remove(_)) => panic!("a remove, not an add"),
        Err(e) => panic!("no order: {e}"),
    }
}

#[tokio::test]
async fn a_window_stream_orders_its_add_and_fans_live_rows() {
    let (stream, mut orders, _) = window();
    let mut rx = window_bars(&stream, "equity:AAPL").await;
    assert_eq!(
        ordered(&mut orders),
        [(Kind::Candle, "AAPL{=m,tho=false,a=m}".to_string())]
    );
    assert!(orders.try_recv().is_err(), "one order");
    assert_eq!(stream.wanted_bars().as_deref(), Some("AAPL"));

    let minute = 1_700_000_040_000;
    stream.deliver(vec![candle(minute, 0, 1.0)]);
    stream.deliver(vec![candle(minute + 60_000, 0, 2.0)]);
    let mut seen = Vec::new();
    for _ in 0..3 {
        let s = bar(&mut rx).await;
        seen.push((s.symbol, s.bar.time, s.bar.close, s.is_closed));
    }
    let at = minute / 1000;
    let aapl = || "AAPL".to_string();
    assert_eq!(
        seen,
        [
            (aapl(), at, Decimal::ONE, false),
            (aapl(), at, Decimal::ONE, true),
            (aapl(), at + 60, Decimal::TWO, false),
        ]
    );
}

#[tokio::test]
async fn a_window_lapse_closes_bars_names_why_and_takes_a_new_subscription() {
    let (stream, mut orders, down) = window();
    let aapl = subject("equity:AAPL");
    let mut status = stream.stream_status_rx(&aapl).unwrap();
    let mut rx = window_bars(&stream, "equity:AAPL").await;
    ordered(&mut orders);
    assert_eq!(stream.ended(&aapl), None);

    *down.lock().unwrap() = Some("the Robinhood window closed".into());
    stream.lapse();
    assert!(matches!(
        rx.recv().await,
        Err(broadcast::error::RecvError::Closed)
    ));
    assert!(matches!(
        status.recv().await,
        Ok(StreamStatus::Disconnected)
    ));
    assert_eq!(
        stream.ended(&aapl).as_deref(),
        Some("the Robinhood window closed")
    );
    assert_eq!(stream.wanted_bars(), None);

    let mut msft = window_bars(&stream, "equity:MSFT").await;
    assert_eq!(
        ordered(&mut orders),
        [(Kind::Candle, "MSFT{=m,tho=false,a=m}".to_string())]
    );
    stream.deliver(vec![candle(60_000, 0, 1.0)]);
    assert!(
        tokio::time::timeout(Duration::from_millis(50), msft.recv())
            .await
            .is_err(),
        "an AAPL row reaches no MSFT consumer"
    );
}

#[tokio::test]
async fn a_window_stream_holds_one_symbol() {
    let (stream, mut orders, _) = window();
    let _aapl = window_bars(&stream, "equity:AAPL").await;
    ordered(&mut orders);
    let _again = window_bars(&stream, "equity:AAPL").await;
    assert!(orders.try_recv().is_err(), "a held symbol orders nothing");

    let msft = stream
        .subscribe_bars(&subject("equity:MSFT"), Timeframe::OneMinute, None)
        .await;
    assert!(
        matches!(&msft, Err(BrokerageError::Provider(why)) if why == "robinhood-web's window streams one symbol at a time"),
        "{msft:?}"
    );
    assert_eq!(stream.wanted_bars().as_deref(), Some("AAPL"));

    (stream.unsubscribe(&subject("equity:AAPL"), Timeframe::OneMinute))
        .await
        .unwrap();
    let _msft = window_bars(&stream, "equity:MSFT").await;
    assert_eq!(stream.wanted_bars().as_deref(), Some("MSFT"));
}

#[tokio::test]
async fn a_bars_symbol_after_the_others_receivers_dropped_is_accepted() {
    let (stream, mut orders, _) = window();
    let aapl = window_bars(&stream, "equity:AAPL").await;
    ordered(&mut orders);
    drop(aapl);

    let _msft = window_bars(&stream, "equity:MSFT").await;
    match orders.try_recv() {
        Ok(Control::Remove(entries)) => assert_eq!(
            (entries.into_iter())
                .map(|entry| (entry.kind, entry.symbol))
                .collect::<Vec<_>>(),
            [(Kind::Candle, "AAPL{=m,tho=false,a=m}".to_string())]
        ),
        _ => panic!("the old symbol is not removed at the vendor"),
    }
    assert_eq!(
        ordered(&mut orders),
        [(Kind::Candle, "MSFT{=m,tho=false,a=m}".to_string())]
    );
    assert_eq!(stream.wanted_bars().as_deref(), Some("MSFT"));
}

#[tokio::test]
async fn a_window_stream_refuses_ticks_history_and_other_classes() {
    let (stream, mut orders, _) = window();
    let unsupported = |result: Result<(), BrokerageError>| {
        assert!(
            matches!(result, Err(BrokerageError::Unsupported(_))),
            "{result:?}"
        );
    };
    let aapl = subject("equity:AAPL");
    unsupported(stream.subscribe_ticks(Feed::Quotes, &aapl).await.map(drop));
    unsupported(
        (stream.subscribe_ticks_all(&[(Feed::Trades, &aapl)]))
            .await
            .map(drop),
    );
    unsupported(
        (stream.get_bars(&aapl, Timeframe::OneMinute, 0, 60))
            .await
            .map(drop),
    );
    unsupported(stream.option_stats(&aapl, (0, 60), true).await.map(drop));
    for text in [
        "index:$SPX",
        "future:MNQZ26",
        "continuous:MNQ2!",
        "crypto:BTC/EUR",
        "option:AAPL261218C00100000",
        "equity:BRK.B",
        "equity:GOOGLE",
    ] {
        unsupported(
            (stream.subscribe_bars(&subject(text), Timeframe::OneMinute, None))
                .await
                .map(drop),
        );
    }
    assert!(orders.try_recv().is_err(), "nothing ordered");
}

#[tokio::test]
async fn a_window_stream_serves_crypto_and_a_front_future_keyed_by_root() {
    let (stream, mut orders, _) = window();
    let btc = window_bars(&stream, "crypto:BTC/USD").await;
    assert_eq!(
        ordered(&mut orders),
        [(Kind::Candle, "BTC/USD:CXBITS{=m,a=m}".to_string())]
    );
    assert_eq!(stream.wanted_bars().as_deref(), Some("BTC/USD:CXBITS"));
    drop(btc);
    (stream.unsubscribe(&subject("crypto:BTC/USD"), Timeframe::OneMinute))
        .await
        .unwrap();

    let _mes = window_bars(&stream, "continuous:@MES").await;
    assert_eq!(
        ordered(&mut orders),
        [(
            Kind::Candle,
            "/MES{=m,tho=false,a=m,cfmc=category}".to_string()
        )]
    );
    assert_eq!(stream.wanted_bars().as_deref(), Some("/MES"));
}

/// The supervisor faked: a start never answers; each start and `anew` is counted.
#[derive(Default)]
pub(crate) struct Unanswered {
    pub starts: std::sync::atomic::AtomicUsize,
    pub anew: std::sync::atomic::AtomicUsize,
}

impl taji_plugin::launch::Launch for Unanswered {
    fn start(
        &self,
        _sidecar: &str,
        _args: Vec<String>,
    ) -> taji_plugin::BoxFuture<
        'static,
        Result<taji_plugin::launch::Run, taji_plugin::launch::Refused>,
    > {
        self.starts
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Box::pin(std::future::pending())
    }

    fn anew(&self, _sidecar: &str) {
        self.anew.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// `launch`'s window under `dir`, on.
pub(crate) fn shared(launch: &Arc<Unanswered>, dir: &std::path::Path) -> Arc<window::Shared> {
    let sidecar = taji_plugin::launch::Sidecar::new("window", launch.clone());
    Arc::new(window::Shared::new(
        sidecar,
        dir.join("robinhood-window"),
        true,
    ))
}
