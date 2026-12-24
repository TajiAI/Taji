//! Why the window refuses an ask its plan grants, so routing passes Robinhood over for that ask alone: a
//! process-wide set, since [`crate::source::FACTS`]' `refuses` is a `fn` with no source in hand. The chart chooser
//! writes what the chart holds per product ([`Refusals::chart`]); an entry leaves when its cause clears. The window
//! task writes what blocks a steer, so a ready window streams the symbol it holds and refuses only asks for another.
//! The ready tick writes the trades symbols Taji's watchlists have no room for or do not draw ([`Refusals::rows`]), each
//! refused itself. A dated future's quotes or trades off chart 1's main ride Taji's futures list
//! ([`Refusals::future_rows`]): refused with its row's cause, or while the window is hidden and no row carries its
//! root. The ready loop writes each symbol Legend's search answered without ([`Refusals::unlist`]), refused itself
//! where the window would search it. The ready tick writes the option chain's target apart ([`Refusals::chain`]): an option
//! trades or statistics contract outside it, or in it but not drawn, a statistics contract its hold found out of view
//! ([`Refusals::unviewed`]), a statistics ask on another underlying, and one needing a steer that is blocked, are refused; a live chain never is, as the MCP serves any. A future's statistics,
//! which never steer, and a dated future's book, which no row carries, are chart 1's main's: another future is
//! refused ([`Refusals::main_why`]).

use std::collections::{BTreeSet, HashMap};
use std::sync::{LazyLock, PoisonError, RwLock};
use std::time::Duration;

use chrono::{Datelike, NaiveDate};
use taji_plugin::vendor::brokerage::data_request::{Interval, future_root};
use taji_plugin::vendor::brokerage::{DataProduct, Get, Instrument, Subject};
use tokio::time::Instant;

use super::stream::{spell, spell_row, windowed};

/// A history ask at another interval than 1m, refused while a live hold rides every chart.
pub(crate) const LIVE_HELD: &str = "Robinhood Legend's charts all hold live 1m bars";

/// A history ask at another interval refused while a chart reads history at `interval`.
pub(crate) fn reading(interval: Interval) -> String {
    format!(
        "Robinhood Legend's chart is reading {} history",
        interval.wire()
    )
}

/// A live statistics hold on anything but an equity, a future or an option: Legend's chain search takes no index.
pub(crate) const EQUITY_ONLY: &str = "Robinhood Legend's chain takes equity underlyings";
/// An option trades ask for a contract outside the chain's target.
pub(crate) const NOT_SHOWING: &str = "Robinhood Legend's chain is not showing this contract";
/// A future's statistics or a dated future's book asked while chart 1's main is no symbol: each rides that main alone.
pub(crate) const NOT_CHARTED: &str = "Robinhood Legend's chart is not showing this future";
/// A contract in the chain's target whose `Trade` the page did not subscribe within 30 s: filtered or scrolled away.
pub(crate) const UNDRAWN: &str = "Robinhood Legend's chain is not drawing this contract's row";
/// An option's statistics hold whose contract's `Quote` rows did not arrive within 10 s of its open.
pub(crate) const UNVIEWED: &str =
    "This contract is not in the option chain's view on Robinhood Legend";

/// How long a symbol Legend's search does not list is refused before it is searched again: the window's longest retry
/// wait.
const UNLISTED: Duration = Duration::from_secs(300);

/// Legend's option chain as Taji steers it: an equity underlying and the expiry it opens, `None` for its nearest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChainTarget {
    pub(crate) underlying: String,
    pub(crate) expiry: Option<NaiveDate>,
}

impl ChainTarget {
    /// Whether the contract `spelled` as dxLink spells it (`.SPY261224C500`) is one of this target's.
    pub(crate) fn has(&self, spelled: &str) -> bool {
        let Some(rest) =
            (spelled.strip_prefix('.')).and_then(|s| s.strip_prefix(&*self.underlying))
        else {
            return false;
        };
        let (date, right) = rest.split_at_checked(6).unwrap_or_default();
        let dated = match self.expiry {
            Some(e) => date == format!("{:02}{:02}{:02}", e.year() % 100, e.month(), e.day()),
            None => date.len() == 6 && date.bytes().all(|b| b.is_ascii_digit()),
        };
        dated && right.starts_with(['C', 'P'])
    }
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
    /// The window's adds of this future's row to Taji's futures list missed.
    Missed,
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
            Cause::Missed => {
                Some("Robinhood Legend could not add this future's row to Taji's watchlist")
            }
        }
    }
}

