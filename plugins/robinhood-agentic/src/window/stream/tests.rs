//! The window stream and the window's side of it, faked: no Chrome, no network, no venue.

use std::time::Duration;

use rust_decimal::Decimal;
use serde_json::json;

use super::super::Shared;
use super::*;

const WAIT: Duration = Duration::from_secs(5);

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

/// The plugin's page says the window is unofficial, in words that say so plainly.
#[test]
fn the_readme_says_the_window_is_unofficial() {
    assert!(
        include_str!("../../../README.md").contains("not officially supported by Robinhood"),
        "README.md does not say the window is unofficial"
    );
}

/// A window's end whose wakes no one reads.
pub(crate) fn end() -> WindowEnd {
    WindowEnd {
        orders: mpsc::unbounded_channel().0,
        down: Arc::default(),
    }
}

/// A window stream and the window's side of it: its wakes and its `down`.
fn window() -> (
    WindowStream,
    mpsc::UnboundedReceiver<Control>,
    Arc<Mutex<Option<String>>>,
) {
    let (orders, rx) = mpsc::unbounded_channel();
    let down = Arc::new(Mutex::new(None));
    let end = WindowEnd {
        orders,
        down: down.clone(),
    };
    (WindowStream::window(end), rx, down)
}

async fn window_bars(stream: &WindowStream, text: &str) -> broadcast::Receiver<BarEvent> {
    (stream.subscribe_bars(&subject(text), Timeframe::OneMinute, None))
        .await
        .unwrap()
}

/// The window was woken once.
fn woken(orders: &mut mpsc::UnboundedReceiver<Control>) {
    assert!(orders.try_recv().is_ok(), "the window is woken");
    assert!(orders.try_recv().is_err(), "once");
}

#[tokio::test]
async fn a_window_stream_wakes_the_window_and_fans_live_rows() {
    let (stream, mut orders, _) = window();
    let mut rx = window_bars(&stream, "equity:AAPL").await;
    woken(&mut orders);
    assert_eq!(bars(&stream), ["AAPL"]);

    let minute = 1_700_000_040_000;
    stream.deliver(vec![candle(minute, 0, 1.0)]);
    stream.deliver(vec![
        candle(minute - 60_000, 0, 9.0),
        candle(minute + 60_000, 0, 2.0),
    ]);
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
        ],
        "an older minute's row revises nothing"
    );
}

#[tokio::test]
async fn a_window_lapse_closes_bars_names_why_and_takes_a_new_subscription() {
    let (stream, mut orders, down) = window();
    let aapl = subject("equity:AAPL");
    let mut status = stream.stream_status_rx(&aapl).unwrap();
    let mut rx = window_bars(&stream, "equity:AAPL").await;
    woken(&mut orders);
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
    assert!(bars(&stream).is_empty());

    let mut msft = window_bars(&stream, "equity:MSFT").await;
    woken(&mut orders);
    stream.deliver(vec![candle(60_000, 0, 1.0)]);
    assert!(
        tokio::time::timeout(Duration::from_millis(50), msft.recv())
            .await
            .is_err(),
        "an AAPL row reaches no MSFT consumer"
    );
}

/// A frame the pump read as ready but delivers after the lapse goes to no hold taken since, until the window is up.
#[tokio::test]
async fn a_frame_after_a_lapse_goes_nowhere_until_the_window_is_up() {
    let (stream, _orders, _) = window();
    stream.lapse();
    let mut rx = window_bars(&stream, "equity:AAPL").await;
    let mut quotes = (stream.hold_ticks(&subject("future:MESH27"), DataProduct::Quotes)).unwrap();
    let mut depth = stream.hold_depth(&subject("equity:AAPL")).unwrap();
    let frame = || {
        stream.deliver(vec![candle(60_000, 0, 1.0)]);
        stream.deliver_ticks(vec![book("/MESH27", 6000.0, 6000.25, 1_800_000_000_000)]);
        stream.deliver_book(&snapshot("AAPL", "NTV"));
    };
    frame();
    assert!(matches!(
        rx.try_recv(),
        Err(broadcast::error::TryRecvError::Empty)
    ));
    assert!(drained(&mut quotes).is_empty());
    assert!(frames(&mut depth).is_empty());

    stream.up();
    frame();
    assert_eq!(bar(&mut rx).await.bar.time, 60);
    assert_eq!(drained(&mut quotes).len(), 1);
    assert_eq!(frames(&mut depth).len(), 1);
}

/// The bars symbols the chart holds.
fn bars(stream: &WindowStream) -> Vec<String> {
    stream.chart_holds().bars.into_iter().collect()
}

#[tokio::test]
async fn a_window_stream_holds_every_bars_symbol_asked_each_new_one_woken() {
    let (stream, mut orders, _) = window();
    let _aapl = window_bars(&stream, "equity:AAPL").await;
    woken(&mut orders);
    let _again = window_bars(&stream, "equity:AAPL").await;
    assert!(orders.try_recv().is_err(), "a held symbol wakes nothing");
    let _msft = window_bars(&stream, "equity:MSFT").await;
    woken(&mut orders);
    assert_eq!(bars(&stream), ["AAPL", "MSFT"]);

    (stream.unsubscribe(&subject("equity:AAPL"), Timeframe::OneMinute))
        .await
        .unwrap();
    assert_eq!(bars(&stream), ["MSFT"]);
}

#[tokio::test]
async fn a_symbol_no_consumer_holds_is_not_the_charts_and_a_sweep_lets_it_go() {
    let (stream, _orders, _) = window();
    let aapl = window_bars(&stream, "equity:AAPL").await;
    stream.sweep();
    assert_eq!(bars(&stream), ["AAPL"]);
    drop(aapl);
    assert!(bars(&stream).is_empty(), "before the sweep");
    stream.sweep();
    assert!(locked(&stream.0.subs).is_empty());
}

#[tokio::test]
async fn the_charts_holds_are_each_class_and_product_as_the_page_spells_them() {
    let (stream, _orders, _) = window();
    let _q = (stream.hold_ticks(&subject("future:MESH27"), DataProduct::Quotes)).unwrap();
    let _t = (stream.hold_ticks(&subject("future:MNQH27"), DataProduct::Trades)).unwrap();
    let _row = (stream.hold_ticks(&subject("equity:AAPL"), DataProduct::Trades)).unwrap();
    let _fd = stream.hold_depth(&subject("continuous:@MES")).unwrap();
    let _cd = stream.hold_depth(&subject("crypto:BTC/USD")).unwrap();
    let _ed = stream.hold_depth(&subject("equity:AAPL")).unwrap();
    let holds = stream.chart_holds();
    let set = |s: &[&str]| s.iter().map(|s| s.to_string()).collect::<BTreeSet<_>>();
    assert_eq!(holds.future_quotes, set(&["/MESH27"]));
    assert_eq!(holds.future_trades, set(&["/MNQH27"]), "no equity row");
    assert_eq!(holds.future_depth, set(&["/MES"]));
    assert_eq!(holds.crypto_depth, set(&["BTC/USD:CXBITS"]));
    assert_eq!(holds.equity_depth, set(&["AAPL"]));
}

