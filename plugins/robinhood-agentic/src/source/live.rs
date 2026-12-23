//! The seat's one live stream: the window's 1m bars for a future or a crypto pair while the window runs, the MCP
//! poll for every other ask.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use taji_plugin::vendor::brokerage::traits::LiveStream;
use taji_plugin::vendor::brokerage::{BarEvent, BrokerageError, StreamStatus, Subject};
use taji_plugin::vendor::types::Timeframe;
use tokio::sync::broadcast;

use crate::mcp::poll::RhPoller;
use crate::window::stream::{WindowStream, windowed};

pub(crate) struct Live {
    pub(crate) poll: Arc<RhPoller>,
    pub(crate) window: Arc<WindowStream>,
}

type Fut<'a, T> = Pin<Box<dyn Future<Output = Result<T, BrokerageError>> + Send + 'a>>;

impl LiveStream for Live {
    fn subscribe_bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        from_time: Option<i64>,
    ) -> Fut<'_, broadcast::Receiver<BarEvent>> {
        if !windowed(item) {
            return self.poll.subscribe_bars(item, timeframe, from_time);
        }
        self.window.subscribe_bars(item, timeframe, from_time)
    }

    fn unsubscribe(&self, item: &Subject, timeframe: Timeframe) -> Fut<'_, ()> {
        if windowed(item) {
            self.window.unsubscribe(item, timeframe)
        } else {
            self.poll.unsubscribe(item, timeframe)
        }
    }

    fn stream_status_rx(&self, item: &Subject) -> Option<broadcast::Receiver<StreamStatus>> {
        if windowed(item) {
            self.window.stream_status_rx(item)
        } else {
            self.poll.stream_status_rx(item)
        }
    }

    fn ended(&self, item: &Subject) -> Option<String> {
        if windowed(item) {
            self.window.ended(item)
        } else {
            self.poll.ended(item)
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    use serde_json::json;
    use taji_plugin::Cx;
    use taji_plugin::vendor::brokerage::read::Filled;
    use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass};
    use taji_plugin::vendor::{self as plugin, OptionState, Source};

    use super::Live;
    use crate::source::{FACTS, RobinhoodAgentic};
    use crate::window::dxlink;
    use crate::window::stream::WindowStream;
    use crate::window::stream::tests::{Unanswered, shared};
    use taji_plugin::vendor::brokerage::traits::LiveStream;

    fn robinhood(launch: &std::sync::Arc<Unanswered>, dir: &std::path::Path) -> RobinhoodAgentic {
        RobinhoodAgentic::with_window(shared(launch, dir))
    }

    /// The window option starts the window once, down as starting with its Reopen until ready; off, it is not down.
    /// No hub: facts are admitted once per id per process.
    #[tokio::test]
    async fn the_window_option_starts_and_stops_the_window() {
        let launch = std::sync::Arc::new(Unanswered::default());
        let dir = tempfile::tempdir().unwrap();
        let source = robinhood(&launch, dir.path());
        assert_eq!(source.option_state("window"), None);
        assert!(!source.reopens(), "nothing to reopen while off");

        let cx = Cx::new(FACTS.id, taji_plugin::Post::new(|_| {}));
        source.option(&cx, "other", true);
        source.option(&cx, "window", true);
        source.option(&cx, "window", true);
        let starting = || match source.option_state("window") {
            Some(OptionState::Down(down)) => Some(down.reason),
            other => {
                assert_eq!(other, None);
                None
            }
        };
        assert_eq!(
            starting().as_deref(),
            Some("Robinhood's window is starting")
        );
        assert!(source.reopens(), "a down window reopens");
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(launch.starts.load(Ordering::SeqCst), 1, "one window");
        assert_eq!(
            starting().as_deref(),
            Some("Robinhood's window is starting")
        );

        source.option(&cx, "window", false);
        assert_eq!(source.option_state("window"), None);
    }

    /// A reopen of a down window lets its sidecar start again; one while off does nothing.
    #[tokio::test]
    async fn a_reopen_lets_the_sidecar_start_again() {
        let launch = std::sync::Arc::new(Unanswered::default());
        let dir = tempfile::tempdir().unwrap();
        let source = robinhood(&launch, dir.path());
        source.reopen();
        assert_eq!(launch.anew.load(Ordering::SeqCst), 0, "off");
        let cx = Cx::new(FACTS.id, taji_plugin::Post::new(|_| {}));
        source.option(&cx, "window", true);
        source.reopen();
        assert_eq!(launch.anew.load(Ordering::SeqCst), 1, "down");
        source.option(&cx, "window", false);
    }

    /// The option declares what only it serves, and each is a read.
    #[test]
    fn the_window_option_declares_the_products_only_it_serves() {
        let [option] = FACTS.options else {
            panic!("one option");
        };
        assert_eq!(option.key, "window");
        for (class, product) in option.products {
            assert!(
                FACTS
                    .reads
                    .iter()
                    .any(|&(c, p, _)| (c, p) == (*class, *product)),
                "{class:?} {product:?}"
            );
        }
        assert_eq!(
            FACTS
                .class_capacity
                .iter()
                .find(|row| row.0 == InstrumentClass::Future),
            Some(&(
                InstrumentClass::Future,
                DataProduct::Bars,
                5 * crate::window::charts::CHARTS
            ))
        );
    }

    /// A hub over the Robinhood source alone, its live client `live`.
    fn hub_of(
        source: std::sync::Arc<RobinhoodAgentic>,
        live: std::sync::Arc<dyn LiveStream>,
    ) -> std::sync::Arc<taji_trading::hub::Hub> {
        taji_trading::hub::Hub::sourced(
            vec![(crate::provider(), live)],
            vec![source],
            tokio::runtime::Handle::current(),
            taji_trading::hub::store::Store::temp(),
        )
    }

    fn bars_1m(item: &str) -> taji_plugin::vendor::brokerage::StreamAsk {
        taji_plugin::vendor::brokerage::StreamAsk {
            product: DataProduct::Bars,
            symbols: vec![item.parse().expect("an item")],
            timeframe: Some(taji_plugin::vendor::types::Timeframe::OneMinute),
            since_utc: None,
            session: None,
            words: std::collections::BTreeMap::new(),
        }
    }

    /// Seated with its window not ready, the plan refuses `/MES`'s 1m bars, so routing passes Robinhood over naming
    /// the window; AAPL's are the MCP poll's.
    #[tokio::test]
    async fn a_window_not_ready_passes_mes_over_and_keeps_aapl() {
        use taji_plugin::vendor::brokerage::ReadError;

        // As registration admits it, so the refusal reads the venue's name.
        let _ = taji_trading::venues::standin::venue(FACTS.id, &crate::venue::FACTS);
        let launch = std::sync::Arc::new(Unanswered::default());
        let dir = tempfile::tempdir().unwrap();
        let window = shared(&launch, dir.path());
        let source = std::sync::Arc::new(RobinhoodAgentic::with_window(window.clone()));
        let (poll, fake) = crate::mcp::poll::tests::poller(|_| Ok(Vec::new()), true);
        let live = std::sync::Arc::new(Live {
            poll,
            window: std::sync::Arc::new(WindowStream::window(window.end())),
        });
        let hub = hub_of(source.clone(), live);
        let cx = taji_trading::hub::fake::cx(&hub, crate::provider());
        assert!(source.seat(&cx).is_none(), "no grant");

        let policy = taji_plugin::vendor::brokerage::Policy::default();
        match hub.stream(&bars_1m("continuous:@MES"), &policy) {
            Err(ReadError::NotServed { skipped, .. }) => assert_eq!(
                (skipped.iter())
                    .map(|s| (s.provider, s.reason.as_str()))
                    .collect::<Vec<_>>(),
                [(
                    crate::provider(),
                    "Robinhood serves this with Robinhood Legend on"
                )]
            ),
            other => panic!("{:?}", other.map(|feed| feed.provider())),
        }
        let feed = hub
            .stream(&bars_1m("equity:AAPL"), &policy)
            .expect("served");
        assert_eq!(feed.provider(), crate::provider());
        let asked = async {
            while !crate::mcp::poll::tests::calls(&fake).contains(&vec!["AAPL".to_string()]) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        // Past this a wait is a hang, not a slow machine.
        tokio::time::timeout(Duration::from_secs(60), asked)
            .await
            .expect("the poll asks AAPL's minutes");
    }

    /// A Robinhood whose window runs over `chrome` and whose ticks take `poll`, in a hub with its live stream, seated
    /// and the window on and ready; the window's directory lives as long as the test.
    pub(crate) async fn ready(
        chrome: &std::sync::Arc<crate::window::tests::Chrome>,
        poll: std::sync::Arc<crate::mcp::poll::RhPoller>,
    ) -> (
        std::sync::Arc<RobinhoodAgentic>,
        std::sync::Arc<taji_trading::hub::Hub>,
        tempfile::TempDir,
    ) {
        use crate::window::tests::{keep_layout, to_ready, window};

        // As registration admits it, so the refusal reads the venue's name.
        let _ = taji_trading::venues::standin::venue(FACTS.id, &crate::venue::FACTS);
        *chrome.symbol.lock().unwrap() = "AAPL".into();
        let (shared, dir) = window(chrome);
        keep_layout(&dir);
        let source = std::sync::Arc::new(RobinhoodAgentic {
            window: Some(shared.clone()),
            polled: Some(poll.clone()),
            ..RobinhoodAgentic::default()
        });
        let window = std::sync::Arc::new(WindowStream::window(shared.end()));
        shared.seat(&window);
        let live = std::sync::Arc::new(Live { poll, window });
        let hub = hub_of(source.clone(), live);
        let cx = taji_trading::hub::fake::cx(&hub, crate::provider());
        let _ = source.seat(&cx);
        source.option(&cx, "window", true);
        to_ready(chrome).await;
        assert!(shared.ready(), "{:?}", shared.down());
        (source, hub, dir)
    }

    fn skipped(
        hub: &std::sync::Arc<taji_trading::hub::Hub>,
        ask: &taji_plugin::vendor::brokerage::StreamAsk,
    ) -> Vec<String> {
        use taji_plugin::vendor::brokerage::ReadError;
        match hub.stream(ask, &taji_plugin::vendor::brokerage::Policy::default()) {
            Err(ReadError::NotServed { skipped, .. }) => {
                skipped.into_iter().map(|s| s.reason).collect()
            }
            other => panic!("{:?}", other.map(|feed| feed.provider())),
        }
    }

    /// Ready, then down: `/MES`'s 1m bars are passed over with the window's down reason, never to switch on what is
    /// on, while an AAPL quote stream on the MCP poll keeps flowing.
    #[tokio::test(start_paused = true)]
    async fn a_ready_window_that_goes_down_passes_mes_over_and_aapl_quotes_keep() {
        use crate::mcp::poll::tests::{quote_of, quoting};
        use crate::window::tests::{Chrome, LAYOUT, Say};
        use taji_plugin::vendor::brokerage::Update;

        let chrome = Chrome::at(LAYOUT);
        let (poll, _fake) = quoting(
            |_| Ok(Vec::new()),
            |n| {
                let at = format!("2026-09-15T14:{:02}:{:02}Z", n / 60 % 60, n % 60);
                vec![quote_of("AAPL", &at)]
            },
            true,
        );
        let (source, hub, _dir) = ready(&chrome, poll).await;
        let quotes = taji_plugin::vendor::brokerage::StreamAsk {
            product: DataProduct::Quotes,
            timeframe: None,
            ..bars_1m("equity:AAPL")
        };
        let mut feed = hub
            .stream(&quotes, &taji_plugin::vendor::brokerage::Policy::default())
            .expect("served");
        assert_eq!(feed.provider(), crate::provider());
        let quoted = |feed: &mut taji_trading::hub::Feed| {
            feed.drain()
                .iter()
                .filter(|u| matches!(u, Update::Quote(_)))
                .count()
        };
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert!(quoted(&mut feed) > 0, "AAPL quotes while ready");

        chrome.say(Say::Quit);
        tokio::time::sleep(Duration::from_secs(1)).await;
        let Some(OptionState::Down(down)) = source.option_state("window") else {
            panic!("down");
        };
        assert_eq!(skipped(&hub, &bars_1m("continuous:@MES")), [down.reason]);
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert!(
            quoted(&mut feed) > 0,
            "AAPL quotes while the window is down"
        );
    }

    /// A live bars ask at a base other than 1m is refused, whatever the class.
    #[test]
    fn a_live_bars_ask_off_1m_is_refused() {
        use taji_plugin::vendor::brokerage::{Get, Subject};
        use taji_plugin::vendor::types::Timeframe;

        for text in ["future:ESZ26", "crypto:BTC/USD", "equity:AAPL"] {
            let ask = Get {
                timeframe: Some(Timeframe::OneSecond),
                ..Get::new(DataProduct::Bars, vec![text.parse::<Subject>().unwrap()], 0)
            };
            assert_eq!(
                (FACTS.refuses)(DataProduct::Bars, &ask).as_deref(),
                Some("streams 1m bars alone, not 1s"),
                "{text}"
            );
        }
    }

    /// With `/MES` the chart's main, a `BTC/USD` bars ask rides a comparison; once nine fill, it is refused naming
    /// `/MES`, and the main and each comparison are not.
    #[test]
    fn a_bars_symbol_past_a_full_chart_is_passed_over_with_the_main_named() {
        use taji_plugin::vendor::brokerage::{Get, Subject};

        use crate::window::chart::{Chart, ChartHolds};
        use crate::window::refusals::REFUSALS;

        let ask = |text: &str| {
            let item: Subject = text.parse().unwrap();
            Get::new(DataProduct::Bars, vec![item], 0)
        };
        let (mut chart, mut holds) = (Chart::default(), ChartHolds::default());
        holds.bars.insert("/MES".into());
        chart.want(&holds, 0);
        REFUSALS.chart(chart.refused());
        let btc = ask("crypto:BTC/USD");
        assert_eq!((FACTS.refuses)(DataProduct::Bars, &btc), None, "room");

        let roots = ["MNQ", "ES", "NQ", "YM", "RTY", "CL", "GC", "SI", "ZB"];
        for root in roots {
            holds.bars.insert(format!("/{root}"));
            chart.want(&holds, 1_000);
        }
        REFUSALS.chart(chart.refused());
        assert_eq!(
            (FACTS.refuses)(DataProduct::Bars, &btc).as_deref(),
            Some("Robinhood Legend's chart is showing /MES for another pane")
        );
        for held in std::iter::once("MES").chain(roots) {
            let held = ask(&format!("continuous:@{held}"));
            assert_eq!((FACTS.refuses)(DataProduct::Bars, &held), None, "{held:?}");
        }
        REFUSALS.chart(Vec::new());
    }

    /// A candle's bar per class, off the web app's rows (the 2026-11-04 HAR's shape, figures made up), fills what
    /// [`FACTS`] declares.
    #[test]
    fn each_window_class_candle_fills_what_facts_declares() {
        let candle = |symbol: &str| json!({"close": 1.5, "eventFlags": 0, "eventSymbol": symbol, "eventType": "Candle", "eventTime": 0, "high": 2.0, "impVolatility": "NaN", "low": 1.0, "open": 1.2, "openInterest": "NaN", "time": 1_793_826_000_000_i64, "volume": 100.0, "vwap": 1.4, "sequence": 0, "count": 3});
        for (class, symbol) in [
            (InstrumentClass::Crypto, "BTC/USD:CXBITS{=m,a=m}"),
            (
                InstrumentClass::Future,
                "/MNQ:XCME{=m,tho=false,a=m,cfmc=category}",
            ),
        ] {
            let bar = dxlink::candle(&candle(symbol)).and_then(|(_, bar)| bar);
            plugin::assert_fills(
                &FACTS,
                class,
                DataProduct::Bars,
                bar.iter().flat_map(Filled::filled),
            );
        }
    }
}