/// Taji's widgets on Legend's one steer budget, as a refusal names them.
pub(crate) const CHART: &str = "chart";
pub(crate) const CHAIN: &str = "chain";
pub(crate) const SNAPSHOT: &str = "asset insights widget";
pub(crate) const SEARCH: &str = "futures search";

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
    chain: RwLock<Chain>,
    /// The option contracts, as dxLink spells them, whose statistics hold found them out of the chain's view.
    unviewed: RwLock<BTreeSet<String>>,
    future_rows: RwLock<FutureRows>,
    /// Each symbol Legend's search does not list, as the window's tap spells it, until it is searched again.
    unlisted: RwLock<HashMap<String, Instant>>,
}

/// Taji's futures list: the roots its rows carry (`/MNQ`) and the dated contracts refused (`/MNQH27`).
#[derive(Default)]
struct FutureRows {
    carried: BTreeSet<String>,
    refused: HashMap<String, Cause>,
}

/// The chain's held target, whether the page shows it, and the contracts in it the page does not draw.
#[derive(Default)]
struct Chain {
    target: Option<ChainTarget>,
    shown: bool,
    undrawn: BTreeSet<String>,
}

/// The window's refusals, which the source's `refuses` reads.
pub(crate) static REFUSALS: LazyLock<Refusals> = LazyLock::new(Refusals::default);

impl Refusals {
    /// What the chart holds per product, replacing any earlier chart entries.
    pub(crate) fn chart(&self, held: Vec<(DataProduct, String, Cause)>) {
        *self.chart.write().unwrap_or_else(PoisonError::into_inner) = held;
    }

    /// Legend's search answered without `symbol`, as the window's tap spells it: refused for [`UNLISTED`].
    pub(crate) fn unlist(&self, symbol: String) {
        (self
            .unlisted
            .write()
            .unwrap_or_else(PoisonError::into_inner))
        .insert(symbol, Instant::now() + UNLISTED);
    }

    /// The symbols refused now as Legend's search does not list them.
    pub(crate) fn unlisted(&self) -> BTreeSet<String> {
        let now = Instant::now();
        (self
            .unlisted
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .iter())
        .filter(|(_, until)| **until > now)
        .map(|(symbol, _)| symbol.clone())
        .collect()
    }

    /// The trades symbols Taji's watchlists cannot carry now, each with its cause; every other leaves.
    pub(crate) fn rows(&self, refused: impl IntoIterator<Item = (String, Cause)>) {
        let mut rows = self.rows.write().unwrap_or_else(PoisonError::into_inner);
        rows.clear();
        rows.extend(refused);
    }

    /// The chain's held target, whether the page shows it, and the contracts in it the page does not draw; apart from
    /// [`Refusals::rows`] and [`Refusals::chart`], so neither clears it.
    pub(crate) fn chain(
        &self,
        target: Option<ChainTarget>,
        shown: bool,
        undrawn: BTreeSet<String>,
    ) {
        *self.chain.write().unwrap_or_else(PoisonError::into_inner) = Chain {
            target,
            shown,
            undrawn,
        };
    }

    /// The option contract `spelled`'s statistics are refused until it comes into the chain's view.
    pub(crate) fn unviewed(&self, spelled: String) {
        (self
            .unviewed
            .write()
            .unwrap_or_else(PoisonError::into_inner))
        .insert(spelled);
    }

    /// The option contracts in the chain's view now, as dxLink spells them: their statistics are no longer refused.
    pub(crate) fn viewed(&self, in_view: &BTreeSet<String>) {
        (self
            .unviewed
            .write()
            .unwrap_or_else(PoisonError::into_inner))
        .retain(|c| !in_view.contains(c));
    }

