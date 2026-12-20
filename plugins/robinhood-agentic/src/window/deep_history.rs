//! RH7 T2: a history ask at another interval than 1m, over the fake page and the fake Legend MCP on a paused clock.

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use taji_plugin::Cx;
use taji_plugin::vendor::brokerage::data_request::Interval;
use taji_plugin::vendor::brokerage::traits::{LiveStream, Raw};
use taji_plugin::vendor::brokerage::{BarEvent, DataProduct, Get, InstrumentClass, Subject};
use taji_plugin::vendor::types::Timeframe;
use taji_plugin::vendor::{Unit, VendorError};
use tokio::sync::broadcast;
use tokio::time::{Instant, sleep};

use super::refusals::{self, LIVE_HELD};
use super::stream::{INTERVAL_WAIT, WindowStream, locked};
use super::tests::{
    Chrome, LAYOUT, Legend, clicks, faked, keep_layout, md_add, md_open, md_row, poll, start,
    tajis, to_ready, window,
};
use super::{Shared, TAJI};
use crate::source::{FACTS, RobinhoodAgentic, raw_read};

const MES_H: &str = "/MES:XCME{=h,tho=false,a=m,cfmc=category}";
const MES_M: &str = "/MES:XCME{=m,tho=false,a=m,cfmc=category}";
const BTC_M: &str = "BTC/USD:CXBITS{=m,a=m}";
const BEGIN: u64 = 0x04;
const END: u64 = 0x08;
const HOUR_MS: i64 = 3_600_000;

/// A ready window whose chart shows `/MES` (its button the front contract), its seated stream, a Robinhood on it, the
/// md socket open, and its Legend MCP faked.
struct Rig {
    chrome: Arc<Chrome>,
    shared: Arc<Shared>,
    legend: &'static Legend,
    stream: Arc<WindowStream>,
    rh: RobinhoodAgentic,
    _dir: tempfile::TempDir,
}

