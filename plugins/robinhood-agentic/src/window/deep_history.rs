//! A history ask at another interval than 1m, over the fake page and the fake Legend MCP on a paused clock,
//! entered as the hub asks it: the client `Source::history` hands it, `get_bars_session_raw` then `get_bars_session`.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::data_request::Interval;
use taji_plugin::vendor::brokerage::traits::LiveStream;
use taji_plugin::vendor::brokerage::{BarEvent, DataProduct, EquitySession, Get, Subject};
use taji_plugin::vendor::types::{Adjustment, OHLCV, Timeframe};
use taji_plugin::vendor::{Source, VendorError};
use tokio::sync::broadcast;
use tokio::time::{Instant, sleep};

use super::refusals;
use super::stream::{HISTORY_KEPT, HISTORY_WAIT, WindowStream, locked};
use super::tests::{
    Chrome, LAYOUT, Legend, clicks, faked, keep_layout, md_add, md_open, md_row, poll, start,
    tajis, to_ready, window,
};
use super::{READY_TICK, Shared, TAJI};
use crate::source::RobinhoodAgentic;
use crate::source::tests::bars_client;

const MES: &str = "continuous:@MES";
const MES_H: &str = "/MES:XCME{=h,tho=false,a=m,cfmc=category}";
const MES_M: &str = "/MES:XCME{=m,tho=false,a=m,cfmc=category}";
pub(super) const BEGIN: u64 = 0x04;
pub(super) const END: u64 = 0x08;
pub(super) const HOUR_MS: i64 = 3_600_000;

/// A ready window whose chart shows `/MES` (its button the front contract), its seated stream, a Robinhood on it, the
/// md socket open, and its Legend MCP faked.
pub(super) struct Rig {
    pub(super) chrome: Arc<Chrome>,
    pub(super) shared: Arc<Shared>,
    pub(super) legend: &'static Legend,
    pub(super) stream: Arc<WindowStream>,
    pub(super) rh: RobinhoodAgentic,
    _dir: tempfile::TempDir,
}

async fn rig() -> Rig {
    rig_on("/MESH27").await
}

/// [`rig`] with the chart's symbol button showing `shown`.
pub(super) async fn rig_on(shown: &str) -> Rig {
    rig_showing(shown, &[]).await
}

/// [`rig_on`] with each chart named in `intervals` shown on its interval as the window starts.
async fn rig_showing(shown: &str, intervals: &[(&str, Interval)]) -> Rig {
    let chrome = Chrome::at(LAYOUT);
    *chrome.symbol.lock().unwrap() = shown.into();
    let (shared, dir) = window(&chrome);
    let legend = faked(&shared, Some(vec![tajis(TAJI)]));
    for (chart, interval) in intervals {
        legend
            .shown
            .lock()
            .unwrap()
            .insert((*chart).to_string(), *interval);
    }
    keep_layout(&dir);
    start(&shared, &Arc::default());
    to_ready(&chrome).await;
    assert!(shared.ready(), "{:?}", shared.down());
    let stream = Arc::new(WindowStream::window(shared.end()));
    shared.seat(&stream);
    md_open(&chrome);
    let rh = RobinhoodAgentic::with_window(shared.clone());
    Rig {
        chrome,
        shared,
        legend,
        stream,
        rh,
        _dir: dir,
    }
}

type Answer = Result<Vec<OHLCV>, VendorError>;

/// `item`'s bars history at the hub interval `tf` asked of `rh` as the hub asks it, the refusal as the hub reads it.
pub(super) async fn asked(rh: &RobinhoodAgentic, item: &str, tf: &str) -> Answer {
    let (bars, _host) = bars_client(rh);
    let (item, tf) = (subject(item), Interval::from_wire(tf).unwrap().timeframe());
    let (adjustment, session) = (Adjustment::SplitSpinoff, EquitySession::H24);
    let raw = bars.get_bars_session_raw(&item, tf, 0, i64::MAX, adjustment, session);
    assert!(
        raw.is_none(),
        "no tool's frame: the hub asks get_bars_session"
    );
    (bars.get_bars_session(&item, tf, 0, i64::MAX, adjustment, session))
        .await
        .map_err(|e| Source::error(rh, &item, e))
}

pub(super) fn subject(text: &str) -> Subject {
    text.parse().unwrap()
}

pub(super) fn reloads(chrome: &Chrome) -> usize {
    chrome.of("Page.reload").len()
}

/// Until the page has reloaded `n` times.
pub(super) async fn until_reloads(chrome: &Chrome, n: usize) {
    let by = Instant::now() + Duration::from_secs(60);
    while reloads(chrome) < n {
        assert!(Instant::now() < by, "no reload {n}");
        sleep(Duration::from_millis(100)).await;
    }
}

