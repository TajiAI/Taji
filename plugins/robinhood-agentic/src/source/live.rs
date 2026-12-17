//! The seat's one live stream: the window's 1m bars for a future or a crypto pair while the window runs, the MCP
//! poll for every other ask.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use taji_plugin::vendor::brokerage::traits::LiveStream;
use taji_plugin::vendor::brokerage::{BarEvent, BrokerageError, Instrument, StreamStatus, Subject};
use taji_plugin::vendor::types::Timeframe;
use tokio::sync::broadcast;

use crate::mcp::poll::RhPoller;
use crate::window::Shared;
use crate::window::stream::WindowStream;

pub(crate) struct Live {
    pub(crate) poll: Arc<RhPoller>,
    pub(crate) window: Arc<WindowStream>,
    pub(crate) shared: Arc<Shared>,
}

/// Whether the window's stream, not the poll, serves `item`'s bars.
fn windowed(item: &Subject) -> bool {
    matches!(
        item,
        Subject::Continuous { .. }
            | Subject::Instrument(Instrument::Future { .. } | Instrument::Crypto { .. })
    )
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
        if !self.shared.running() {
            return Box::pin(async {
                Err(BrokerageError::Provider("Robinhood Legend is off".into()))
            });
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
mod tests {
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    use serde_json::json;
    use taji_plugin::Cx;
    use taji_plugin::vendor::brokerage::read::Filled;
    use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass};
    use taji_plugin::vendor::{self as plugin, OptionState, Source};

    use crate::source::{FACTS, RobinhoodAgentic};
    use crate::window::dxlink;
    use crate::window::stream::tests::{Unanswered, shared};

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
        assert!(source.reopens());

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
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(launch.starts.load(Ordering::SeqCst), 1, "one window");
        assert_eq!(
            starting().as_deref(),
            Some("Robinhood's window is starting")
        );

        source.option(&cx, "window", false);
        assert_eq!(source.option_state("window"), None);
    }

    /// A reopen lets the window's sidecar start again.
    #[test]
    fn a_reopen_lets_the_sidecar_start_again() {
        let launch = std::sync::Arc::new(Unanswered::default());
        let dir = tempfile::tempdir().unwrap();
        let source = robinhood(&launch, dir.path());
        assert_eq!(launch.anew.load(Ordering::SeqCst), 0);
        source.reopen();
        assert_eq!(launch.anew.load(Ordering::SeqCst), 1);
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
            Some(&(InstrumentClass::Future, DataProduct::Bars, 1))
        );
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