#[tokio::test]
async fn a_window_stream_refuses_other_intervals_and_classes() {
    let (stream, mut orders, _) = window();
    let five = stream
        .subscribe_bars(&subject("equity:AAPL"), Timeframe::FiveMinute, None)
        .await;
    assert!(matches!(five, Err(BrokerageError::Provider(_))), "{five:?}");
    for text in [
        "index:$SPX",
        "future:MNQZ26",
        "continuous:MNQ2!",
        "crypto:BTC/EUR",
        "option:AAPL261218C00100000",
        "equity:BRK.B",
        "equity:GOOGLE",
    ] {
        let refused = (stream.subscribe_bars(&subject(text), Timeframe::OneMinute, None))
            .await
            .map(drop);
        assert!(
            matches!(refused, Err(BrokerageError::Unsupported(_))),
            "{text}: {refused:?}"
        );
    }
    assert!(orders.try_recv().is_err(), "nothing woken");
}

#[tokio::test]
async fn a_window_stream_serves_crypto_and_a_front_future_keyed_by_root() {
    let (stream, mut orders, _) = window();
    let btc = window_bars(&stream, "crypto:BTC/USD").await;
    woken(&mut orders);
    assert_eq!(bars(&stream), ["BTC/USD:CXBITS"]);
    drop(btc);
    (stream.unsubscribe(&subject("crypto:BTC/USD"), Timeframe::OneMinute))
        .await
        .unwrap();

    let _mes = window_bars(&stream, "continuous:@MES").await;
    woken(&mut orders);
    assert_eq!(bars(&stream), ["/MES"]);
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

/// `launch`'s window under `dir`, not started.
pub(crate) fn shared(launch: &Arc<Unanswered>, dir: &std::path::Path) -> Arc<Shared> {
    let sidecar = taji_plugin::launch::Sidecar::new("window", launch.clone());
    Arc::new(Shared::new(sidecar, dir.join("robinhood-window")))
}

/// As [`shared`], its refusals its own.
pub(crate) fn shared_refusing(
    launch: &Arc<Unanswered>,
    dir: &std::path::Path,
) -> (Arc<Shared>, &'static crate::window::refusals::Refusals) {
    let refusals: &'static crate::window::refusals::Refusals = Box::leak(Box::default());
    let sidecar = taji_plugin::launch::Sidecar::new("window", launch.clone());
    let shared = Shared {
        refusals,
        ..Shared::new(sidecar, dir.join("robinhood-window"))
    };
    (Arc::new(shared), refusals)
}

/// `shared` running on a task that never steps, ready when `signed_in`, else down signed out.
pub(crate) fn signed_in(shared: &Arc<Shared>, signed_in: bool) {
    shared.start(
        |_| tokio::spawn(std::future::pending::<()>()).abort_handle(),
        || {},
        |_| {},
    );
    let health = if signed_in {
        super::super::Health::Ready
    } else {
        super::super::Health::SignedOut
    };
    shared.set(health);
}

fn trade(kind: &str, symbol: &str, time_ms: i64, price: f64, day_volume: f64) -> Value {
    json!({"dayVolume": day_volume, "price": price, "time": time_ms, "eventSymbol": symbol, "eventType": kind})
}

fn book(symbol: &str, bid: f64, ask: f64, time_ms: i64) -> Value {
    json!({"askPrice": ask, "askSize": 100.0, "askTime": time_ms, "bidPrice": bid, "bidSize": 100.0, "bidTime": time_ms, "eventSymbol": symbol, "eventType": "Quote"})
}

/// Every event `rx` holds now.
fn drained(rx: &mut broadcast::Receiver<TickEvent>) -> Vec<TickEvent> {
    std::iter::from_fn(|| rx.try_recv().ok()).collect()
}

fn printed(events: &[TickEvent]) -> Vec<(Option<i64>, Decimal)> {
    (events.iter())
        .filter_map(|event| match event {
            TickEvent::Trade(t) => Some((t.ts_event, t.price)),
            _ => None,
        })
        .collect()
}

/// A tape: `Trade` and `TradeETH` rows go out as size-less prints in order, each once; a reconnect's snapshot,
/// which resends the last print, and an older row are dropped, and the prints after it follow.
#[tokio::test]
async fn a_tape_of_trade_rows_prints_each_once_in_order_across_a_reconnect() {
    let (stream, mut orders, _) = window();
    let mut tape = (stream.hold_ticks(&subject("equity:AAPL"), DataProduct::Trades)).unwrap();
    woken(&mut orders);
    let ms = 1_800_000_000_000_i64;
    stream.deliver_ticks(vec![
        trade("Trade", "AAPL", ms, 190.0, 1_000.0),
        trade("Trade", "AAPL", ms + 250, 190.1, 1_100.0),
        trade("Trade", "MSFT", ms + 260, 400.0, 9.0),
        trade("Trade", "AAPL", ms + 500, 190.2, 1_300.0),
    ]);
    // The md socket reconnects: its snapshot resends the last print, and the extended last is older.
    stream.deliver_ticks(vec![
        trade("TradeETH", "AAPL", ms - 60_000, 189.0, 50.0),
        trade("Trade", "AAPL", ms + 500, 190.2, 1_300.0),
    ]);
    stream.deliver_ticks(vec![
        trade("Trade", "AAPL", ms + 750, 190.3, 1_350.0),
        trade("TradeETH", "AAPL", ms + 1_000, 190.4, 1_400.0),
    ]);
    let events = drained(&mut tape);
    let ns = |at: i64| Some((ms + at) * 1_000_000);
    let d = |s: &str| s.parse::<Decimal>().unwrap();
    assert_eq!(
        printed(&events),
        [
            (ns(0), d("190")),
            (ns(250), d("190.1")),
            (ns(500), d("190.2")),
            (ns(750), d("190.3")),
            (ns(1_000), d("190.4")),
        ]
    );
    for event in &events {
        let TickEvent::Trade(t) = event else {
            panic!("a trades hold takes prints alone: {event:?}");
        };
        assert_eq!((t.symbol.as_str(), t.size), ("AAPL", None));
        assert_eq!(t.class, InstrumentClass::Equity);
    }
}

/// A quote hold takes the book and the last only while the window serves the symbol; each quote carries the newest
/// print's day volume, re-sent when a print moves it.
#[tokio::test]
async fn quotes_go_out_only_while_served_with_the_day_volume() {
    let (stream, _orders, _) = window();
    let aapl = subject("equity:AAPL");
    let mut quotes = (stream.hold_ticks(&aapl, DataProduct::Quotes)).unwrap();
    let ms = 1_800_000_000_000_i64;
    stream.deliver_ticks(vec![
        book("AAPL", 190.0, 190.1, ms),
        trade("Trade", "AAPL", ms, 190.05, 1_000.0),
    ]);
    assert!(drained(&mut quotes).is_empty(), "not served");
    assert!(!stream.serves(&aapl));

    stream.serve(["AAPL".to_string()].into());
    assert!(stream.serves(&aapl));
    stream.deliver_ticks(vec![
        book("AAPL", 190.1, 190.2, ms + 100),
        trade("Trade", "AAPL", ms + 200, 190.15, 1_200.0),
    ]);
    let events = drained(&mut quotes);
    let d = |s: &str| s.parse::<Decimal>().unwrap();
    let books: Vec<_> = (events.iter())
        .filter_map(|event| match event {
            TickEvent::Quote(q) => Some((q.bid_price, q.ask_price, q.volume, q.ts_event)),
            _ => None,
        })
        .collect();
    assert_eq!(
        books,
        [
            (
                Some(d("190.1")),
                Some(d("190.2")),
                Some(d("1000")),
                Some((ms + 100) * 1_000_000)
            ),
            (
                Some(d("190.1")),
                Some(d("190.2")),
                Some(d("1200")),
                Some((ms + 100) * 1_000_000)
            ),
        ]
    );
    assert_eq!(
        printed(&events),
        [(Some((ms + 200) * 1_000_000), d("190.15"))]
    );

    stream.serve(BTreeSet::new());
    stream.deliver_ticks(vec![book("AAPL", 190.2, 190.3, ms + 300)]);
    assert!(drained(&mut quotes).is_empty(), "served no more");
}

/// A `TradeETH` row's `dayVolume` is the extended hours' alone: the quote keeps the last `Trade` row's day volume.
#[tokio::test]
async fn an_extended_print_leaves_the_quotes_day_volume_the_trade_rows() {
    let (stream, _orders, _) = window();
    let aapl = subject("equity:AAPL");
    let mut quotes = (stream.hold_ticks(&aapl, DataProduct::Quotes)).unwrap();
    stream.serve(["AAPL".to_string()].into());
    let ms = 1_800_000_000_000_i64;
    stream.deliver_ticks(vec![
        book("AAPL", 190.0, 190.1, ms),
        trade("Trade", "AAPL", ms, 190.05, 52_000_000.0),
        trade("TradeETH", "AAPL", ms + 100, 190.2, 1_900_000.0),
        book("AAPL", 190.1, 190.3, ms + 200),
    ]);
    let volumes: Vec<_> = (drained(&mut quotes).iter())
        .filter_map(|event| match event {
            TickEvent::Quote(q) => Some(q.volume),
            _ => None,
        })
        .collect();
    let day = Some(Decimal::from(52_000_000));
    assert_eq!(volumes, [None, day, day]);
}

/// What the ready tick places: each symbol held per product, its class and spelling.
#[tokio::test]
async fn held_names_each_symbol_by_product_class_and_row_spelling() {
    let (stream, _orders, _) = window();
    let _a = (stream.hold_ticks(&subject("equity:AAPL"), DataProduct::Quotes)).unwrap();
    let _s = (stream.hold_ticks(&subject("index:$SPX"), DataProduct::Trades)).unwrap();
    let _b = (stream.hold_ticks(&subject("crypto:BTC/USD"), DataProduct::Trades)).unwrap();
    assert_eq!(
        stream.held(DataProduct::Quotes),
        [(InstrumentClass::Equity, "AAPL".to_string())].into()
    );
    assert_eq!(
        stream.held(DataProduct::Trades),
        [
            (InstrumentClass::Index, "SPX".to_string()),
            (InstrumentClass::Crypto, "BTC/USD:CXBITS".to_string()),
        ]
        .into()
    );
    let refused = stream.hold_ticks(&subject("continuous:@MES"), DataProduct::Trades);
    assert!(matches!(refused, Err(BrokerageError::Unsupported(_))));
}

/// A lapse ends each trades hold and serves no quote, but keeps the quote holds: they are the poll's again.
#[tokio::test]
async fn a_lapse_ends_the_trades_holds_and_serves_no_quote() {
    let (stream, _orders, _) = window();
    let aapl = subject("equity:AAPL");
    let mut tape = (stream.hold_ticks(&aapl, DataProduct::Trades)).unwrap();
    let mut quotes = (stream.hold_ticks(&aapl, DataProduct::Quotes)).unwrap();
    stream.serve(["AAPL".to_string()].into());
    stream.lapse();
    assert!(!stream.serves(&aapl));
    assert_eq!(tape.try_recv(), Err(broadcast::error::TryRecvError::Closed));
    assert_eq!(
        quotes.try_recv(),
        Err(broadcast::error::TryRecvError::Empty)
    );
    assert_eq!(stream.held(DataProduct::Quotes).len(), 1);
}

/// A future's quote and trades holds take its dated contract's rows, which the tap keys without the exchange; its
/// quotes go out unserved, as no poll quotes it, it is no watchlist's row, and a lapse ends both holds.
#[tokio::test]
async fn a_dated_futures_quotes_and_prints_go_out_unserved_and_end_on_a_lapse() {
    let (stream, mut orders, _) = window();
    let mes = subject("future:MESH27");
    let mut quotes = (stream.hold_ticks(&mes, DataProduct::Quotes)).unwrap();
    woken(&mut orders);
    let mut tape = (stream.hold_ticks(&mes, DataProduct::Trades)).unwrap();
    let ms = 1_800_000_000_000_i64;
    stream.deliver_ticks(vec![
        book("/MESH27", 6000.0, 6000.25, ms),
        trade("Trade", "/MESH27", ms + 100, 6000.25, 10.0),
        book("/MESM27", 6050.0, 6050.25, ms),
    ]);
    let events = drained(&mut quotes);
    assert!(
        matches!(&events[0], TickEvent::Quote(q) if q.symbol == "MESH27" && q.bid_price == Some(Decimal::from(6000))),
        "{events:?}"
    );
    assert_eq!(
        events.len(),
        3,
        "the book, the print, the book with its day volume"
    );
    assert_eq!(printed(&drained(&mut tape)).len(), 1);
    assert!(stream.held(DataProduct::Quotes).is_empty());
    assert!(stream.held(DataProduct::Trades).is_empty());

    stream.lapse();
    assert_eq!(
        quotes.try_recv(),
        Err(broadcast::error::TryRecvError::Closed)
    );
    assert_eq!(tape.try_recv(), Err(broadcast::error::TryRecvError::Closed));
}

fn order(symbol: &str, source: &str, index: i64, flags: u64, side: &str, price: f64) -> Value {
    json!({"eventType": "Order", "eventSymbol": symbol, "eventFlags": flags, "index": index, "orderSide": side, "price": price, "size": 5.0, "source": source, "time": 1_800_000_000_000_i64 + index, "sequence": 0})
}

/// A snapshot of `symbol`'s book from `source`: a bid and an ask.
fn snapshot(symbol: &str, source: &str) -> Vec<Value> {
    vec![
        order(symbol, source, 1, 0x04, "BUY", 100.0),
        order(symbol, source, 2, 0x08, "SELL", 100.5),
    ]
}

/// Each frame `rx` holds now: its rows and their symbol.
fn frames(rx: &mut broadcast::Receiver<TickEvent>) -> Vec<(usize, String)> {
    (drained(rx).into_iter())
        .map(|event| match event {
            TickEvent::Batch(batch) => (
                batch.num_rows(),
                format!("{:?}", batch.column_by_name("symbol").unwrap()),
            ),
            other => panic!("a depth hold takes batches alone: {other:?}"),
        })
        .collect()
}

/// Each class's hold takes its own source's book of its own symbol, a continuous its front contract's, each row
/// named for the item; a book of no hold's symbol or source goes nowhere, and a lapse ends every hold.
#[tokio::test]
async fn each_depth_hold_takes_its_symbols_book_from_its_classs_source() {
    let (stream, mut orders, _) = window();
    let mut aapl = stream.hold_depth(&subject("equity:AAPL")).unwrap();
    woken(&mut orders);
    let mut btc = stream.hold_depth(&subject("crypto:BTC/USD")).unwrap();
    let mut mes = stream.hold_depth(&subject("continuous:@MES")).unwrap();
    let mut dated = stream.hold_depth(&subject("future:MESH27")).unwrap();
    let mut back = stream.hold_depth(&subject("future:MESM27")).unwrap();

    stream.deliver_book(&[snapshot("AAPL", "NTV"), snapshot("AAPL", "AGGREGATE")].concat());
    stream.deliver_book(&snapshot("BTC/USD:CXBITS", "AGGREGATE"));
    stream.deliver_book(&[snapshot("/MESH27", "GLBX"), snapshot("MSFT", "NTV")].concat());
    let one = |rx: &mut broadcast::Receiver<TickEvent>, symbol: &str| {
        let frames = frames(rx);
        assert!(
            matches!(&frames[..], [(2, column)] if column.matches(&format!("\"{symbol}\"")).count() == 2),
            "{symbol}: {frames:?}"
        );
    };
    one(&mut aapl, "AAPL");
    one(&mut btc, "BTC/USD");
    one(&mut mes, "@MES");
    one(&mut dated, "MESH27");
    assert!(
        frames(&mut back).is_empty(),
        "a back month's book is never sent"
    );

    stream.deliver_book(&[order("AAPL", "NTV", 1, 0x02, "BUY", 100.0)]);
    assert!(
        matches!(&frames(&mut aapl)[..], [(1, _)]),
        "the whole book, the removed order gone"
    );

    for item in [
        "index:$SPX",
        "continuous:MES2!",
        "option:AAPL261218C00100000",
    ] {
        let refused = stream.hold_depth(&subject(item)).map(drop);
        assert!(
            matches!(refused, Err(BrokerageError::Unsupported(_))),
            "{item}: {refused:?}"
        );
    }

    stream.lapse();
    assert_eq!(aapl.try_recv(), Err(broadcast::error::TryRecvError::Closed));
    assert_eq!(mes.try_recv(), Err(broadcast::error::TryRecvError::Closed));
}

/// A book is folded before its hold, as a quiet book sends no snapshot again: a later hold takes its next change.
#[tokio::test]
async fn a_depth_hold_after_the_snapshot_takes_the_next_change() {
    let (stream, _orders, _) = window();
    stream.deliver_book(&snapshot("AAPL", "NTV"));
    let mut aapl = stream.hold_depth(&subject("equity:AAPL")).unwrap();
    assert!(frames(&mut aapl).is_empty());
    stream.deliver_book(&[order("AAPL", "NTV", 3, 0, "BUY", 99.5)]);
    assert_eq!(frames(&mut aapl).len(), 1);
}

#[test]
fn series_key_is_each_hub_intervals_candle_series() {
    let keys: Vec<_> = Interval::ALL.into_iter().map(series_key).collect();
    assert_eq!(keys, ["=s", "=m", "=5m", "=30m", "=h", "=4h", "=d"]);
}

#[tokio::test]
async fn an_option_is_spelled_as_dxlink_does_and_has_no_bars_or_book() {
    let call = subject("option:SPY261224C00500000");
    assert_eq!(spell(&call).unwrap(), ".SPY261224C500");
    assert_eq!(spell_row(&call).unwrap(), ".SPY261224C500");
    let put = subject("option:SPXW261104P07690500");
    assert_eq!(spell(&put).unwrap(), ".SPXW261104P7690.5");
    assert!(spell_book(&call).is_err());
    let (stream, _orders, _) = window();
    assert!(matches!(
        stream
            .subscribe_bars(&call, Timeframe::OneMinute, None)
            .await,
        Err(BrokerageError::Unsupported(_))
    ));
}

/// The poll's option quote ids asked since the `from`th call.
fn asked_since(fake: &crate::mcp::poll::tests::Fake, from: usize) -> BTreeSet<String> {
    (crate::mcp::poll::tests::option_quote_calls(fake).into_iter())
        .skip(from)
        .flatten()
        .collect()
}

/// A tape of a live chain's 100 contracts, 70 of them in view: each in view pushes its rows and leaves the poll's
/// rotation, as does an option quote hold of one, which takes its rows; the 30 rotate. One whose `Quote` rows stop for
/// 30 s rotates again, and its hold stays open.
#[tokio::test(start_paused = true)]
async fn a_chain_in_view_pushes_and_the_rest_rotate() {
    let (poll, fake) = crate::mcp::poll::tests::poller(|_| Ok(Vec::new()), true);
    let (stream, _orders, _) = window();
    stream.rotates(&poll);
    let contracts: Vec<Subject> = (0..100)
        .map(|i| subject(&format!("option:ZZA260116C{:05}000", 100 + i)))
        .collect();
    let ids: Vec<(String, String)> = (contracts.iter().enumerate())
        .map(|(i, c)| (c.key(), format!("id-{i:03}")))
        .collect();
    let id_set = |range: std::ops::Range<usize>| -> BTreeSet<String> {
        ids[range].iter().map(|(_, id)| id.clone()).collect()
    };
    let _polled = poll.subscribe_chain(&ids);
    let mut pushed = stream.hold_chain(&contracts);
    let mut quotes = (stream.hold_ticks(&contracts[0], DataProduct::Quotes)).unwrap();
    let ms = 1_800_000_000_000_i64;
    let view = |n: usize, at: i64| -> Vec<Value> {
        (contracts[..n].iter())
            .map(|c| book(&spell(c).unwrap(), 1.0, 1.05, at))
            .collect()
    };

    stream.deliver_ticks(view(70, ms));
    assert!(stream.serves(&contracts[0]) && !stream.serves(&contracts[70]));
    tokio::time::sleep(Duration::from_millis(3_750)).await;
    assert_eq!(asked_since(&fake, 0), id_set(70..100), "the 30 out alone");
    for (i, rx) in pushed.iter_mut().enumerate() {
        let got = rx.try_recv();
        assert_eq!(matches!(got, Ok(Pushed::Quote(_))), i < 70, "{i}: {got:?}");
    }
    assert!(
        matches!(drained(&mut quotes)[..], [TickEvent::Quote(_)]),
        "an option quote hold takes its row in view"
    );

    tokio::time::sleep(Duration::from_secs(31)).await;
    let from = crate::mcp::poll::tests::option_quote_calls(&fake).len();
    stream.deliver_ticks(view(69, ms + 31_000));
    tokio::time::sleep(Duration::from_millis(3_750)).await;
    assert_eq!(asked_since(&fake, from), id_set(69..100), "the 70th again");
    assert!(
        matches!(
            pushed[69].try_recv(),
            Err(broadcast::error::TryRecvError::Empty)
        ),
        "its hold open, its rows the poll's"
    );
}

fn deep_row(symbol: &str, time_ms: i64, flags: u64, close: f64) -> Value {
    let mut row = candle(time_ms, flags, close);
    row["eventSymbol"] = format!("{symbol}{{=m,a=m}}").into();
    row
}

fn closes(bars: Option<Vec<OHLCV>>) -> Vec<(i64, Decimal)> {
    bars.unwrap().iter().map(|b| (b.time, b.close)).collect()
}

/// A series answers once its snapshot is whole, clipped to `[from, to)`, its live rows revising the forming minute
/// and opening the next, a new snapshot voiding it, and nothing keeping a series the page dropped or a lapse.
#[test]
fn a_deep_series_answers_a_range_once_its_snapshot_is_whole() {
    let (stream, _, _) = window();
    let pair = subject("crypto:BTC/USD");
    let sym = "BTC/USD:CXBITS";
    stream.load(&[
        deep_row(sym, 60_000, 0x04, 1.0),
        deep_row(sym, 120_000, 0, 2.0),
    ]);
    assert_eq!(
        stream.history(&pair, Interval::OneMinute, None, None),
        None,
        "half a snapshot"
    );

    stream.load(&[deep_row(sym, 180_000, 0x08, 3.0)]);
    let at = |n: i64, v: i64| (n, Decimal::from(v));
    assert_eq!(
        closes(stream.history(&pair, Interval::OneMinute, None, None)),
        [at(60, 1), at(120, 2), at(180, 3)]
    );
    assert_eq!(
        closes(stream.history(&pair, Interval::OneMinute, Some(120), Some(180))),
        [at(120, 2)],
        "from is in, to is out"
    );

    stream.extend(&[
        deep_row(sym, 180_000, 0, 4.0),
        deep_row(sym, 240_000, 0, 5.0),
    ]);
    stream.extend(&[deep_row("ETH/USD:CXBITS", 60_000, 0, 9.0)]);
    assert_eq!(
        closes(stream.history(&pair, Interval::OneMinute, Some(180), None)),
        [at(180, 4), at(240, 5)]
    );
    assert_eq!(
        stream.history(&subject("crypto:ETH/USD"), Interval::OneMinute, None, None),
        None
    );

    stream.load(&[deep_row(sym, 300_000, 0x04, 6.0)]);
    assert_eq!(
        stream.history(&pair, Interval::OneMinute, None, None),
        None,
        "a reload voids the series"
    );
    stream.load(&[deep_row(sym, 360_000, 0x08, 7.0)]);
    assert_eq!(
        closes(stream.history(&pair, Interval::OneMinute, None, None)),
        [at(300, 6), at(360, 7)]
    );

    stream.forget(&[(sym.to_string(), Interval::OneMinute)]);
    assert_eq!(
        stream.history(&pair, Interval::OneMinute, None, None),
        None,
        "the page dropped it"
    );
    stream.load(&[deep_row(sym, 60_000, 0x04 | 0x08, 1.0)]);
    stream.lapse();
    assert_eq!(
        stream.history(&pair, Interval::OneMinute, None, None),
        None,
        "a lapse"
    );
}

/// An answered need is kept [`HISTORY_KEPT`] only where a live 1m hold may follow, a future's or a pair's: an
/// equity's daily implied volatility read takes none, so the next equity's need finds room at once.
#[tokio::test(start_paused = true)]
async fn an_answered_need_is_kept_only_for_a_following_live_hold() {
    let (stream, _, _) = window();
    let row = |symbol: &str| {
        let mut row = candle(86_400_000, 0x04 | 0x08, 1.0);
        row["eventSymbol"] = symbol.into();
        row
    };
    stream.load(&[row("SPY{=d,a=m}"), row("BTC/USD:CXBITS{=m,a=m}")]);
    let by = Instant::now() + HISTORY_WAIT;
    for (item, symbol, interval) in [
        ("equity:SPY", "SPY", Interval::Daily),
        ("crypto:BTC/USD", "BTC/USD:CXBITS", Interval::OneMinute),
    ] {
        assert!(stream.need(symbol, interval, by, 1));
        let item = subject(item);
        let answer = stream.history_by(&item, interval, (None, None), by).await;
        assert!(answer.is_some(), "{item}");
    }
    assert!(
        stream.need("QQQ", Interval::Daily, by, 1),
        "SPY's read left no need"
    );
    tokio::time::sleep(HISTORY_WAIT).await;
    assert!(
        !stream.need("ETH/USD:CXBITS", Interval::OneMinute, by, 1),
        "BTC's need kept for its live hold"
    );
    assert!(stream.chart_holds().bars.contains("BTC/USD:CXBITS"));
}

/// The series keeps the newest [`DEEP_ROWS`] minutes.
#[test]
fn a_deep_series_keeps_the_newest_rows_only() {
    let (stream, _, _) = window();
    let pair = subject("crypto:BTC/USD");
    let sym = "BTC/USD:CXBITS";
    let rows: Vec<Value> = (0..DEEP_ROWS as i64 + 3)
        .map(|n| {
            let flags = if n == 0 { 0x04 } else { 0 };
            deep_row(sym, n * 60_000, flags, 1.0)
        })
        .collect();
    stream.load(&rows);
    stream.load(&[deep_row(sym, (DEEP_ROWS as i64 + 3) * 60_000, 0x08, 1.0)]);
    let kept = stream
        .history(&pair, Interval::OneMinute, None, None)
        .unwrap();
    assert_eq!(kept.len(), DEEP_ROWS);
    assert_eq!(kept[0].time, 4 * 60);
}

/// Each interval's deep series is its own: an hour's rows answer the hour alone, survive the 1m series' end, and never
/// reach a live 1m hold.
#[tokio::test]
async fn an_hours_deep_rows_are_their_own_series_and_never_live() {
    let (stream, _, _) = window();
    let pair = subject("crypto:BTC/USD");
    let row = |key: &str, time_ms: i64, flags: u64| {
        let mut row = candle(time_ms, flags, 1.0);
        row["eventSymbol"] = format!("BTC/USD:CXBITS{{{key},a=m}}").into();
        row
    };
    let mut live = window_bars(&stream, "crypto:BTC/USD").await;
    stream.load(&[
        row("=h", 3_600_000, 0x04 | 0x08),
        row("=m", 60_000, 0x04 | 0x08),
    ]);
    stream.extend(&[row("=h", 7_200_000, 0)]);
    stream.deliver(vec![row("=h", 7_200_000, 0)]);
    assert!(live.try_recv().is_err(), "an hour's row is history's alone");
    let times = |interval| {
        (stream.history(&pair, interval, None, None))
            .map(|bars| bars.iter().map(|b| b.time).collect::<Vec<_>>())
    };
    assert_eq!(times(Interval::Hour), Some(vec![3_600, 7_200]));
    assert_eq!(times(Interval::OneMinute), Some(vec![60]));
    assert_eq!(times(Interval::FiveMinute), None);
    stream.forget(&[("BTC/USD:CXBITS".into(), Interval::OneMinute)]);
    assert_eq!(times(Interval::OneMinute), None);
    assert_eq!(times(Interval::Hour), Some(vec![3_600, 7_200]), "kept");
}

/// An underlying's `Underlying`, `Series` and `Summary` rows, synthetic, and its `optstat` row.
pub(crate) fn statistics_rows(symbol: &str) -> Vec<Value> {
    vec![
        json!({"callVolume": 1000.0, "putVolume": 900.0, "volatility": 0.22, "time": 1_800_000_000_000_i64, "eventSymbol": symbol, "eventType": "Underlying"}),
        json!({"expiration": 20_450, "volatility": 0.27, "eventSymbol": symbol, "eventType": "Series"}),
        json!({"dayClosePrice": 101.0, "dayHighPrice": 102.0, "dayLowPrice": 99.0, "dayOpenPrice": 100.0, "prevDayClosePrice": 98.0, "prevDayVolume": 30.0, "openInterest": "NaN", "eventSymbol": symbol, "eventType": "Summary"}),
        json!({"eventSymbol": format!("{symbol}{{type=optstat}}"), "eventType": "Configuration", "attachment": {
            "iv": 0.2, "hv": 0.18, "ivPercentile": 40.0, "52wIVHigh": 0.5, "52wIVLow": 0.1,
            "52wHVHigh": 0.45, "52wHVLow": 0.12,
            "callVolume": 1000.0, "putVolume": 900.0, "putCallRatio": 0.9, "vwap": 100.5,
            "callBelowBidFrac": 0.2, "callBetweenMarketFrac": 0.5, "callOverAskFrac": 0.3,
            "putBelowBidFrac": 0.25, "putBetweenMarketFrac": 0.45, "putOverAskFrac": 0.3,
            "totalBelowBidFrac": 0.22, "totalBetweenMarketFrac": 0.48, "totalOverAskFrac": 0.3
        }}),
    ]
}

/// An underlying's live statistics: `iv`, `call_volume` and `put_volume` off `Underlying` at its time, `expiry_iv` off
/// `Series` on its expiration's UTC midnight, the day's `open`, `high` and `low` off `Summary`, the `optstat` row's
/// figures at the moment seen; a `close` (`Summary` names no final close) stays empty.
#[test]
fn an_underlyings_live_statistics_are_its_measured_words_alone() {
    const NOW: i64 = 1_800_000_001_000_000_000;
    let rows: Vec<_> = (statistics_rows("SPY").iter())
        .flat_map(|row| live_statistics(row, "SPY", NOW))
        .collect();
    let stated: Vec<_> = (rows.iter())
        .map(|r| {
            (
                r.stat.unwrap().word(),
                r.price.unwrap(),
                r.ts_event,
                r.ts_ref,
            )
        })
        .collect();
    let (at, d) = (1_800_000_000_000_000_000, |s: &str| {
        s.parse::<Decimal>().unwrap()
    });
    let expiry = Some(20_450 * 86_400 * 1_000_000_000);
    assert_eq!(
        stated,
        [
            ("iv", d("0.22"), at, None),
            ("call_volume", d("1000"), at, None),
            ("put_volume", d("900"), at, None),
            ("expiry_iv", d("0.27"), NOW, expiry),
            ("open", d("100"), NOW, None),
            ("high", d("102"), NOW, None),
            ("low", d("99"), NOW, None),
            ("iv", d("0.2"), NOW, None),
            ("hv", d("0.18"), NOW, None),
            ("iv_high_52w", d("0.5"), NOW, None),
            ("iv_low_52w", d("0.1"), NOW, None),
            ("hv_high_52w", d("0.45"), NOW, None),
            ("hv_low_52w", d("0.12"), NOW, None),
            ("iv_percentile", d("40"), NOW, None),
            ("call_volume", d("1000"), NOW, None),
            ("put_volume", d("900"), NOW, None),
            ("put_call_volume", d("0.9"), NOW, None),
            ("vwap", d("100.5"), NOW, None),
            ("call_at_bid", d("0.2"), NOW, None),
            ("call_at_mid", d("0.5"), NOW, None),
            ("call_at_ask", d("0.3"), NOW, None),
            ("put_at_bid", d("0.25"), NOW, None),
            ("put_at_mid", d("0.45"), NOW, None),
            ("put_at_ask", d("0.3"), NOW, None),
            ("option_at_bid", d("0.22"), NOW, None),
            ("option_at_mid", d("0.48"), NOW, None),
            ("option_at_ask", d("0.3"), NOW, None),
        ]
    );
    assert!(rows.iter().all(|r| r.symbol == "SPY" && r.ts_init == NOW));
    crate::source::tests::holds_but(
        InstrumentClass::Equity,
        DataProduct::Statistics,
        &rows,
        &["fee_rate"],
    );
}

/// A statistics hold takes its underlying's rows alone, each frame a batch; an index is refused, and a lapse ends it.
#[tokio::test]
async fn a_statistics_hold_takes_its_underlyings_rows_alone_until_a_lapse() {
    let (stream, _, _) = window();
    assert!(stream.hold_statistics(&subject("index:$SPX")).is_err());
    let (mut spy, first) = stream.hold_statistics(&subject("equity:SPY")).unwrap();
    assert!(first.is_none(), "nothing stated yet");
    stream.deliver_ticks(statistics_rows("QQQ"));
    assert!(drained(&mut spy).is_empty(), "another underlying's");
    stream.deliver_ticks(statistics_rows("SPY"));
    let rows: usize = (drained(&mut spy).iter())
        .map(|event| match event {
            TickEvent::Batch(batch) => batch.num_rows(),
            other => panic!("{other:?}"),
        })
        .sum();
    assert_eq!(rows, 27);
    stream.lapse();
    assert_eq!(spy.try_recv(), Err(broadcast::error::TryRecvError::Closed));
}

/// A contract's `Summary` row, synthetic: an open future's or an option's (RH7 X6, every figure stated), or a closed
/// future's (day figures NaN).
fn contract_summary(symbol: &str, open: bool) -> Value {
    let day = |price: f64| if open { json!(price) } else { json!("NaN") };
    json!({"dayOpenPrice": day(5.0), "dayHighPrice": day(5.5), "dayLowPrice": day(4.5), "dayClosePrice": day(5.2), "prevDayClosePrice": 4.9, "prevDayVolume": 1200.0, "openInterest": 3400.0, "eventSymbol": symbol, "eventType": "Summary"})
}

/// A future's or an option's `Summary` is its day's `open`, `high` and `low` and its `open_interest`, a quantity; no
/// `close` (no final-close flag) and no `settlement`. A closed future states its open interest alone; an equity's
/// `openInterest` is none of its words.
#[test]
fn a_contracts_summary_is_its_day_range_and_open_interest() {
    const NOW: i64 = 1_800_000_001_000_000_000;
    let stated = |row: &Value, key: &str| {
        (live_statistics(row, key, NOW).into_iter())
            .map(|r| (r.stat.unwrap().word(), r.price, r.quantity))
            .collect::<Vec<_>>()
    };
    let d = |s: &str| Some(s.parse::<Decimal>().unwrap());
    let open = [
        ("open", d("5"), None),
        ("high", d("5.5"), None),
        ("low", d("4.5"), None),
        ("open_interest", None, d("3400")),
    ];
    let option = live_statistics(
        &contract_summary(".SPY261224C500", true),
        "SPY261224C00500000",
        NOW,
    );
    let future = live_statistics(&contract_summary("/MESH27", true), "MESH27", NOW);
    assert_eq!(
        stated(
            &contract_summary(".SPY261224C500", true),
            "SPY261224C00500000"
        ),
        open
    );
    assert_eq!(stated(&contract_summary("/MESH27", true), "MESH27"), open);
    assert_eq!(
        stated(&contract_summary("/MESH27", false), "MESH27"),
        [("open_interest", None, d("3400"))]
    );
    let equity = stated(&contract_summary("SPY", true), "SPY");
    assert_eq!(equity, open[..3]);
    crate::source::tests::holds(InstrumentClass::Option, DataProduct::Statistics, &option);
    crate::source::tests::holds(InstrumentClass::Future, DataProduct::Statistics, &future);
}

/// A summary hold takes a dated future's rows, a continuous its front contract's, an option its contract's, each
/// frame a batch; a lapse ends them.
#[tokio::test]
async fn a_summary_hold_takes_its_contracts_rows_alone() {
    let (stream, _, _) = window();
    let (mut dated, _) = stream.hold_statistics(&subject("future:MESH27")).unwrap();
    let (mut front, _) = stream.hold_statistics(&subject("continuous:@MES")).unwrap();
    let (mut call, _) = (stream.hold_statistics(&subject("option:SPY261224C00500000"))).unwrap();
    let empty = |rx: &mut broadcast::Receiver<TickEvent>| frames(rx).is_empty();
    stream.deliver_ticks(vec![
        contract_summary("/MNQH27", true),
        contract_summary(".SPY261224P500", true),
    ]);
    assert!(empty(&mut dated) && empty(&mut front) && empty(&mut call));
    stream.deliver_ticks(vec![
        contract_summary("/MESH27", true),
        contract_summary(".SPY261224C500", true),
    ]);
    for (rx, key) in [
        (&mut dated, "\"MESH27\""),
        (&mut front, "\"@MES\""),
        (&mut call, "\"SPY261224C00500000\""),
    ] {
        let frames = frames(rx);
        assert_eq!(frames.len(), 1, "{key}: one batch a frame");
        assert_eq!(frames[0].0, 4, "{key}");
        assert_eq!(
            frames[0].1.matches(key).count(),
            4,
            "{key}: {}",
            frames[0].1
        );
    }
    stream.lapse();
    for rx in [&mut dated, &mut front, &mut call] {
        assert_eq!(rx.try_recv(), Err(broadcast::error::TryRecvError::Closed));
    }
}

/// A batch's row count and its `symbol` column as debugged.
fn batch_of(event: Option<TickEvent>) -> (usize, String) {
    match event {
        Some(TickEvent::Batch(batch)) => (
            batch.num_rows(),
            format!("{:?}", batch.column_by_name("symbol").unwrap()),
        ),
        other => panic!("{other:?}"),
    }
}

/// A hold opened after its symbol's `Summary` came is sent that row's figures first, its own alone, a continuous its
/// front contract's; a later row reaches it once, live.
#[test]
fn a_summary_before_the_hold_is_its_first_batch() {
    let (stream, _, _) = window();
    stream.deliver_ticks(vec![
        contract_summary(".SPY261224C500", true),
        contract_summary("/MESH27", false),
        contract_summary("/MNQH27", true),
    ]);
    let (mut call, first) =
        (stream.hold_statistics(&subject("option:SPY261224C00500000"))).unwrap();
    let (rows, symbols) = batch_of(first);
    assert_eq!(rows, 4);
    assert_eq!(symbols.matches("\"SPY261224C00500000\"").count(), 4);
    assert!(
        call.try_recv().is_err(),
        "the replay is the caller's, not the fan-out's"
    );
    let (_, first) = stream.hold_statistics(&subject("continuous:@MES")).unwrap();
    assert_eq!(
        batch_of(first).0,
        1,
        "a closed future's open interest alone"
    );
    stream.deliver_ticks(vec![contract_summary(".SPY261224C500", true)]);
    assert_eq!(frames(&mut call).len(), 1);
}

/// What a lapse, the page dropping a subscription, or an earlier trading day leaves is never replayed.
#[test]
fn a_new_hold_replays_nothing_stale() {
    let (stream, _, _) = window();
    stream.deliver_ticks(statistics_rows("SPY"));
    stream.lapse();
    assert!(
        stream
            .hold_statistics(&subject("equity:SPY"))
            .unwrap()
            .1
            .is_none(),
        "lapsed"
    );

    stream.up();
    stream.deliver_ticks(vec![
        contract_summary("/MESH27", true),
        contract_summary("/MNQH27", true),
    ]);
    stream.keep_stated(&["/MNQH27".to_string()].into());
    assert!(
        stream
            .hold_statistics(&subject("future:MESH27"))
            .unwrap()
            .1
            .is_none(),
        "unsubscribed"
    );
    assert!(
        stream
            .hold_statistics(&subject("future:MNQH27"))
            .unwrap()
            .1
            .is_some(),
        "subscribed"
    );

    // 2020-01-02 15:00Z, a past trading day's `Underlying`.
    stream.deliver_ticks(vec![
        json!({"volatility": 0.3, "time": 1_577_977_200_000_i64, "eventSymbol": "QQQ", "eventType": "Underlying"}),
    ]);
    assert!(
        stream
            .hold_statistics(&subject("equity:QQQ"))
            .unwrap()
            .1
            .is_none(),
        "an old day's"
    );
}

/// A `Quote` or `Trade` row on a continuous root (`/MNQ`, off `/MNQ:XCME{cfmc=category}` in `Taji futures`) routes to
/// the front contract (`/MNQH27`) that widget's gridcell names, and never to a back month (`/MNQM27`).
#[test]
fn continuous_future_row_ticks_route_to_their_widgets_front_contract() {
    let (stream, _, _) = window();
    stream.set_future_fronts([("/MNQ".to_string(), "/MNQH27".to_string())].into());
    let mut front = stream
        .hold_ticks(&subject("future:MNQH27"), DataProduct::Quotes)
        .unwrap();
    let mut back = stream
        .hold_ticks(&subject("future:MNQM27"), DataProduct::Quotes)
        .unwrap();
    stream.deliver_ticks(vec![json!({
        "askPrice": 21000.5,
        "askTime": 1_800_000_000_000_i64,
        "bidPrice": 21000.25,
        "bidTime": 1_800_000_000_000_i64,
        "eventSymbol": "/MNQ",
        "eventType": "Quote",
    })]);
    assert!(matches!(front.try_recv(), Ok(TickEvent::Quote(q)) if q.symbol == "MNQH27"));
    assert!(back.try_recv().is_err());
}

/// An `optstat` row states its twenty words, each a price; a `NaN` or absent figure is none, and the per-delta
/// volumes are no word.
#[test]
fn an_optstat_row_is_its_twenty_words_and_no_more() {
    const NOW: i64 = 1_800_000_001_000_000_000;
    let figures = [
        ("iv", "iv"),
        ("hv", "hv"),
        ("52wIVHigh", "iv_high_52w"),
        ("52wIVLow", "iv_low_52w"),
        ("52wHVHigh", "hv_high_52w"),
        ("52wHVLow", "hv_low_52w"),
        ("ivPercentile", "iv_percentile"),
        ("callVolume", "call_volume"),
        ("putVolume", "put_volume"),
        ("putCallRatio", "put_call_volume"),
        ("vwap", "vwap"),
        ("callBelowBidFrac", "call_at_bid"),
        ("callBetweenMarketFrac", "call_at_mid"),
        ("callOverAskFrac", "call_at_ask"),
        ("putBelowBidFrac", "put_at_bid"),
        ("putBetweenMarketFrac", "put_at_mid"),
        ("putOverAskFrac", "put_at_ask"),
        ("totalBelowBidFrac", "option_at_bid"),
        ("totalBetweenMarketFrac", "option_at_mid"),
        ("totalOverAskFrac", "option_at_ask"),
    ];
    let row = |attachment: Value| json!({"eventSymbol": "SPY{type=optstat}", "eventType": "Configuration", "attachment": attachment});
    let mut full = serde_json::Map::new();
    for (i, (field, _)) in figures.iter().enumerate() {
        full.insert((*field).into(), json!(i as f64 + 1.0));
    }
    full.insert("perDeltaCall".into(), json!([1.0, 2.0]));
    full.insert("perDeltaPut".into(), json!([3.0, 4.0]));
    let stated: Vec<_> = live_statistics(&row(full.clone().into()), "SPY", NOW)
        .into_iter()
        .map(|r| {
            (
                r.stat.unwrap().word(),
                r.price.unwrap(),
                r.quantity,
                r.ts_event,
            )
        })
        .collect();
    let expected: Vec<_> = (figures.iter().enumerate())
        .map(|(i, (_, word))| (*word, Decimal::from(i as i64 + 1), None, NOW))
        .collect();
    assert_eq!(stated, expected);

    full.insert("iv".into(), json!("NaN"));
    full.remove("vwap");
    let words: Vec<_> = (live_statistics(&row(full.into()), "SPY", NOW).into_iter())
        .map(|r| r.stat.unwrap().word())
        .collect();
    assert_eq!(words.len(), 18);
    assert!(!words.contains(&"iv") && !words.contains(&"vwap"));

    let deltas = row(json!({"perDeltaCall": [1.0], "perDeltaPut": [2.0]}));
    assert!(live_statistics(&deltas, "SPY", NOW).is_empty());
}

/// A snapshot the page sends before the window is ready is folded, so the first change after ready goes out whole.
#[tokio::test]
async fn a_book_snapshot_before_ready_is_folded_and_the_first_change_after_goes_out_whole() {
    let (stream, _orders, _) = window();
    stream.lapse();
    stream.feed_book(&snapshot("AAPL", "NTV"), false);
    stream.up();
    let mut aapl = stream.hold_depth(&subject("equity:AAPL")).unwrap();
    stream.feed_book(&[order("AAPL", "NTV", 3, 0, "BUY", 99.5)], true);
    assert!(
        matches!(&frames(&mut aapl)[..], [(3, _)]),
        "the snapshot's bid and ask and the new bid"
    );
}

/// A book the page no longer subscribes is forgotten.
#[test]
fn a_book_no_longer_ordered_is_forgotten() {
    let (stream, _, _) = window();
    stream.deliver_book(&[snapshot("AAPL", "NTV"), snapshot("/MESH27", "GLBX")].concat());
    stream.serve_books(["/MESH27".to_string()].into());
    let books: Vec<_> = locked(&stream.0.books).keys().cloned().collect();
    assert_eq!(books, [("/MESH27".to_string(), "GLBX".to_string())]);
}
