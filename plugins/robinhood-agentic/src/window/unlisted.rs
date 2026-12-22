//! A symbol Legend's search does not list, over the fake page on a paused clock: refused alone, whichever hold or read
//! asked it, while the window and every other hold stay up; a search that never answered, or that lists a symbol the
//! page draws no row for, is drift.

use std::sync::Arc;
use std::time::Duration;

use taji_plugin::vendor::brokerage::traits::LiveStream;
use taji_plugin::vendor::brokerage::{BarEvent, DataProduct};
use taji_plugin::vendor::types::Timeframe;
use tokio::sync::broadcast::{self, error::TryRecvError};
use tokio::time::{Instant, sleep};

use super::bodies::lists;
use super::deep_history::{asked, refusal, subject};
use super::futures_search::{answer, loads};
use super::stream::{HISTORY_WAIT, WindowStream};
use super::tests::{
    Chrome, LAYOUT, clicks, faked, keep_layout, md_open, poll, start, tajis, to_ready, window,
};
use super::{Shared, TAJI};
use crate::source::RobinhoodAgentic;

struct Rig {
    chrome: Arc<Chrome>,
    shared: Arc<Shared>,
    stream: Arc<WindowStream>,
    _dir: tempfile::TempDir,
}

/// A ready window whose three charts show `/MES`, AAPL and AAPL, their search drawing one row, QQQ's, whatever is
/// typed; the search answered when `answers`.
async fn rig(answers: bool) -> Rig {
    let chrome = Chrome::at(LAYOUT);
    *chrome.symbol.lock().unwrap() = "/MESH27".into();
    *chrome.more.lock().unwrap() = vec!["AAPL".into(), "AAPL".into()];
    *chrome.row.lock().unwrap() = Some("QQQ Example".into());
    let (shared, dir) = window(&chrome);
    faked(&shared, Some(vec![tajis(TAJI)]));
    keep_layout(&dir);
    start(&shared, &Arc::default());
    to_ready(&chrome).await;
    assert!(shared.ready(), "{:?}", shared.down());
    let shown = chrome.clone();
    tokio::spawn(async move {
        let mut n = 100;
        loop {
            poll(&shown, n).await;
            n += 1;
        }
    });
    let stream = Arc::new(WindowStream::window(shared.end()));
    shared.seat(&stream);
    md_open(&chrome);
    if answers {
        loads(&chrome, &shared);
    }
    Rig {
        chrome,
        shared,
        stream,
        _dir: dir,
    }
}

impl Rig {
    async fn bars(&self, item: &str) -> broadcast::Receiver<BarEvent> {
        let item = subject(item);
        (self.stream)
            .subscribe_bars(&item, Timeframe::OneMinute, None)
            .await
            .unwrap()
    }
}

/// A pair compared on the chart: its hold lapses, one search spent, `/MES` streams on; it is searched again after 5 min.
#[tokio::test(start_paused = true)]
async fn an_unlisted_comparison_is_refused_alone_for_5_minutes() {
    let r = rig(true).await;
    let mut mes = r.bars("continuous:@MES").await;
    sleep(Duration::from_secs(6)).await;
    let mut zzz = r.bars("crypto:ZZZ/USD").await;
    sleep(Duration::from_secs(60)).await;

    assert!(r.shared.ready(), "{:?}", r.shared.down());
    let why = |symbol: &str| r.shared.refusals.why(DataProduct::Bars, symbol);
    assert_eq!(
        why("ZZZ/USD:CXBITS").as_deref(),
        Some("Robinhood Legend does not list ZZZ/USD")
    );
    assert_eq!(why("BTC/USD:CXBITS"), None, "another pair is asked on");
    assert_eq!(zzz.try_recv().err(), Some(TryRecvError::Closed), "lapsed");
    assert_eq!(mes.try_recv().err(), Some(TryRecvError::Empty), "held on");
    assert_eq!(clicks(&r.chrome), 3, "one search, no row pressed");
    let keys = || r.chrome.of("Input.dispatchKeyEvent").len();
    let once = keys();

    sleep(Duration::from_secs(300)).await;
    assert_eq!(why("ZZZ/USD:CXBITS"), None, "free to ask again");
    let mut zzz = r.bars("crypto:ZZZ/USD").await;
    sleep(Duration::from_secs(60)).await;
    assert!(r.shared.ready(), "{:?}", r.shared.down());
    assert_eq!(zzz.try_recv().err(), Some(TryRecvError::Closed), "again");
    assert_eq!(keys(), 2 * once, "searched once more");
}