async fn rig() -> Rig {
    let chrome = Chrome::at(LAYOUT);
    *chrome.symbol.lock().unwrap() = "/MESH27".into();
    let (shared, dir) = window(&chrome);
    let legend = faked(&shared, Some(vec![tajis(TAJI)]));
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

type Answer = Option<Result<Raw, VendorError>>;

/// `unit` asked of `rh`.
async fn asked(rh: &RobinhoodAgentic, unit: Unit) -> Answer {
    let cx = Cx::new(FACTS.id, taji_plugin::Post::new(|_| {}));
    raw_read(rh, &cx, &unit).await
}

fn subject(text: &str) -> Subject {
    text.parse().unwrap()
}

/// `item`'s bars history at `tf`.
fn ask(class: InstrumentClass, item: &str, tf: &str) -> Unit {
    Unit {
        product: DataProduct::Bars,
        class,
        asked: Some(subject(item)),
        from: None,
        to: None,
        limit: None,
        words: [("timeframe".to_string(), tf.to_string())].into(),
        refresh: false,
    }
}

fn mes(tf: &str) -> Unit {
    ask(InstrumentClass::Future, "continuous:@MES", tf)
}

fn reloads(chrome: &Chrome) -> usize {
    chrome.of("Page.reload").len()
}

/// Until the page has reloaded `n` times.
async fn until_reloads(chrome: &Chrome, n: usize) {
    let by = Instant::now() + Duration::from_secs(60);
    while reloads(chrome) < n {
        assert!(Instant::now() < by, "no reload {n}");
        sleep(Duration::from_millis(100)).await;
    }
}

/// The reloaded page subscribing `symbol`'s deep series, its snapshot rows at each of `hours` then ended.
fn serve(chrome: &Chrome, symbol: &str, hours: &[i64]) {
    md_add(chrome, symbol);
    for (n, hour) in hours.iter().enumerate() {
        let begin = if n == 0 { BEGIN } else { 0 };
        let end = if n + 1 == hours.len() { END } else { 0 };
        md_row(chrome, symbol, hour * HOUR_MS, begin | end);
    }
}

/// The bar times an answer holds.
fn times(answer: Answer) -> Vec<i64> {
    let raw = answer.expect("the window's").expect("answered");
    let page: Value = serde_json::from_slice(&raw.pages[0]).unwrap();
    (page["rows"].as_array().unwrap().iter())
        .map(|row| row["time"].as_i64().unwrap())
        .collect()
}

fn refusal(answer: Answer) -> String {
    match answer.expect("the window's") {
        Err(VendorError::NoSource(why)) => why,
        other => panic!("{:?}", other.map(|raw| raw.format)),
    }
}

fn intervals(legend: &Legend) -> Vec<Interval> {
    (legend.set.lock().unwrap().iter())
        .map(|(chart, interval)| {
            assert_eq!(chart, "chart-1");
            *interval
        })
        .collect()
}

async fn live(stream: &WindowStream, item: &str) -> broadcast::Receiver<BarEvent> {
    (stream.subscribe_bars(&subject(item), Timeframe::OneMinute, None))
        .await
        .unwrap()
}

/// A free chart: the hour set through the MCP, one reload, read back, then answered from the hour's rows; no click,
/// since the chart already showed `/MES`.
#[tokio::test(start_paused = true)]
async fn a_free_chart_is_set_to_the_hour_reloaded_once_and_answered_from_its_rows() {
    let r = rig().await;
    let (answer, ()) = tokio::join!(asked(&r.rh, mes("1h")), async {
        until_reloads(&r.chrome, 2).await;
        serve(&r.chrome, MES_H, &[1, 2, 3]);
    });
    assert_eq!(times(answer), [3_600, 7_200, 10_800]);
    assert_eq!(
        intervals(r.legend),
        [Interval::OneMinute, Interval::Hour],
        "1m at ready, then the hour"
    );
    assert_eq!(reloads(&r.chrome), 2, "the flow's, then the hour's");
    assert_eq!(clicks(&r.chrome), 0);
    assert!(r.shared.ready(), "{:?}", r.shared.down());
    assert_eq!(
        times(asked(&r.rh, mes("1h")).await),
        [3_600, 7_200, 10_800],
        "carried: no second write or reload"
    );
    assert_eq!(reloads(&r.chrome), 2);
}

/// Each interval reload spends one steer: counted, and at the minute's cap none is made and the ask is refused at
/// its 30 s bound naming the cap.
#[tokio::test(start_paused = true)]
async fn reloads_are_counted_against_the_steer_cap() {
    let r = rig().await;
    let spent = || locked(&r.shared.budget).spent();
    assert_eq!(spent(), 0);
    let (_, ()) = tokio::join!(asked(&r.rh, mes("1h")), async {
        until_reloads(&r.chrome, 2).await;
        serve(&r.chrome, MES_H, &[1]);
    });
    assert_eq!(spent(), 1, "the hour's reload");

    let now = Instant::now();
    for _ in 0..19 {
        locked(&r.shared.budget).spend(now).unwrap();
    }
    let at = Instant::now();
    let refused = refusal(asked(&r.rh, mes("30m")).await);
    assert_eq!(at.elapsed(), INTERVAL_WAIT);
    assert!(
        refused.starts_with("Robinhood Legend switched symbols 20 times in a minute, Taji's cap"),
        "{refused}"
    );
    assert_eq!(reloads(&r.chrome), 2, "none at the cap");
    assert_eq!(*intervals(r.legend).last().unwrap(), Interval::Hour);
}

/// A live 1m hold on the chart's main passes an hour ask over at once, with no write or reload.
#[tokio::test(start_paused = true)]
async fn a_main_held_by_live_1m_bars_passes_the_hour_over() {
    let r = rig().await;
    let _mes = live(&r.stream, "continuous:@MES").await;
    poll(&r.chrome, 5).await;
    let at = Instant::now();
    let refused = refusal(asked(&r.rh, mes("1h")).await);
    assert_eq!(at.elapsed(), Duration::ZERO);
    assert_eq!(refused, LIVE_HELD);
    assert_eq!(
        refused, "Robinhood Legend's chart holds live 1m bars",
        "the sentence"
    );
    sleep(Duration::from_secs(30)).await;
    assert_eq!(intervals(r.legend), [Interval::OneMinute]);
    assert_eq!(reloads(&r.chrome), 1);
}

/// A live 1m hold riding a comparison passes an hour ask over too; a main held by future quotes alone does not.
#[tokio::test(start_paused = true)]
async fn a_comparison_held_by_live_1m_bars_passes_the_hour_over() {
    let r = rig().await;
    *r.chrome.row.lock().unwrap() = Some("BTC Bitcoin".into());
    let _quotes = (r.stream)
        .hold_ticks(&subject("future:MESH27"), DataProduct::Quotes)
        .unwrap();
    poll(&r.chrome, 5).await;
    assert_eq!(clicks(&r.chrome), 0, "the quotes hold the main /MES shows");
    let btc = live(&r.stream, "crypto:BTC/USD").await;
    poll(&r.chrome, 6).await;
    assert_eq!(
        clicks(&r.chrome),
        3,
        "BTC rides a comparison: Comparisons Menu, Add symbol, the search row"
    );
    md_add(&r.chrome, BTC_M);
    poll(&r.chrome, 7).await;
    poll(&r.chrome, 8).await;
    assert!(r.shared.ready(), "{:?}", r.shared.down());
    assert_eq!(clicks(&r.chrome), 3, "compared once");

    let refused = refusal(asked(&r.rh, mes("1h")).await);
    assert_eq!(refused, LIVE_HELD);
    assert_eq!(reloads(&r.chrome), 1);

    drop(btc);
    assert!(
        r.stream.read(Interval::Hour).is_ok(),
        "the quotes' main alone takes the hour"
    );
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
/// native 5m); the live hold that follows then needs the chart at 1m and a re-ask is passed over. The hub's bars read
/// is its client's, recorded here.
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
        symbol: subject("continuous:@MES"),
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
    assert_eq!(stream.wanted(), Some(Interval::OneMinute));
    assert_eq!(
        stream.read(Interval::Hour).err().as_deref(),
        Some(LIVE_HELD),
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
    let (answer, ()) = tokio::join!(asked(&r.rh, mes("1h")), async {
        until_reloads(&r.chrome, 2).await;
        md_add(&r.chrome, MES_H);
    });
    assert_eq!(
        refusal(answer),
        "Robinhood Legend changed: Taji's chart did not follow 1h"
    );
    assert!(at.elapsed() < INTERVAL_WAIT, "at the drift, not the bound");
    sleep(Duration::from_secs(120)).await;
    let hours = (intervals(r.legend).into_iter())
        .filter(|i| *i == Interval::Hour)
        .count();
    assert_eq!(hours, 1, "written once");

    let r = rig().await;
    let refused = refusal(asked(&r.rh, mes("4h")).await);
    assert_eq!(
        refused, "Robinhood Legend changed: Taji's chart did not follow 4h",
        "no Candle at 4h subscribed"
    );
}

/// A series the page subscribes but never loads is refused at the 30 s bound, naming the interval and the bound.
#[tokio::test(start_paused = true)]
async fn an_hour_never_loaded_is_refused_at_30_s() {
    let r = rig().await;
    let at = Instant::now();
    let (answer, ()) = tokio::join!(asked(&r.rh, mes("1h")), async {
        until_reloads(&r.chrome, 2).await;
        md_add(&r.chrome, MES_H);
    });
    assert_eq!(
        refusal(answer),
        "Robinhood Legend's chart did not load /MES's 1h history in 30 s"
    );
    assert_eq!(at.elapsed(), INTERVAL_WAIT);
    assert!(r.shared.ready(), "{:?}", r.shared.down());
}

/// While the hour is read, a new live bars hold and a read at another interval are passed over; one at the same
/// interval joins it. Once answered, nothing is refused and the chart stays on the hour, until a live 1m hold needs
/// it, which sets it to 1m the same way.
#[tokio::test(start_paused = true)]
async fn mid_read_holds_are_passed_over_and_the_hour_stays_until_a_1m_hold_needs_the_chart() {
    let r = rig().await;
    let reading = refusals::reading(Interval::Hour);
    let (answer, btc, ()) = tokio::join!(
        asked(&r.rh, mes("1h")),
        asked(&r.rh, ask(InstrumentClass::Crypto, "crypto:BTC/USD", "1h")),
        async {
            sleep(Duration::from_millis(10)).await;
            assert_eq!(
                r.shared.refusals.mid_read(DataProduct::Bars),
                Some(reading.clone())
            );
            let held = Get::new(DataProduct::Bars, vec![subject("continuous:@MES")], 0);
            assert_eq!(
                r.shared.refusals.refuses(DataProduct::Bars, &held),
                Some(reading.clone()),
                "a new live hold"
            );
            let quotes = Get::new(DataProduct::Quotes, vec![subject("future:MESH27")], 0);
            assert_eq!(
                r.shared.refusals.refuses(DataProduct::Quotes, &quotes),
                None
            );
            assert_eq!(
                refusal(asked(&r.rh, mes("1m")).await),
                reading,
                "a read at 1m"
            );
            until_reloads(&r.chrome, 2).await;
            serve(&r.chrome, MES_H, &[1, 2]);
            md_add(&r.chrome, "BTC/USD:CXBITS{=h,a=m}");
            md_row(&r.chrome, "BTC/USD:CXBITS{=h,a=m}", HOUR_MS, BEGIN | END);
        }
    );
    assert_eq!(times(answer), [3_600, 7_200]);
    assert_eq!(times(btc), [3_600], "joined the hour");
    assert_eq!(r.shared.refusals.mid_read(DataProduct::Bars), None);

    sleep(Duration::from_secs(120)).await;
    assert_eq!(intervals(r.legend), [Interval::OneMinute, Interval::Hour]);
    assert_eq!(reloads(&r.chrome), 2, "no restore to 1m");

    let mut live = live(&r.stream, "continuous:@MES").await;
    until_reloads(&r.chrome, 3).await;
    md_add(&r.chrome, MES_M);
    poll(&r.chrome, 5).await;
    assert_eq!(
        intervals(r.legend),
        [Interval::OneMinute, Interval::Hour, Interval::OneMinute]
    );
    assert!(r.shared.ready(), "{:?}", r.shared.down());
    md_row(&r.chrome, MES_M, 3 * HOUR_MS, BEGIN | END);
    md_row(&r.chrome, MES_M, 4 * HOUR_MS, 0);
    sleep(Duration::from_millis(100)).await;
    assert!(
        matches!(live.try_recv(), Ok(BarEvent::Live(_))),
        "the live hold streams at 1m"
    );
}

/// Each hub interval is written as Legend's `{amount, unit}` (RH7 X1) and read back off `get_legend_charts` under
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
