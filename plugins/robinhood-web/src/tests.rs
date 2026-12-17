//! The window stream and the window's side of it, faked: no Chrome, no network, no venue.

use std::time::Duration;

use rust_decimal::Decimal;
use serde_json::json;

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

/// The manifest and the plugin page both say the route is unofficial, in words that say so plainly.
#[test]
fn the_manifest_and_the_page_say_it_is_unofficial() {
    for (name, text) in [
        ("taji-plugin.toml", include_str!("../taji-plugin.toml")),
        ("README.md", include_str!("../README.md")),
    ] {
        assert!(
            text.contains("not officially supported by Robinhood"),
            "{name} does not say it is unofficial"
        );
    }
}

/// A window stream and the window's side of it: its wakes and its `down`.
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
    assert_eq!(stream.wanted_bars().as_deref(), Some("AAPL"));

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
    assert_eq!(stream.wanted_bars(), None);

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

#[tokio::test]
async fn a_window_stream_holds_one_symbol() {
    let (stream, mut orders, _) = window();
    let _aapl = window_bars(&stream, "equity:AAPL").await;
    woken(&mut orders);
    let _again = window_bars(&stream, "equity:AAPL").await;
    assert!(orders.try_recv().is_err(), "a held symbol wakes nothing");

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
    woken(&mut orders);
    drop(aapl);

    let _msft = window_bars(&stream, "equity:MSFT").await;
    woken(&mut orders);
    assert_eq!(stream.wanted_bars().as_deref(), Some("MSFT"));
}

#[tokio::test]
async fn a_sweep_lets_go_of_a_symbol_no_consumer_holds() {
    let (stream, _orders, _) = window();
    let aapl = window_bars(&stream, "equity:AAPL").await;
    stream.sweep();
    assert_eq!(stream.wanted_bars().as_deref(), Some("AAPL"));
    drop(aapl);
    stream.sweep();
    assert_eq!(stream.wanted_bars(), None);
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
    assert_eq!(stream.wanted_bars().as_deref(), Some("BTC/USD:CXBITS"));
    drop(btc);
    (stream.unsubscribe(&subject("crypto:BTC/USD"), Timeframe::OneMinute))
        .await
        .unwrap();

    let _mes = window_bars(&stream, "continuous:@MES").await;
    woken(&mut orders);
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

/// `launch`'s window under `dir`, not started.
pub(crate) fn shared(launch: &Arc<Unanswered>, dir: &std::path::Path) -> Arc<window::Shared> {
    let sidecar = taji_plugin::launch::Sidecar::new("window", launch.clone());
    Arc::new(window::Shared::new(sidecar, dir.join("robinhood-window")))
}