/// The reloaded page subscribing `symbol`'s deep series, its snapshot rows at each of `hours` then ended.
pub(super) fn serve(chrome: &Chrome, symbol: &str, hours: &[i64]) {
    md_add(chrome, symbol);
    for (n, hour) in hours.iter().enumerate() {
        let begin = if n == 0 { BEGIN } else { 0 };
        let end = if n + 1 == hours.len() { END } else { 0 };
        md_row(chrome, symbol, hour * HOUR_MS, begin | end);
    }
}

/// The bar times an answer holds.
pub(super) fn times(answer: Answer) -> Vec<i64> {
    answer.expect("answered").iter().map(|b| b.time).collect()
}

pub(super) fn refusal(answer: Answer) -> String {
    match answer {
        Err(VendorError::NoSource(why)) => why,
        other => panic!("{other:?}"),
    }
}

/// The intervals chart 1 was set to.
pub(super) fn intervals(legend: &Legend) -> Vec<Interval> {
    (legend.set.lock().unwrap().iter())
        .filter(|(chart, _)| chart == "chart-1")
        .map(|(_, interval)| *interval)
        .collect()
}

pub(super) async fn live(stream: &WindowStream, item: &str) -> broadcast::Receiver<BarEvent> {
    (stream.subscribe_bars(&subject(item), Timeframe::OneMinute, None))
        .await
        .unwrap()
}

/// Each life reads its charts' intervals back rather than assume 1m: a chart an earlier life left on the hour is set
/// to 1m, reloaded once and confirmed when a live 1m hold rides it, and nothing is written at ready.
#[tokio::test(start_paused = true)]
async fn a_chart_left_on_the_hour_is_read_back_and_set_to_1m_for_a_live_hold() {
    let r = rig_showing("/MESH27", &[("chart-1", Interval::Hour)]).await;
    assert_eq!(
        *r.legend.set.lock().unwrap(),
        [],
        "nothing written at ready"
    );
    let _mes = live(&r.stream, MES).await;
    until_reloads(&r.chrome, 2).await;
    md_add(&r.chrome, MES_M);
    sleep(Duration::from_secs(15)).await;
    assert_eq!(intervals(r.legend), [Interval::OneMinute]);
    assert_eq!(reloads(&r.chrome), 2, "the flow's, then 1m's");
    assert_eq!(clicks(&r.chrome), 0);
    assert!(r.shared.ready(), "{:?}", r.shared.down());
}

/// A free chart: the hour set through the MCP, one reload, read back, then answered from the hour's rows; no click,
/// since the chart already showed `/MES`.
#[tokio::test(start_paused = true)]
async fn a_free_chart_is_set_to_the_hour_reloaded_once_and_answered_from_its_rows() {
    let r = rig().await;
    let (answer, ()) = tokio::join!(asked(&r.rh, MES, "1h"), async {
        until_reloads(&r.chrome, 2).await;
        serve(&r.chrome, MES_H, &[1, 2, 3]);
    });
    assert_eq!(times(answer), [3_600, 7_200, 10_800]);
    assert_eq!(
        intervals(r.legend),
        [Interval::Hour],
        "none at ready, then the hour"
    );
    assert_eq!(reloads(&r.chrome), 2, "the flow's, then the hour's");
    assert_eq!(clicks(&r.chrome), 0);
    assert!(r.shared.ready(), "{:?}", r.shared.down());
    assert_eq!(
        times(asked(&r.rh, MES, "1h").await),
        [3_600, 7_200, 10_800],
        "carried: no second write or reload"
    );
    assert_eq!(reloads(&r.chrome), 2);
}

/// An answered read at the hour holds its symbol no more, its chart alone kept a minute for the live hold that follows
/// to ride another.
#[tokio::test(start_paused = true)]
async fn an_answered_hour_keeps_its_chart_a_minute_and_not_its_symbol() {
    let r = rig().await;
    let (_, ()) = tokio::join!(asked(&r.rh, MES, "1h"), async {
        until_reloads(&r.chrome, 2).await;
        assert!(r.stream.chart_holds().reads.contains("/MES"));
        serve(&r.chrome, MES_H, &[1]);
    });
    let holds = r.stream.chart_holds();
    assert!(holds.reads.is_empty() && holds.kept, "{holds:?}");
    sleep(HISTORY_KEPT).await;
    assert!(!r.stream.chart_holds().kept);
}