    /// The roots Taji's futures list carries and the dated contracts it refuses, each with its cause; apart from
    /// [`Refusals::chart`] and [`Refusals::rows`], so neither clears it.
    pub(crate) fn future_rows(
        &self,
        carried: BTreeSet<String>,
        refused: impl IntoIterator<Item = (String, Cause)>,
    ) {
        *self
            .future_rows
            .write()
            .unwrap_or_else(PoisonError::into_inner) = FutureRows {
            carried,
            refused: refused.into_iter().collect(),
        };
    }

    /// Why a dated future's (`/MNQH27`) `product`, quotes or trades, is refused: chart 1's own while its main is
    /// that root ([`Refusals::why`]), else its row's cause, else a hidden window while no row carries its root.
    fn future_why(&self, product: DataProduct, symbol: &str) -> Option<String> {
        let root = format!("/{}", future_root(symbol.strip_prefix('/')?)?);
        let charted = (self
            .chart
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .iter())
        .any(|(p, s, cause)| *p == product && *cause == Cause::Held && *s == root);
        if charted {
            return self.why(product, symbol);
        }
        let rows = self
            .future_rows
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(cause) = rows.refused.get(symbol) {
            return cause.sentence().map(str::to_string);
        }
        if rows.carried.contains(&root) {
            return None;
        }
        let blocked = *self.blocked.read().unwrap_or_else(PoisonError::into_inner);
        (blocked == Some(Blocked::Hidden)).then(|| Blocked::Hidden.sentence(CHART, Instant::now()))
    }

