//! Why the window refuses an ask its plan grants, so routing passes Robinhood over for that ask alone: a
//! process-wide set, since [`crate::source::FACTS`]' `refuses` is a `fn` with no source in hand. The chart chooser
//! writes what the chart holds per product ([`Refusals::chart`]); an entry leaves when its cause clears. The window
//! task writes what blocks a steer, so a ready window streams the symbol it holds and refuses only asks for another.
//! The ready tick writes the trades symbols Taji's watchlists have no room for or do not draw ([`Refusals::rows`]), each
//! refused itself. A history read at another interval than 1m refuses every new live bars hold while it runs
//! ([`Refusals::reading`]).

use std::collections::HashMap;
use std::sync::{LazyLock, PoisonError, RwLock};
use std::time::Duration;

use taji_plugin::vendor::brokerage::data_request::Interval;
use taji_plugin::vendor::brokerage::{DataProduct, Get};
use tokio::time::Instant;

use super::stream::{spell, spell_row, windowed};

/// A history ask at another interval than 1m, refused while a live hold rides the chart.
pub(crate) const LIVE_HELD: &str = "Robinhood Legend's chart holds live 1m bars";

/// A bars ask refused while the chart reads history at `interval`.
pub(crate) fn reading(interval: Interval) -> String {
    format!(
        "Robinhood Legend's chart is reading {} history",
        interval.wire()
    )
}

/// Why one `(product, symbol)` entry refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cause {
    /// The chart shows this symbol for a pane, so it refuses every other one; the first held wins.
    Held,
    /// The chart carries this symbol with room for another of its product, so it refuses none.
    Carried,
    /// Taji's watchlists have no row for this symbol.
    NoRoom,
    /// Robinhood refused to add this symbol to Taji's watchlists.
    Refused,
    /// Taji's watchlists list this symbol but the page draws no row for it.
    Unrendered,
}

impl Cause {
    /// Its refusal of its own symbol; `None` for one it holds.
    fn sentence(self) -> Option<&'static str> {
        match self {
            Cause::Held | Cause::Carried => None,
            Cause::NoRoom => Some("Taji's Robinhood watchlists are full"),
            Cause::Refused => Some("Robinhood refused to add this symbol to Taji's watchlists"),
            Cause::Unrendered => {
                Some("Robinhood Legend's watchlist is not drawing this symbol's row")
            }
        }
    }
}

/// Taji's widgets on Legend's one steer budget, as a refusal names them.
pub(crate) const CHART: &str = "chart";
pub(crate) const CHAIN: &str = "chain";
pub(crate) const SNAPSHOT: &str = "asset insights widget";

/// Why the ready window cannot steer a widget to a new symbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Blocked {
    Hidden,
    Capped { cap: Cap, until: Instant },
}

/// A steer budget's limit: so many steers per rolling span.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cap {
    Minute,
    Day,
}

impl Cap {
    /// The steers it allows and the span they are counted over.
    pub(crate) const fn limit(self) -> (usize, Duration) {
        match self {
            Cap::Minute => (20, Duration::from_secs(60)),
            Cap::Day => (1000, Duration::from_secs(24 * 3600)),
        }
    }
}

impl Blocked {
    /// Its refusal of a steer of Legend's `widget`, read `now`.
    pub(crate) fn sentence(self, widget: &str, now: Instant) -> String {
        match self {
            Blocked::Hidden => "Robinhood Legend is hidden and cannot switch symbols".into(),
            Blocked::Capped { cap, until } => {
                let (steers, _) = cap.limit();
                let span = match cap {
                    Cap::Minute => "a minute",
                    Cap::Day => "24 hours",
                };
                format!(
                    "Robinhood Legend switched symbols {steers} times in {span}, Taji's cap; its {widget} can switch again in {}",
                    wait(until.saturating_duration_since(now))
                )
            }
        }
    }
}

/// `d` rounded up, in the largest unit that keeps it short.
fn wait(d: Duration) -> String {
    let s = d.as_secs() + u64::from(d.subsec_nanos() > 0);
    match s {
        0..60 => format!("{s} s"),
        60..3600 => format!("{} min", s.div_ceil(60)),
        _ => {
            let m = s.div_ceil(60);
            format!("{} h {} min", m / 60, m % 60)
        }
    }
}