/// A reload leaves the page before it in Chrome's memory until a collection, so each page load gets one, once ready.
#[tokio::test(start_paused = true)]
async fn each_page_load_is_followed_by_one_collection() {
    let r = rig().await;
    let collected = || r.chrome.of("HeapProfiler.collectGarbage");
    sleep(4 * READY_TICK).await;
    assert_eq!(collected(), [(json!({}), json!("S1"))], "the flow's reload");
    let (_, ()) = tokio::join!(asked(&r.rh, MES, "1h"), async {
        until_reloads(&r.chrome, 2).await;
        serve(&r.chrome, MES_H, &[1]);
    });
    sleep(4 * READY_TICK).await;
    assert_eq!(collected().len(), 2, "the hour's reload");
    assert!(r.shared.ready(), "{:?}", r.shared.down());
}

/// No accessibility tree is left in the page between ticks, a steer's reads included.
#[tokio::test(start_paused = true)]
async fn each_tick_leaves_no_accessibility_tree() {
    let r = rig().await;
    let (_, ()) = tokio::join!(asked(&r.rh, MES, "1h"), async {
        until_reloads(&r.chrome, 2).await;
        serve(&r.chrome, MES_H, &[1]);
    });
    sleep(4 * READY_TICK).await;
    assert!(!r.chrome.keeps_tree());
    let released = r.chrome.of("Accessibility.disable").len();
    sleep(4 * READY_TICK).await;
    assert!(r.chrome.of("Accessibility.disable").len() >= released + 3);
}

/// Each interval reload spends one steer: counted, and at the minute's cap none is made and the ask is refused at
/// its 30 s bound naming the cap.
#[tokio::test(start_paused = true)]
async fn reloads_are_counted_against_the_steer_cap() {
    let r = rig().await;
    let spent = || locked(&r.shared.budget).spent();
    assert_eq!(spent(), 0);
    let (_, ()) = tokio::join!(asked(&r.rh, MES, "1h"), async {
        until_reloads(&r.chrome, 2).await;
        serve(&r.chrome, MES_H, &[1]);
    });
    assert_eq!(spent(), 1, "the hour's reload");

    let now = Instant::now();
    for _ in 0..19 {
        locked(&r.shared.budget).spend(now).unwrap();
    }
    let at = Instant::now();
    let refused = refusal(asked(&r.rh, MES, "30m").await);
    assert_eq!(at.elapsed(), HISTORY_WAIT);
    assert!(
        refused.starts_with("Robinhood Legend switched symbols 20 times in a minute, Taji's cap"),
        "{refused}"
    );
    assert_eq!(reloads(&r.chrome), 2, "none at the cap");
    assert_eq!(*intervals(r.legend).last().unwrap(), Interval::Hour);
}

/// What the hub's bars client saw at each history ask: its interval, whether a live hold rode the chart then, and
/// whether the window would have taken the read at that interval.
struct Ordered {
    stream: Arc<WindowStream>,
    seen: std::sync::Mutex<Vec<(Interval, bool, bool)>>,
}