    /// Why `ask` of `product` is refused: the first of its window symbols holding a cause, a trades symbol as its
    /// watchlist row is spelled, an option's as dxLink spells it, a dated future's quotes or trades as
    /// [`Refusals::future_why`] says, a future's statistics and a dated future's book as [`Refusals::main_why`] says,
    /// and an equity's statistics symbol the chain's underlying.
    pub(crate) fn refuses(&self, product: DataProduct, ask: &Get) -> Option<String> {
        ask.symbols.iter().find_map(|item| {
            let symbol = match (product, item) {
                (
                    DataProduct::Quotes | DataProduct::Trades,
                    Subject::Instrument(Instrument::Future { .. }),
                ) => return self.future_why(product, &format!("/{}", item.key())),
                (DataProduct::Statistics, Subject::Instrument(Instrument::Future { .. })) => {
                    return self.main_why(DataProduct::Quotes, &format!("/{}", item.key()));
                }
                (DataProduct::Statistics, Subject::Continuous { .. }) => {
                    return self.main_why(DataProduct::Quotes, &spell(item).ok()?);
                }
                (DataProduct::Depth, Subject::Instrument(Instrument::Future { .. })) => {
                    return self.main_why(DataProduct::Depth, &format!("/{}", item.key()));
                }
                (DataProduct::Trades, _) => spell_row(item).ok()?,
                (
                    DataProduct::Statistics,
                    Subject::Instrument(Instrument::Equity { .. } | Instrument::Option { .. }),
                ) => spell(item).ok()?,
                (DataProduct::Statistics, _) => return None,
                _ => windowed(item).then(|| spell(item).ok()).flatten()?,
            };
            self.why(product, &symbol)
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

    /// Why `symbol`'s `product` is refused: Legend's search not listing it, its own cause, else a blocked steer to any steered symbol not held, else
    /// another symbol held for that product.
    pub(crate) fn why(&self, product: DataProduct, symbol: &str) -> Option<String> {
        let option = matches!(product, DataProduct::Trades | DataProduct::Statistics)
            && symbol.starts_with('.');
        let searched = product == DataProduct::Statistics || chart_steered(product, symbol);
        let until = (self.unlisted.read().unwrap_or_else(PoisonError::into_inner))
            .get(symbol)
            .copied();
        if searched && until.is_some_and(|until| until > Instant::now()) {
            return Some(unlisted(symbol));
        }
        if option || product == DataProduct::Statistics {
            let unviewed = || {
                (option && product == DataProduct::Statistics)
                    && (self.unviewed.read().unwrap_or_else(PoisonError::into_inner))
                        .contains(symbol)
            };
            return (self.chain_why(option, symbol))
                .or_else(|| unviewed().then(|| UNVIEWED.into()));
        }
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
            (*cause == Cause::Held && *p == product && !yields(*p, held, symbol))
                .then(|| showing(CHART, held))
        })
    }

    /// Why a future (`/MESH27`, or a continuous `/MES`) is refused what rides chart 1's main alone, held for `product`:
    /// its statistics (held as its quotes), which steer none, and a dated contract's book, which no list row carries.
    /// The main's root or the front contract its button shows is served; any other future is refused naming the main,
    /// and every future while chart 1 holds no main.
    pub(crate) fn main_why(&self, product: DataProduct, symbol: &str) -> Option<String> {
        let chart = self.chart.read().unwrap_or_else(PoisonError::into_inner);
        let mut held =
            (chart.iter()).filter(|(p, _, cause)| *p != DataProduct::Bars && *cause == Cause::Held);
        if (held.clone()).any(|(p, s, _)| *p == product && s == symbol) {
            return None;
        }
        // Chart 1's main is its first held entry.
        Some(
            held.next()
                .map_or_else(|| NOT_CHARTED.into(), |(_, main, _)| showing(CHART, main)),
        )
    }

    /// Why an option contract's trades or statistics (`option`) or an underlying's statistics are refused: a contract
    /// outside the chain's target, or in it but not drawn; an underlying other than the target's; else a blocked steer
    /// while the page does not show the target yet, or there is none.
    fn chain_why(&self, option: bool, symbol: &str) -> Option<String> {
        let chain = self.chain.read().unwrap_or_else(PoisonError::into_inner);
        match &chain.target {
            Some(t) if option && !t.has(symbol) => return Some(NOT_SHOWING.into()),
            Some(t) if !option && t.underlying != symbol => {
                return Some(showing(CHAIN, &t.underlying));
            }
            Some(_) if chain.undrawn.contains(symbol) => return Some(UNDRAWN.into()),
            Some(_) if chain.shown => return None,
            None if option => return Some(NOT_SHOWING.into()),
            _ => {}
        }
        let blocked = *self.blocked.read().unwrap_or_else(PoisonError::into_inner);
        blocked.map(|b| b.sentence(CHAIN, Instant::now()))
    }
}

/// A symbol Legend's search does not list, a pair as the person spells it, not the tap's `BTC/USD:CXBITS`.
pub(crate) fn unlisted(symbol: &str) -> String {
    let shown = symbol.split(':').next().unwrap_or(symbol);
    format!("Robinhood Legend does not list {shown}")
}

/// Legend's `widget` held on `held` for another pane, a pair as the person spells it, not the tap's `BTC/USD:CXBITS`.
fn showing(widget: &str, held: &str) -> String {
    let shown = held.split(':').next().unwrap_or(held);
    format!("Robinhood Legend's {widget} is showing {shown} for another pane")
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
        let r = refusals();
        assert_eq!(
            r.why(DataProduct::Bars, "BTC/USD:CXBITS").as_deref(),
            Some("Robinhood Legend's chart is showing /MES for another pane")
        );
        assert_eq!(r.why(DataProduct::Bars, "/MES"), None);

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

    fn dec24() -> Option<NaiveDate> {
        NaiveDate::from_ymd_opt(2026, 12, 24)
    }

    fn spy(expiry: Option<NaiveDate>) -> Option<ChainTarget> {
        Some(ChainTarget {
            underlying: "SPY".into(),
            expiry,
        })
    }

    fn ask(product: DataProduct, symbol: &str) -> Get {
        Get {
            product,
            provider: None,
            class: None,
            symbols: vec![symbol.parse().unwrap()],
            timeframe: None,
            adjustment: None,
            session: None,
            words: std::collections::BTreeMap::new(),
            limit: None,
            from: None,
            to: 0,
            at: None,
        }
    }

    #[test]
    fn a_statistics_ask_is_refused_only_for_another_equity_than_the_chain_shows() {
        let r = Refusals::default();
        let stats =
            |item: &str| r.refuses(DataProduct::Statistics, &ask(DataProduct::Statistics, item));
        let shows_spy = Some("Robinhood Legend's chain is showing SPY for another pane");
        r.chain(spy(dec24()), true, BTreeSet::new());
        for other in ["index:$SPX", "crypto:BTC/USD"] {
            assert_eq!(stats(other), None, "{other} is not the chain's to refuse");
        }
        assert_eq!(stats("equity:QQQ").as_deref(), shows_spy);
        assert_eq!(stats("equity:SPY"), None);
        r.chain(spy(None), false, BTreeSet::new());
        assert_eq!(
            stats("equity:QQQ").as_deref(),
            shows_spy,
            "a statistics target not yet shown is held too"
        );
        r.chain(None, false, BTreeSet::new());
        assert_eq!(stats("equity:QQQ"), None, "none held");
    }

    /// A future's summary and a dated future's book are chart 1's main's, its root or the front contract the button
    /// shows, and never steer: any other future is refused naming the main, one whose root a futures row carries too,
    /// and every one while chart 1 holds none, hidden or not.
    #[test]
    fn a_futures_summary_and_a_dated_futures_book_ride_chart_1s_main_alone() {
        let on = |product, symbol: &str, cause| (product, symbol.to_string(), cause);
        for (product, chart, served) in [
            (
                DataProduct::Statistics,
                vec![
                    on(DataProduct::Bars, "/MNQ", Cause::Carried),
                    on(DataProduct::Quotes, "/MES", Cause::Held),
                    on(DataProduct::Quotes, "/MESH27", Cause::Held),
                    on(DataProduct::Trades, "/MES", Cause::Held),
                    on(DataProduct::Depth, "/MES", Cause::Held),
                ],
                &["future:MESH27", "continuous:@MES"][..],
            ),
            (
                DataProduct::Depth,
                vec![
                    on(DataProduct::Quotes, "/MES", Cause::Held),
                    on(DataProduct::Quotes, "/MESH27", Cause::Held),
                    on(DataProduct::Depth, "/MES", Cause::Held),
                    on(DataProduct::Depth, "/MESH27", Cause::Held),
                ],
                &["future:MESH27"][..],
            ),
        ] {
            let r = Refusals::default();
            let why = |item: &str| r.refuses(product, &ask(product, item));
            for &item in served {
                assert_eq!(
                    why(item).as_deref(),
                    Some(NOT_CHARTED),
                    "{product:?} {item}"
                );
            }
            let other = Some("Robinhood Legend's chart is showing /MES for another pane");
            for (blocked, row) in [(None, Some("/MNQ")), (Some(Blocked::Hidden), None)] {
                r.chart(chart.clone());
                r.block(blocked);
                r.future_rows(row.map(str::to_string).into_iter().collect(), []);
                for &item in served {
                    assert_eq!(why(item), None, "{product:?} {item}, {blocked:?}");
                }
                assert_eq!(
                    why("future:MESM27").as_deref(),
                    other,
                    "{product:?}: a back month, {blocked:?}"
                );
                assert_eq!(
                    why("future:MNQH27").as_deref(),
                    other,
                    "{product:?}: a root a comparison or a futures row carries, {blocked:?}"
                );
                r.chart(vec![on(DataProduct::Depth, "AAPL", Cause::Held)]);
                assert_eq!(
                    why("future:MESH27").as_deref(),
                    Some("Robinhood Legend's chart is showing AAPL for another pane"),
                    "{product:?}, {blocked:?}"
                );
            }
        }
    }

    /// An option's trades and its summary are the chain's: refused outside its target, or in it but not drawn, and a
    /// ready tick, which writes the watchlists' and the chart's entries, changes neither.
    #[test]
    fn a_contract_outside_the_chains_target_or_not_drawn_is_refused_its_trades_and_summary() {
        let call = "option:SPY261224C00500000";
        let qqq = "option:QQQ261224C00500000";
        let (undrawn_call, undrawn_put) = (Some(".SPY261224C500"), Some(".SPY261224P500"));
        for (case, target, undrawn, contract, want) in [
            ("no target", None, None, call, Some(NOT_SHOWING)),
            ("in the target", spy(dec24()), None, call, None),
            (
                "a put of it",
                spy(dec24()),
                None,
                "option:SPY261224P00495500",
                None,
            ),
            (
                "another expiry",
                spy(dec24()),
                None,
                "option:SPY261231C00500000",
                Some(NOT_SHOWING),
            ),
            (
                "another underlying",
                spy(dec24()),
                None,
                qqq,
                Some(NOT_SHOWING),
            ),
            (
                "an underlying the target's begins",
                spy(dec24()),
                None,
                "option:SPYG261224C00050000",
                Some(NOT_SHOWING),
            ),
            (
                "another root the target's begins",
                spy(dec24()),
                None,
                "option:SPXW261224C05000000",
                Some(NOT_SHOWING),
            ),
            (
                "the nearest expiry, whichever",
                spy(None),
                None,
                "option:SPY261231C00500000",
                None,
            ),
            (
                "another underlying than the nearest's",
                spy(None),
                None,
                qqq,
                Some(NOT_SHOWING),
            ),
            (
                "the call not drawn",
                spy(dec24()),
                undrawn_call,
                call,
                Some(UNDRAWN),
            ),
            (
                "beside a call not drawn",
                spy(dec24()),
                undrawn_call,
                "option:SPY261224C00505000",
                None,
            ),
            (
                "another underlying, a call not drawn",
                spy(dec24()),
                undrawn_call,
                qqq,
                Some(NOT_SHOWING),
            ),
            (
                "the put not drawn",
                spy(dec24()),
                undrawn_put,
                "option:SPY261224P00500000",
                Some(UNDRAWN),
            ),
            (
                "the call of a put not drawn",
                spy(dec24()),
                undrawn_put,
                call,
                None,
            ),
            (
                "another underlying, a put not drawn",
                spy(dec24()),
                undrawn_put,
                qqq,
                Some(NOT_SHOWING),
            ),
        ] {
            for product in [DataProduct::Trades, DataProduct::Statistics] {
                let r = Refusals::default();
                let undrawn = undrawn.map(str::to_string).into_iter().collect();
                r.chain(target.clone(), target.is_some(), undrawn);
                let why = || r.refuses(product, &ask(product, contract));
                assert_eq!(why().as_deref(), want, "{product:?}: {case}");
                r.rows([("AAPL".to_string(), Cause::NoRoom)]);
                r.chart(vec![(DataProduct::Bars, "/MES".into(), Cause::Held)]);
                r.rows([]);
                assert_eq!(
                    why().as_deref(),
                    want,
                    "{product:?}: {case}, after a ready tick"
                );
            }
        }
        let r = Refusals::default();
        r.chain(spy(None), true, BTreeSet::new());
        let aapl = ask(DataProduct::Trades, "equity:AAPL");
        assert_eq!(r.refuses(DataProduct::Trades, &aapl), None, "a watchlist's");
    }

    #[test]
    fn a_blocked_window_refuses_the_chains_asks_that_need_a_steer() {
        let r = Refusals::default();
        r.block(Some(Blocked::Hidden));
        let hidden = Some("Robinhood Legend is hidden and cannot switch symbols");
        let spy_stats = ask(DataProduct::Statistics, "equity:SPY");
        assert_eq!(
            r.refuses(DataProduct::Statistics, &spy_stats).as_deref(),
            hidden,
            "no target: it would steer"
        );
        r.chain(spy(dec24()), false, BTreeSet::new());
        assert_eq!(
            r.refuses(DataProduct::Statistics, &spy_stats).as_deref(),
            hidden,
            "its target not shown yet"
        );
        assert_eq!(
            r.why(DataProduct::Trades, ".SPY261224C500").as_deref(),
            hidden
        );
        r.chain(spy(dec24()), true, BTreeSet::new());
        assert_eq!(
            r.refuses(DataProduct::Statistics, &spy_stats),
            None,
            "shown"
        );
        assert_eq!(r.why(DataProduct::Trades, ".SPY261224C500"), None);
        // A chain the widget does not show is the MCP's: never refused here.
        let mut chain = ask(DataProduct::Chains, "equity:QQQ");
        chain.words.insert("expiry".into(), "2026-12-24".into());
        assert_eq!(r.refuses(DataProduct::Chains, &chain), None);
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