/// The trades of an unlisted underlying's option contracts end with its chain; another's are held on.
#[tokio::test(start_paused = true)]
async fn an_unlisted_underlyings_option_trades_lapse() {
    let r = rig(true).await;
    let hold = |item: &str| r.stream.hold_ticks(&subject(item), DataProduct::Trades);
    let mut zzzz = hold("option:ZZZZ261224C00500000").unwrap();
    let mut spy = hold("option:SPY261224C00500000").unwrap();
    r.shared.refusals.unlist("ZZZZ".into());
    sleep(Duration::from_secs(6)).await;
    assert_eq!(zzzz.try_recv().err(), Some(TryRecvError::Closed));
    assert_eq!(spy.try_recv().err(), Some(TryRecvError::Empty));
}

/// A history read's own chart: the read ends naming why, well before its 30 s, and the window stays ready.
#[tokio::test(start_paused = true)]
async fn an_unlisted_futures_history_read_is_refused_naming_it() {
    let r = rig(true).await;
    let _mes = r.bars("continuous:@MES").await;
    sleep(Duration::from_secs(6)).await;
    let rh = RobinhoodAgentic::with_window(r.shared.clone());
    let at = Instant::now();
    let answer = asked(&rh, "continuous:@ZN", "30m").await;
    assert_eq!(refusal(answer), "Robinhood Legend does not list /ZN");
    assert!(at.elapsed() < HISTORY_WAIT / 2, "{:?}", at.elapsed());
    sleep(Duration::from_secs(60)).await;
    assert!(r.shared.ready(), "{:?}", r.shared.down());
}

/// A future's book takes chart 1's main: it lapses, and the next hold takes that chart.
#[tokio::test(start_paused = true)]
async fn an_unlisted_futures_book_lapses_and_leaves_chart_1() {
    let r = rig(true).await;
    let mut book = r.stream.hold_depth(&subject("continuous:@ZN")).unwrap();
    sleep(Duration::from_secs(60)).await;
    assert!(r.shared.ready(), "{:?}", r.shared.down());
    assert_eq!(book.try_recv().err(), Some(TryRecvError::Closed));
    assert_eq!(
        r.shared.refusals.why(DataProduct::Depth, "/ZN").as_deref(),
        Some("Robinhood Legend does not list /ZN")
    );
    let mut mes = r.stream.hold_depth(&subject("continuous:@MES")).unwrap();
    sleep(Duration::from_secs(30)).await;
    assert_eq!(mes.try_recv().err(), Some(TryRecvError::Empty), "chart 1's");
}

/// No proof the symbol is unlisted: a search that answered nothing, or listed it with no row drawn, is drift.
#[tokio::test(start_paused = true)]
async fn a_row_missing_without_the_searchs_word_is_drift() {
    for (answers, item) in [(false, "crypto:ZZZ/USD"), (true, "crypto:BTC/USD")] {
        let r = rig(answers).await;
        let _mes = r.bars("continuous:@MES").await;
        sleep(Duration::from_secs(6)).await;
        let _held = r.bars(item).await;
        let by = Instant::now() + Duration::from_secs(60);
        let why = loop {
            if let Some(down) = r.shared.down() {
                break down.reason;
            }
            assert!(Instant::now() < by, "{item}: still ready");
            sleep(Duration::from_millis(100)).await;
        };
        assert!(why.contains("did not compare"), "{item}: {why}");
    }
}

#[test]
fn a_search_body_lists_a_future_a_pair_and_an_equity_by_their_own_names() {
    let all = answer("");
    for (symbol, listed) in [
        ("/MES", true),
        ("/ZN", false),
        ("BTC/USD:CXBITS", true),
        ("MES/USD:CXBITS", false),
        ("MES", true),
        ("BTC", false),
        ("SPX", false),
    ] {
        assert_eq!(lists(&all, symbol), Some(listed), "{symbol}");
    }
    assert_eq!(lists(&answer("zn"), "/ZN"), Some(false), "groups, no item");
    for other in [
        "",
        "{}",
        r#"{"results": []}"#,
        r#"{"results": [{"content": {}}]}"#,
        r#"{"results": [{"content": {"content_type": "instruments", "data": []}}]}"#,
        r#"{"results": [{"content": {"content_type": "futures_products", "data": [{"item": {"ticker": "/ZN"}}]}}]}"#,
    ] {
        assert_eq!(lists(other, "/ZN"), None, "{other}");
    }
}