impl taji_plugin::vendor::brokerage::traits::HistoricalData for Ordered {
    fn get_bars(
        &self,
        _: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<
                        Vec<taji_plugin::vendor::types::OHLCV>,
                        taji_plugin::vendor::brokerage::BrokerageError,
                    >,
                > + Send
                + '_,
        >,
    > {
        let interval = (Interval::ALL.into_iter())
            .find(|i| i.timeframe() == timeframe)
            .unwrap();
        let live = self.stream.chart_holds().bars.contains("/MES");
        let admitted = self.stream.read(interval).is_ok();
        self.seen.lock().unwrap().push((interval, live, admitted));
        let step = timeframe.seconds();
        let bar = move |n: i64| {
            let row = serde_json::json!({"eventType": "Candle", "eventSymbol": MES_H, "eventFlags": 0,
                "time": (start + n * step) * 1_000, "open": 1.0, "high": 1.0, "low": 1.0, "close": 1.0, "volume": 1.0});
            super::dxlink::candle(&row)
                .and_then(|(_, bar)| bar)
                .unwrap()
        };
        Box::pin(async move { Ok((0..(end - start) / step).map(bar).collect()) })
    }
}

/// A 1h `/MES` pane through the hub (`Hub::series`) asks its history before it opens its own live 1m hold: at each
/// ask no live hold rides the chart, so the window would read it at its interval (the hub tiers a future's hour from
/// native 5m); the live hold that follows then rides the page's one chart at 1m, and a re-ask is passed over. The
/// hub's bars read is its client's, recorded here.
#[tokio::test(start_paused = true)]
async fn deep_history_same_symbol() {
    use taji_trading::hub::series::{SeriesAsk, SeriesEvent};

    let chrome = Chrome::at(LAYOUT);
    let (poller, _fake) = crate::mcp::poll::tests::poller(|_| Ok(Vec::new()), true);
    let (source, hub, _dir) = crate::source::live::tests::ready(&chrome, poller).await;
    *chrome.symbol.lock().unwrap() = "/MESH27".into();
    let shared = source.window.clone().unwrap();
    let stream = shared.stream().unwrap();
    let ordered = Arc::new(Ordered {
        stream: stream.clone(),
        seen: std::sync::Mutex::default(),
    });
    hub.seat(crate::provider(), ordered.clone());
    // A Wednesday, 15:00Z: CME's futures trade.
    let now = 1_797_433_200;
    hub.clock_at(now);
    let pane = SeriesAsk {
        symbol: subject(MES),
        timeframe: Timeframe::OneHour,
        adjustment: None,
        session: taji_plugin::vendor::brokerage::EquitySession::Regular,
        from: now - 3 * 3_600,
    };
    let mut series = hub.series(&pane, &taji_plugin::vendor::brokerage::Policy::default());
    let event = series.recv().await;
    assert!(matches!(event, SeriesEvent::History { .. }), "{event:?}");
    let seen = ordered.seen.lock().unwrap().clone();
    assert!(!seen.is_empty(), "the history was asked");
    assert!(
        (seen.iter()).all(
            |&(interval, live, admitted)| interval != Interval::OneMinute && !live && admitted
        ),
        "before the live hold, at another interval than 1m, each taken ({seen:?})"
    );

    let by = Instant::now() + Duration::from_secs(10);
    while !stream.chart_holds().bars.contains("/MES") {
        assert!(Instant::now() < by, "the live 1m hold opened after");
        sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(
        series.feed().map(taji_trading::hub::Feed::provider),
        Some(crate::provider()),
        "on the window"
    );
    assert_eq!(stream.reading(), None);
    sleep(Duration::from_secs(6)).await;
    assert_eq!(
        stream.read(Interval::Hour).err().as_deref(),
        Some(refusals::LIVE_HELD),
        "a re-ask of the hour is passed over now"
    );
}

/// A read-back that misses is drift: `get_legend_charts` still listing 1m, or the page subscribing no `Candle` at
/// the hour within 10 s. The ask is refused with the drift's words, and the write is never tried again.
#[tokio::test(start_paused = true)]
async fn a_read_back_miss_is_drift_never_a_retry() {
    let r = rig().await;
    r.legend
        .stale
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let at = Instant::now();
    let (answer, ()) = tokio::join!(asked(&r.rh, MES, "1h"), async {
        until_reloads(&r.chrome, 2).await;
        md_add(&r.chrome, MES_H);
    });
    assert_eq!(
        refusal(answer),
        "Robinhood Legend changed: Taji's chart 1 did not follow 1h: Legend lists it on 1m"
    );
    assert!(at.elapsed() < HISTORY_WAIT, "at the drift, not the bound");
    sleep(Duration::from_secs(120)).await;
    let hours = (intervals(r.legend).into_iter())
        .filter(|i| *i == Interval::Hour)
        .count();
    assert_eq!(hours, 1, "written once");

    let r = rig().await;
    let refused = refusal(asked(&r.rh, MES, "4h").await);
    assert_eq!(
        refused,
        "Robinhood Legend changed: Taji's chart 1 did not follow 4h: the page loaded no /MES at 4h",
        "no Candle at 4h subscribed"
    );
}

/// A series the page subscribes but never loads is refused at the 30 s bound, naming the interval and the bound.
#[tokio::test(start_paused = true)]
async fn an_hour_never_loaded_is_refused_at_30_s() {
    let r = rig().await;
    let at = Instant::now();
    let (answer, ()) = tokio::join!(asked(&r.rh, MES, "1h"), async {
        until_reloads(&r.chrome, 2).await;
        md_add(&r.chrome, MES_H);
    });
    assert_eq!(
        refusal(answer),
        "Robinhood Legend's chart did not load /MES's 1h history in 30 s"
    );
    assert_eq!(at.elapsed(), HISTORY_WAIT);
    assert!(r.shared.ready(), "{:?}", r.shared.down());
}

/// While the hour is read, a read at another interval than 1m is passed over; one at the same interval joins it.
/// Once answered, the chart stays on the hour, until a live 1m hold needs it, which sets it to 1m the same way.
#[tokio::test(start_paused = true)]
async fn mid_read_reads_are_passed_over_and_the_hour_stays_until_a_1m_hold_needs_the_chart() {
    let r = rig().await;
    let reading = refusals::reading(Interval::Hour);
    let (answer, btc, ()) = tokio::join!(
        asked(&r.rh, MES, "1h"),
        asked(&r.rh, "crypto:BTC/USD", "1h"),
        async {
            sleep(Duration::from_millis(10)).await;
            assert_eq!(
                r.stream.read(Interval::HalfHour).err(),
                Some(reading.clone()),
                "a read at 30m"
            );
            let quotes = Get::new(DataProduct::Quotes, vec![subject("future:MESH27")], 0);
            assert_eq!(
                r.shared.refusals.refuses(DataProduct::Quotes, &quotes),
                None
            );
            until_reloads(&r.chrome, 2).await;
            serve(&r.chrome, MES_H, &[1, 2]);
            md_add(&r.chrome, "BTC/USD:CXBITS{=h,a=m}");
            md_row(&r.chrome, "BTC/USD:CXBITS{=h,a=m}", HOUR_MS, BEGIN | END);
        }
    );
    assert_eq!(times(answer), [3_600, 7_200]);
    assert_eq!(times(btc), [3_600], "joined the hour");
    assert_eq!(r.stream.reading(), None);

    sleep(Duration::from_secs(120)).await;
    assert_eq!(intervals(r.legend), [Interval::Hour]);
    assert_eq!(reloads(&r.chrome), 2, "no restore to 1m");

    let mut live = live(&r.stream, "continuous:@MES").await;
    until_reloads(&r.chrome, 3).await;
    md_add(&r.chrome, MES_M);
    poll(&r.chrome, 5).await;
    assert_eq!(intervals(r.legend), [Interval::Hour, Interval::OneMinute]);
    assert!(r.shared.ready(), "{:?}", r.shared.down());
    md_row(&r.chrome, MES_M, 3 * HOUR_MS, BEGIN | END);
    md_row(&r.chrome, MES_M, 4 * HOUR_MS, 0);
    sleep(Duration::from_millis(100)).await;
    assert!(
        matches!(live.try_recv(), Ok(BarEvent::Live(_))),
        "the live hold streams at 1m"
    );
}

/// Each hub interval is written as Legend's `{amount, unit}` and read back off `get_legend_charts` under
/// Taji's chart alone; an interval no hub one is, or a chart not listed, reads as none.
#[test]
fn each_interval_is_written_and_read_back_as_legends_amount_and_unit() {
    use serde_json::json;

    use super::{legend_interval, listed_interval};

    let frame = |interval: Value| {
        let charts = json!([{"chart_id": "chart-2", "interval": {"amount": 1, "unit": "day"}},
            {"chart_id": "chart-1", "interval": interval}]);
        json!({"result": {"structuredContent": {"data": {"charts": charts}}}})
    };
    let written: Vec<(u32, String)> = (Interval::ALL.into_iter())
        .map(|i| {
            let set = legend_interval(i);
            (set.amount, set.unit)
        })
        .collect();
    let units = [
        (1, "second"),
        (1, "minute"),
        (5, "minute"),
        (30, "minute"),
        (1, "hour"),
        (4, "hour"),
        (1, "day"),
    ];
    assert_eq!(written, units.map(|(n, u)| (n, u.to_string())));
    for (interval, (amount, unit)) in Interval::ALL.into_iter().zip(units) {
        let listed = frame(json!({"amount": amount, "unit": unit}));
        assert_eq!(
            listed_interval(&listed, "chart-1").ok(),
            Some(Some(interval))
        );
    }
    let two = frame(json!({"amount": 2, "unit": "minute"}));
    assert_eq!(listed_interval(&two, "chart-1").ok(), Some(None));
    assert_eq!(
        listed_interval(&two, "chart-3").ok(),
        Some(None),
        "not listed"
    );
    let none = json!({"result": {"structuredContent": {"data": {"layouts": []}}}});
    assert!(listed_interval(&none, "chart-1").is_err());
}

/// The page's `Candle` subscription read back is the symbol's at the interval: a future's exchange dropped, another
/// interval or symbol not it.
#[test]
fn a_candle_subscription_is_read_back_by_symbol_and_interval() {
    use super::candle_of;

    assert!(candle_of(MES_H, "/MES", Interval::Hour));
    assert!(!candle_of(MES_H, "/MES", Interval::OneMinute));
    assert!(!candle_of(MES_H, "/MNQ", Interval::Hour));
    assert!(candle_of(
        "/MES:XCME{=d,a=m,cfmc=category}",
        "/MES",
        Interval::Daily
    ));
    assert!(candle_of(
        "BTC/USD:CXBITS{=4h,a=m}",
        "BTC/USD:CXBITS",
        Interval::FourHour
    ));
}