/// Whether `symbol`'s `product` is steered onto the Legend chart: future/crypto bars, future quotes/trades/depth,
/// and crypto depth. Equity/index/crypto trades go to watchlists, crypto/equity/index quotes poll or use watchlists,
/// and equity depth falls back to the MCP book.
fn chart_steered(product: DataProduct, symbol: &str) -> bool {
    match product {
        DataProduct::Bars => true,
        DataProduct::Quotes | DataProduct::Trades => symbol.starts_with('/'),
        DataProduct::Depth => symbol.starts_with('/') || symbol.contains('/'),
        _ => false,
    }
}

/// Whether an equity-depth main `held` yields at once to a future-depth `symbol`.
fn yields(product: DataProduct, held: &str, symbol: &str) -> bool {
    product == DataProduct::Depth && !held.contains('/') && symbol.starts_with('/')
}

/// Each entry, keyed by its product and the symbol as the window's tap spells it, and what blocks a steer.
#[derive(Default)]
pub(crate) struct Refusals {
    chart: RwLock<Vec<(DataProduct, String, Cause)>>,
    rows: RwLock<HashMap<String, Cause>>,
    blocked: RwLock<Option<Blocked>>,
    /// The interval other than 1m the chart reads history at now.
    reading: RwLock<Option<Interval>>,
}

/// The window's refusals, which the source's `refuses` reads.
pub(crate) static REFUSALS: LazyLock<Refusals> = LazyLock::new(Refusals::default);

impl Refusals {
    /// What the chart holds per product, replacing any earlier chart entries.
    pub(crate) fn chart(&self, held: Vec<(DataProduct, String, Cause)>) {
        *self.chart.write().unwrap_or_else(PoisonError::into_inner) = held;
    }

    /// The trades symbols Taji's watchlists cannot carry now, each with its cause; every other leaves.
    pub(crate) fn rows(&self, refused: impl IntoIterator<Item = (String, Cause)>) {
        let mut rows = self.rows.write().unwrap_or_else(PoisonError::into_inner);
        rows.clear();
        rows.extend(refused);
    }

    /// The interval other than 1m the chart reads history at now, `None` once it reads none.
    pub(crate) fn reading(&self, interval: Option<Interval>) {
        *self.reading.write().unwrap_or_else(PoisonError::into_inner) = interval;
    }

    /// Why a new live hold of `product` is refused while the chart reads history at another interval.
    pub(crate) fn mid_read(&self, product: DataProduct) -> Option<String> {
        let reading = *self.reading.read().unwrap_or_else(PoisonError::into_inner);
        reading
            .filter(|_| product == DataProduct::Bars)
            .map(self::reading)
    }

    /// Why `ask` of `product` is refused: a read at another interval for a bars hold of a window symbol, else the first
    /// of its window symbols holding a cause, a trades symbol as its watchlist row is spelled.
    pub(crate) fn refuses(&self, product: DataProduct, ask: &Get) -> Option<String> {
        (ask.symbols.iter())
            .filter_map(|item| match product {
                DataProduct::Trades => spell_row(item).ok(),
                _ => windowed(item).then(|| spell(item).ok()).flatten(),
            })
            .find_map(|symbol| {
                self.mid_read(product)
                    .or_else(|| self.why(product, &symbol))
            })
    }

    /// Why the chart cannot steer or reload now.
    pub(crate) fn blocked(&self) -> Option<String> {
        let blocked = *self.blocked.read().unwrap_or_else(PoisonError::into_inner);
        blocked.map(|blocked| blocked.sentence(CHART, Instant::now()))
    }

    /// What blocks a steer now, `None` once nothing does.
    pub(crate) fn block(&self, blocked: Option<Blocked>) {
        *self.blocked.write().unwrap_or_else(PoisonError::into_inner) = blocked;
    }

