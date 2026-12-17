//! The source's facts, seat and switch over a faked window: no Chrome, no hub.

use std::sync::atomic::Ordering;
use std::time::Duration;

use serde_json::json;
use taji_plugin::vendor::brokerage::read::Filled;

use super::*;

fn web(launch: &Arc<crate::tests::Unanswered>, dir: &std::path::Path) -> RobinhoodWeb {
    RobinhoodWeb::new(crate::tests::shared(launch, dir))
}

/// Off until switched on, keyless, and live 1m bars alone, of the three classes the window charts.
#[test]
fn the_source_is_opt_in_and_reads_live_bars_alone() {
    let launch = Arc::new(crate::tests::Unanswered::default());
    let dir = tempfile::tempdir().unwrap();
    let facts = web(&launch, dir.path()).facts();
    assert!(facts.opt_in);
    assert_eq!(facts.seat, taji_plugin::vendor::Seat::Keyless);
    assert!(
        (facts.reads.iter())
            .all(|&(_, product, span)| (product, span) == (DataProduct::Bars, Span::Live)),
        "{:?}",
        facts.reads
    );
    let classes: Vec<InstrumentClass> = facts.reads.iter().map(|&(class, ..)| class).collect();
    assert_eq!(classes, CLASSES);
    let cap = facts
        .bars_cap
        .expect("a bars row, so data/coverage lists it");
    assert_eq!(
        (cap.classes, cap.intervals),
        (CLASSES, &[Interval::OneMinute][..])
    );
    assert_eq!(facts.capacity, [(DataProduct::Bars, 1)]);
}

/// A candle's bar per class, off the web app's rows (the 2026-11-04 HAR's shape, figures made up), fills what
/// [`FACTS`] declares.
#[test]
fn each_class_candle_fills_what_facts_declares() {
    let candle = |symbol: &str| json!({"close": 1.5, "eventFlags": 0, "eventSymbol": symbol, "eventType": "Candle", "eventTime": 0, "high": 2.0, "impVolatility": "NaN", "low": 1.0, "open": 1.2, "openInterest": "NaN", "time": 1_793_826_000_000_i64, "volume": 100.0, "vwap": 1.4, "sequence": 0, "count": 3});
    for (class, symbol) in [
        (InstrumentClass::Equity, "AAPL{=m,tho=false,a=m}"),
        (InstrumentClass::Crypto, "BTC/USD:CXBITS{=m,a=m}"),
        (
            InstrumentClass::Future,
            "/MNQ:XCME{=m,tho=false,a=m,cfmc=category}",
        ),
    ] {
        let bar = crate::dxlink::candle(&candle(symbol)).and_then(|(_, bar)| bar);
        plugin::assert_fills(
            &FACTS,
            class,
            DataProduct::Bars,
            bar.iter().flat_map(Filled::filled),
        );
    }
}

/// A seat on no login is a window stream, live and kept, and starts nothing; the switch on starts the window once,
/// down with its Reopen until ready; off, it is not down. No hub: facts are admitted once per id per process.
#[tokio::test]
async fn a_seat_starts_nothing_and_the_window_runs_while_switched_on() {
    let launch = Arc::new(crate::tests::Unanswered::default());
    let dir = tempfile::tempdir().unwrap();
    let web = web(&launch, dir.path());
    assert_eq!(web.down(), None);
    assert!(web.reopens());

    let cx = Cx::new(FACTS.id, taji_plugin::Post::new(|_| {}));
    for _ in 0..2 {
        let seated = web.seat(&cx).expect("a seat on no login");
        assert!(seated.history.is_none() && seated.live.is_some() && seated.kept);
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        launch.starts.load(Ordering::SeqCst),
        0,
        "a seat starts nothing"
    );

    web.switch(&cx, true);
    web.switch(&cx, true);
    let starting = Some("Robinhood's window is starting");
    assert_eq!(web.down().map(|down| down.reason).as_deref(), starting);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(launch.starts.load(Ordering::SeqCst), 1, "one window");
    assert_eq!(web.down().map(|down| down.reason).as_deref(), starting);
    web.switch(&cx, false);
    assert_eq!(web.down(), None);
}

/// A reopen lets the window's sidecar start again.
#[test]
fn a_reopen_lets_the_sidecar_start_again() {
    let launch = Arc::new(crate::tests::Unanswered::default());
    let dir = tempfile::tempdir().unwrap();
    let web = web(&launch, dir.path());
    assert_eq!(launch.anew.load(Ordering::SeqCst), 0);
    web.reopen();
    assert_eq!(
        launch.anew.load(Ordering::SeqCst),
        1,
        "an off sidecar may start again"
    );
}