    /// Why `symbol`'s `product` is refused: its own cause, else a blocked steer to any steered symbol not held, else
    /// another symbol held for that product.
    pub(crate) fn why(&self, product: DataProduct, symbol: &str) -> Option<String> {
        if product == DataProduct::Trades
            && !chart_steered(product, symbol)
            && let Some(cause) = self
                .rows
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .get(symbol)
        {
            return cause.sentence().map(str::to_string);
        }
        if !chart_steered(product, symbol) {
            return None;
        }
        let chart = self.chart.read().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, _, cause)) = chart.iter().find(|(p, s, _)| *p == product && s == symbol) {
            return cause.sentence().map(str::to_string);
        }
        let blocked = *self.blocked.read().unwrap_or_else(PoisonError::into_inner);
        if let Some(blocked) = blocked {
            return Some(blocked.sentence(CHART, Instant::now()));
        }
        chart.iter().find_map(|(p, held, cause)| {
            (*cause == Cause::Held && *p == product && !yields(*p, held, symbol)).then(|| {
                // A pair as the person spells it, not the tap's `BTC/USD:CXBITS`.
                let shown = held.split(':').next().unwrap_or(held);
                format!("Robinhood Legend's chart is showing {shown} for another pane")
            })
        })
    }
}

/// Why the window refuses `ask` of `product`, as [`REFUSALS`] says ([`Refusals::refuses`]).
pub(crate) fn refuses(product: DataProduct, ask: &Get) -> Option<String> {
    REFUSALS.refuses(product, ask)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refusals() -> Refusals {
        let r = Refusals::default();
        r.chart(vec![(DataProduct::Bars, "/MES".into(), Cause::Held)]);
        r
    }

    #[test]
    fn a_held_symbol_refuses_another_with_its_name() {
        let r = refusals();
        assert_eq!(
            r.why(DataProduct::Bars, "BTC/USD:CXBITS").as_deref(),
            Some("Robinhood Legend's chart is showing /MES for another pane")
        );
        assert_eq!(r.why(DataProduct::Bars, "/MES"), None);
    }

    #[test]
    fn a_hidden_window_refuses_only_a_symbol_it_does_not_hold() {
        let r = Refusals::default();
        r.block(Some(Blocked::Hidden));
        let hidden = Some("Robinhood Legend is hidden and cannot switch symbols");
        for (product, symbol) in [
            (DataProduct::Bars, "/MES"),
            (DataProduct::Bars, "BTC/USD:CXBITS"),
            (DataProduct::Quotes, "/MES"),
            (DataProduct::Trades, "/MES"),
            (DataProduct::Depth, "/MES"),
            (DataProduct::Depth, "BTC/USD:CXBITS"),
        ] {
            assert_eq!(
                r.why(product, symbol).as_deref(),
                hidden,
                "steered {product:?} {symbol}"
            );
        }
        for (product, symbol) in [
            (DataProduct::Quotes, "BTC/USD:CXBITS"),
            (DataProduct::Trades, "AAPL"),
            (DataProduct::Depth, "AAPL"),
        ] {
            assert_eq!(
                r.why(product, symbol),
                None,
                "not steered {product:?} {symbol}"
            );
        }
        r.chart(vec![
            (DataProduct::Bars, "/MES".into(), Cause::Held),
            (DataProduct::Quotes, "/MES".into(), Cause::Held),
            (DataProduct::Trades, "/MES".into(), Cause::Held),
            (DataProduct::Depth, "/MES".into(), Cause::Held),
        ]);
        for product in [
            DataProduct::Bars,
            DataProduct::Quotes,
            DataProduct::Trades,
            DataProduct::Depth,
        ] {
            assert_eq!(r.why(product, "/MES"), None, "held {product:?}");
            assert_eq!(
                r.why(product, "/MNQ").as_deref(),
                hidden,
                "over another held {product:?}"
            );
        }
        assert_eq!(
            r.why(DataProduct::Bars, "BTC/USD:CXBITS").as_deref(),
            hidden,
            "over another held crypto bars"
        );
        r.chart(Vec::new());
        r.block(None);
        assert_eq!(r.why(DataProduct::Bars, "/MES"), None, "visible");
    }

    #[test]
    fn chart_refusals_are_per_product_and_keep_watchlist_rows_separate() {
        let r = Refusals::default();
        r.rows([("AAPL".to_string(), Cause::NoRoom)]);
        r.chart(vec![
            (DataProduct::Quotes, "/MES".into(), Cause::Held),
            (DataProduct::Quotes, "/MESH27".into(), Cause::Held),
            (DataProduct::Trades, "/MES".into(), Cause::Held),
            (DataProduct::Depth, "/MES".into(), Cause::Held),
        ]);
        assert_eq!(
            r.why(DataProduct::Trades, "AAPL").as_deref(),
            Some("Taji's Robinhood watchlists are full")
        );
        assert_eq!(r.why(DataProduct::Trades, "MSFT"), None);
        assert_eq!(
            r.why(DataProduct::Trades, "/MNQ").as_deref(),
            Some("Robinhood Legend's chart is showing /MES for another pane")
        );
        assert_eq!(r.why(DataProduct::Quotes, "/MES"), None);
        assert_eq!(r.why(DataProduct::Quotes, "/MESH27"), None);
        assert_eq!(
            r.why(DataProduct::Quotes, "/MESM27").as_deref(),
            Some("Robinhood Legend's chart is showing /MES for another pane")
        );
        assert_eq!(r.why(DataProduct::Quotes, "BTC/USD:CXBITS"), None);
        assert_eq!(r.why(DataProduct::Depth, "AAPL"), None);
        assert_eq!(r.why(DataProduct::Bars, "/MNQ"), None, "bars not held");

        // Updating rows preserves chart's Trades entry; updating chart preserves rows' Trades entry.
        r.rows([("TSLA".to_string(), Cause::Refused)]);
        assert_eq!(
            r.why(DataProduct::Trades, "/MNQ").as_deref(),
            Some("Robinhood Legend's chart is showing /MES for another pane")
        );
        r.chart(vec![(DataProduct::Depth, "AAPL".into(), Cause::Held)]);
        assert_eq!(
            r.why(DataProduct::Trades, "TSLA").as_deref(),
            Some("Robinhood refused to add this symbol to Taji's watchlists")
        );
        assert_eq!(
            r.why(DataProduct::Depth, "BTC/USD:CXBITS").as_deref(),
            Some("Robinhood Legend's chart is showing AAPL for another pane")
        );
        assert_eq!(
            r.why(DataProduct::Depth, "/MES"),
            None,
            "equity depth yields to future depth"
        );
    }

    #[test]
    fn a_trades_symbol_with_no_room_or_no_row_is_refused_itself_until_it_leaves() {
        let r = refusals();
        r.rows([
            ("AAPL".to_string(), Cause::NoRoom),
            ("SPX".to_string(), Cause::Unrendered),
            ("TSLA".to_string(), Cause::Refused),
        ]);
        assert_eq!(
            r.why(DataProduct::Trades, "TSLA").as_deref(),
            Some("Robinhood refused to add this symbol to Taji's watchlists")
        );
        assert_eq!(
            r.why(DataProduct::Trades, "AAPL").as_deref(),
            Some("Taji's Robinhood watchlists are full")
        );
        assert_eq!(
            r.why(DataProduct::Trades, "SPX").as_deref(),
            Some("Robinhood Legend's watchlist is not drawing this symbol's row")
        );
        assert_eq!(r.why(DataProduct::Trades, "MSFT"), None, "another symbol");
        assert_eq!(r.why(DataProduct::Quotes, "AAPL"), None, "another product");
        r.rows([("SPX".to_string(), Cause::Unrendered)]);
        assert_eq!(r.why(DataProduct::Trades, "AAPL"), None, "room returned");
        assert_eq!(
            r.why(DataProduct::Bars, "/MES"),
            None,
            "the chart's hold stays"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_capped_window_names_its_cap_and_when_it_resets() {
        let r = Refusals::default();
        let now = Instant::now();
        r.block(Some(Blocked::Capped {
            cap: Cap::Minute,
            until: now + Duration::from_millis(39_200),
        }));
        assert_eq!(
            r.why(DataProduct::Bars, "/MES").as_deref(),
            Some(
                "Robinhood Legend switched symbols 20 times in a minute, Taji's cap; its chart can switch again in 40 s"
            )
        );
        r.block(Some(Blocked::Capped {
            cap: Cap::Day,
            until: now + Duration::from_secs(3 * 3600 + 4 * 60 + 1),
        }));
        assert_eq!(
            r.why(DataProduct::Bars, "/MES").as_deref(),
            Some(
                "Robinhood Legend switched symbols 1000 times in 24 hours, Taji's cap; its chart can switch again in 3 h 5 min"
            )
        );
    }
}
