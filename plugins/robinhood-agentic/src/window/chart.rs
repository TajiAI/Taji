//! Pure chooser for one of Robinhood Legend's chart widgets: which symbol holds its main, which bars symbols ride its
//! comparisons (<= 9, LRU), and what [`super::refusals::Refusals`] refuses per product. No I/O and no clock.
//! [`super::charts::Charts`] places each hold on one of Taji's charts.

use std::collections::BTreeSet;

use taji_plugin::vendor::brokerage::DataProduct;
use taji_plugin::vendor::brokerage::data_request::{future_root, is_dated_future};

use super::refusals::Cause;

pub(crate) const MAX_COMPARISONS: usize = 9;
const RESIDENT_MS: u64 = 60_000;

/// One chart action the ready tick runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Steer {
    Main(String),
    Compare(String),
    Uncompare(String),
}

/// Every hold the window stream currently carries for the charts, plus chart 1's button's front contract if read.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct ChartHolds {
    pub(crate) future_quotes: BTreeSet<String>,
    pub(crate) future_trades: BTreeSet<String>,
    pub(crate) future_depth: BTreeSet<String>,
    pub(crate) bars: BTreeSet<String>,
    pub(crate) crypto_depth: BTreeSet<String>,
    pub(crate) equity_depth: BTreeSet<String>,
    /// The bars needs of a history read at another interval than 1m, which a chart no live hold rides takes.
    pub(crate) reads: BTreeSet<String>,
    /// An equity whose daily implied volatility history is asked, a read like `reads`: the last its chart is steered
    /// to.
    pub(crate) implied: BTreeSet<String>,
    /// The dated front contract (`/MESH27`) currently read off the chart's symbol button, if any.
    pub(crate) front_contract: Option<String>,
}

impl ChartHolds {
    /// These but the holds of `symbols`.
    pub(crate) fn without(mut self, symbols: &BTreeSet<String>) -> Self {
        for held in [
            &mut self.future_quotes,
            &mut self.future_trades,
            &mut self.future_depth,
            &mut self.bars,
            &mut self.crypto_depth,
            &mut self.equity_depth,
            &mut self.reads,
            &mut self.implied,
        ] {
            held.retain(|symbol| !symbols.contains(symbol));
        }
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Comparison {
    symbol: String,
    added_ms: u64,
    last_used_ms: u64,
}

/// Chooses the chart's main and comparison symbols over ready ticks.
#[derive(Debug, Default)]
pub(crate) struct Chart {
    main: Option<String>,
    comparisons: Vec<Comparison>,
    refused: Vec<(DataProduct, String, Cause)>,
    /// The comparison the last `Uncompare` took, put back if that step missed.
    uncompared: Option<Comparison>,
}

impl Chart {
    /// The next chart steer for `holds` at `now_ms`, updating `refused()`.
    pub(crate) fn want(&mut self, holds: &ChartHolds, now_ms: u64) -> Option<Steer> {
        for comp in &mut self.comparisons {
            if holds.bars.contains(&comp.symbol) {
                comp.last_used_ms = now_ms;
            }
        }

        if let Some(main) = &self.main
            && !main_kept(main, holds)
        {
            self.main = None;
        }

        if self.main.is_none()
            && let Some(target) = self.pick_main(holds)
        {
            if let Some(pos) = self.comparisons.iter().position(|c| c.symbol == target) {
                self.uncompared = Some(self.comparisons.remove(pos));
                self.refused = self.compute_refused(holds, now_ms);
                return Some(Steer::Uncompare(target));
            }
            self.main = Some(target.clone());
            self.refused = self.compute_refused(holds, now_ms);
            return Some(Steer::Main(target));
        }

        if let Some(new_bar) = holds
            .bars
            .iter()
            .find(|sym| {
                self.main.as_deref() != Some(sym.as_str())
                    && !self.comparisons.iter().any(|c| &c.symbol == *sym)
            })
            .cloned()
        {
            if self.comparisons.len() < MAX_COMPARISONS {
                self.comparisons.push(Comparison {
                    symbol: new_bar.clone(),
                    added_ms: now_ms,
                    last_used_ms: now_ms,
                });
                self.refused = self.compute_refused(holds, now_ms);
                return Some(Steer::Compare(new_bar));
            }
            if let Some(pos) = self.evictable(&holds.bars, now_ms) {
                let victim = self.comparisons.remove(pos);
                self.uncompared = Some(victim.clone());
                let victim = victim.symbol;
                self.refused = self.compute_refused(holds, now_ms);
                return Some(Steer::Uncompare(victim));
            }
        }

        self.refused = self.compute_refused(holds, now_ms);
        None
    }

    /// The symbol the chart's main shows, once chosen.
    pub(crate) fn main(&self) -> Option<&str> {
        self.main.as_deref()
    }

    /// `step`, which [`Chart::want`] returned, did not land: a comparison it added or took is undone, so the next
    /// want asks it again. A main stays chosen: the ready tick steers to it until the chart shows it.
    pub(crate) fn missed(&mut self, step: &Steer) {
        match step {
            Steer::Main(_) => {}
            Steer::Compare(symbol) => self.comparisons.retain(|c| c.symbol != *symbol),
            Steer::Uncompare(symbol) => {
                if let Some(c) = self.uncompared.take().filter(|c| c.symbol == *symbol) {
                    self.comparisons.push(c);
                }
            }
        }
    }

    /// Takes `symbol`, which the page already lists as a comparison: the layout saves them, so one outlives the run
    /// that added it.
    pub(crate) fn adopt(&mut self, symbol: String, now_ms: u64) {
        if self.comparisons.len() < MAX_COMPARISONS && !self.carries(&symbol) {
            self.comparisons.push(Comparison {
                symbol,
                added_ms: now_ms,
                last_used_ms: now_ms,
            });
        }
    }

    /// Whether `symbol` is its main or a comparison.
    pub(crate) fn carries(&self, symbol: &str) -> bool {
        self.main.as_deref() == Some(symbol) || self.comparisons.iter().any(|c| c.symbol == symbol)
    }

    /// Whether a live hold of `held` rides it: its main or a comparison.
    pub(crate) fn ridden(&self, held: &BTreeSet<String>) -> bool {
        held.iter().any(|symbol| self.carries(symbol))
    }

    /// The bars symbols it takes with no eviction: its main while none, and each comparison not yet added.
    pub(crate) fn free(&self) -> usize {
        usize::from(self.main.is_none()) + MAX_COMPARISONS - self.comparisons.len()
    }

    /// Whether a comparison nothing in `held` holds has been there 60 s, so a new bars symbol evicts it.
    pub(crate) fn evicts(&self, held: &BTreeSet<String>, now_ms: u64) -> bool {
        self.evictable(held, now_ms).is_some()
    }

    /// What [`super::refusals::Refusals::chart`] needs for the current chart state.
    pub(crate) fn refused(&self) -> Vec<(DataProduct, String, Cause)> {
        self.refused.clone()
    }

    fn pick_main(&self, holds: &ChartHolds) -> Option<String> {
        if let Some(root) = first_future_root(holds) {
            return Some(root);
        }
        if let Some(bar) = holds
            .bars
            .iter()
            .find(|sym| !self.comparisons.iter().any(|c| &c.symbol == *sym))
            .or_else(|| holds.bars.iter().next())
        {
            return Some(bar.clone());
        }
        if let Some(crypto) = holds.crypto_depth.iter().next() {
            return Some(crypto.clone());
        }
        (holds.equity_depth.iter().next())
            .or_else(|| holds.implied.iter().next())
            .cloned()
    }

    fn evictable(&self, held: &BTreeSet<String>, now_ms: u64) -> Option<usize> {
        self.comparisons
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                !held.contains(&c.symbol) && now_ms >= c.added_ms.saturating_add(RESIDENT_MS)
            })
            .min_by_key(|(_, c)| (c.last_used_ms, c.added_ms, c.symbol.as_str()))
            .map(|(idx, _)| idx)
    }

    fn compute_refused(
        &self,
        holds: &ChartHolds,
        now_ms: u64,
    ) -> Vec<(DataProduct, String, Cause)> {
        let Some(main) = &self.main else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let bars_full =
            self.comparisons.len() >= MAX_COMPARISONS && !self.evicts(&holds.bars, now_ms);

        if is_equity(main) {
            out.push((DataProduct::Depth, main.clone(), Cause::Held));
        } else {
            let front = holds.front_contract.as_deref().filter(|fc| {
                is_future(main) && future_parts(fc).is_some_and(|(r, d)| d && r == *main)
            });
            for product in [DataProduct::Quotes, DataProduct::Trades, DataProduct::Depth] {
                out.push((product, main.clone(), Cause::Held));
                if let Some(fc) = front {
                    out.push((product, fc.to_string(), Cause::Held));
                }
            }
        }

        // Every resident bars symbol streams on; only a full chart names its main to another.
        let bars = if bars_full {
            Cause::Held
        } else {
            Cause::Carried
        };
        for symbol in std::iter::once(main).chain(self.comparisons.iter().map(|c| &c.symbol)) {
            out.push((DataProduct::Bars, symbol.clone(), bars));
        }
        out
    }
}

fn is_future(symbol: &str) -> bool {
    symbol.starts_with('/')
}

fn is_crypto(symbol: &str) -> bool {
    !symbol.starts_with('/') && symbol.contains('/')
}

fn is_equity(symbol: &str) -> bool {
    !symbol.contains('/')
}

/// If `symbol` is a future, returns `(root, is_dated)`: `/MES` -> `("/MES", false)`, `/MESH27` -> `("/MES", true)`.
fn future_parts(symbol: &str) -> Option<(String, bool)> {
    let bare = symbol.strip_prefix('/')?;
    if is_dated_future(bare) {
        let root = future_root(bare)?;
        Some((format!("/{root}"), true))
    } else if !bare.is_empty() {
        Some((symbol.to_string(), false))
    } else {
        None
    }
}

/// Whether a chart on `main`, its symbol button reading `button`, shows `symbol`'s book or is steered to it: a back month
/// of `main` is not, once the button reads which contract is its front.
pub(crate) fn shows_book(main: &str, button: Option<&str>, symbol: &str) -> bool {
    let Some((root, true)) = future_parts(symbol) else {
        return symbol == main;
    };
    let front = (button.and_then(future_parts)).is_some_and(|(r, dated)| dated && r == root);
    root == main && (!front || button == Some(symbol))
}

/// Whether `sym` matches the future `root` (`/MES`): continuous asks always match, dated asks match only when they
/// equal `front_contract`.
fn future_matches(sym: &str, root: &str, front_contract: Option<&str>) -> bool {
    match future_parts(sym) {
        Some((r, false)) => r == root,
        Some((r, true)) => r == root && front_contract == Some(sym),
        None => false,
    }
}

fn future_tick_holds(holds: &ChartHolds) -> impl Iterator<Item = &String> {
    holds
        .future_quotes
        .iter()
        .chain(&holds.future_trades)
        .chain(&holds.future_depth)
}

fn first_future_root(holds: &ChartHolds) -> Option<String> {
    let front = holds.front_contract.as_deref();
    future_tick_holds(holds).find_map(|sym| match future_parts(sym) {
        Some((root, false)) => Some(root),
        Some((root, true)) if front == Some(sym.as_str()) => Some(root),
        _ => None,
    })
}

fn main_kept(main: &str, holds: &ChartHolds) -> bool {
    if is_future(main) {
        let front = holds.front_contract.as_deref();
        return future_tick_holds(holds).any(|sym| future_matches(sym, main, front))
            || holds.bars.contains(main);
    }
    if is_crypto(main) {
        return holds.bars.contains(main) || holds.crypto_depth.contains(main);
    }
    // An equity main yields at once to a future quote, trade or depth hold only.
    first_future_root(holds).is_none()
        && (holds.equity_depth.contains(main) || holds.implied.contains(main))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::refusals::Refusals;

    fn set(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn main_priority_prefers_future_ticks_then_bars_then_crypto_depth_then_equity_depth() {
        let all = ChartHolds {
            future_quotes: set(&["/MES"]),
            bars: set(&["BTC/USD:CXBITS"]),
            crypto_depth: set(&["ETH/USD:CXBITS"]),
            equity_depth: set(&["AAPL"]),
            ..Default::default()
        };
        let mut c = Chart::default();
        assert_eq!(c.want(&all, 0), Some(Steer::Main("/MES".into())));

        let mut c = Chart::default();
        let no_ftick = ChartHolds {
            future_quotes: BTreeSet::new(),
            ..all.clone()
        };
        assert_eq!(
            c.want(&no_ftick, 0),
            Some(Steer::Main("BTC/USD:CXBITS".into()))
        );

        let mut c = Chart::default();
        let no_bars = ChartHolds {
            bars: BTreeSet::new(),
            ..no_ftick
        };
        assert_eq!(
            c.want(&no_bars, 0),
            Some(Steer::Main("ETH/USD:CXBITS".into()))
        );

        let mut c = Chart::default();
        let only_eq = ChartHolds {
            crypto_depth: BTreeSet::new(),
            ..no_bars
        };
        assert_eq!(c.want(&only_eq, 0), Some(Steer::Main("AAPL".into())));
    }

    #[test]
    fn an_equitys_implied_volatility_history_steers_the_chart_last() {
        let iv = ChartHolds {
            implied: set(&["SPY"]),
            ..Default::default()
        };
        let mut c = Chart::default();
        assert_eq!(c.want(&iv, 0), Some(Steer::Main("SPY".into())));

        let mut c = Chart::default();
        let depth = ChartHolds {
            equity_depth: set(&["AAPL"]),
            ..iv.clone()
        };
        assert_eq!(c.want(&depth, 0), Some(Steer::Main("AAPL".into())));

        // Kept while asked, and dropped for a future's quotes.
        let mut c = Chart::default();
        c.want(&iv, 0);
        assert_eq!(c.want(&iv, 1), None);
        assert_eq!(c.main(), Some("SPY"));
        let future = ChartHolds {
            future_quotes: set(&["/MES"]),
            ..iv
        };
        assert_eq!(c.want(&future, 2), Some(Steer::Main("/MES".into())));
    }

    #[test]
    fn first_held_wins_except_equity_depth_yields_only_to_future_ticks() {
        // Crypto depth main stays when future quotes arrive.
        let mut c = Chart::default();
        let crypto = ChartHolds {
            crypto_depth: set(&["BTC/USD:CXBITS"]),
            ..Default::default()
        };
        assert_eq!(
            c.want(&crypto, 0),
            Some(Steer::Main("BTC/USD:CXBITS".into()))
        );
        let with_fq = ChartHolds {
            future_quotes: set(&["/MES"]),
            ..crypto
        };
        assert_eq!(c.want(&with_fq, 1_000), None);

        // Equity depth main does NOT yield to crypto depth or bars (bars rides a comparison).
        let mut c = Chart::default();
        let mut holds = ChartHolds {
            equity_depth: set(&["AAPL"]),
            ..Default::default()
        };
        assert_eq!(c.want(&holds, 0), Some(Steer::Main("AAPL".into())));

        holds.crypto_depth = set(&["BTC/USD:CXBITS"]);
        assert_eq!(c.want(&holds, 1_000), None);
        let r = Refusals::default();
        r.chart(c.refused());
        assert_eq!(
            r.why(DataProduct::Depth, "BTC/USD:CXBITS").as_deref(),
            Some("Robinhood Legend's chart is showing AAPL for another pane")
        );
        assert_eq!(r.why(DataProduct::Depth, "/MES"), None);

        holds.bars = set(&["/MNQ"]);
        assert_eq!(c.want(&holds, 2_000), Some(Steer::Compare("/MNQ".into())));
        assert_eq!(c.main.as_deref(), Some("AAPL"));

        // Equity depth main DOES yield at once to future quote, trade or depth.
        for (fq, ft, fd, sym) in [
            (set(&["/MES"]), set(&[]), set(&[]), "/MES"),
            (set(&[]), set(&["/ES"]), set(&[]), "/ES"),
            (set(&[]), set(&[]), set(&["/NQ"]), "/NQ"),
        ] {
            let mut c = Chart::default();
            let mut h = ChartHolds {
                equity_depth: set(&["AAPL"]),
                ..Default::default()
            };
            assert_eq!(c.want(&h, 0), Some(Steer::Main("AAPL".into())));
            h.future_quotes = fq;
            h.future_trades = ft;
            h.future_depth = fd;
            assert_eq!(c.want(&h, 1_000), Some(Steer::Main(sym.into())));
        }
    }

    #[test]
    fn comparisons_cap_at_nine_and_evict_lru_unheld_resident_sixty_seconds() {
        let mut c = Chart::default();
        let mut holds = ChartHolds {
            bars: set(&["/M0"]),
            ..Default::default()
        };
        assert_eq!(c.want(&holds, 0), Some(Steer::Main("/M0".into())));

        let comps: Vec<String> = (1..=9).map(|i| format!("/C{i}")).collect();
        for (i, sym) in comps.iter().enumerate() {
            holds.bars.insert(sym.clone());
            let t = ((i + 1) as u64) * 1_000;
            assert_eq!(c.want(&holds, t), Some(Steer::Compare(sym.clone())));
        }
        assert_eq!(c.comparisons.len(), 9);

        // 10th bars pane when all 9 are held: refused, no steer.
        holds.bars.insert("/C10".into());
        assert_eq!(c.want(&holds, 15_000), None);
        let r = Refusals::default();
        r.chart(c.refused());
        assert_eq!(
            r.why(DataProduct::Bars, "/C10").as_deref(),
            Some("Robinhood Legend's chart is showing /M0 for another pane")
        );
        assert_eq!(r.why(DataProduct::Bars, "/C1"), None);

        // Drop /C2 at 20 s (last_used 15 s) and /C1 at 25 s (last_used 20 s).
        // /C1 was added at 1s, /C2 at 2s. At 50 s both are < 60 s resident, so neither can be evicted.
        holds.bars.remove("/C2");
        assert_eq!(c.want(&holds, 20_000), None);
        holds.bars.remove("/C1");
        assert_eq!(c.want(&holds, 25_000), None);
        assert_eq!(c.want(&holds, 50_000), None);

        // At 61 s, /C1 (added 1 s, last_used 20 s) is resident >= 60 s while /C2 (added 2 s) is 59 s: /C1 evicts.
        assert_eq!(c.want(&holds, 61_000), Some(Steer::Uncompare("/C1".into())));
        // Next tick adds /C10, filling the 9th slot while /C2 is only 59 s resident.
        assert_eq!(c.want(&holds, 61_000), Some(Steer::Compare("/C10".into())));
        let r = Refusals::default();
        r.chart(c.refused());
        assert_eq!(
            r.why(DataProduct::Bars, "/C11").as_deref(),
            Some("Robinhood Legend's chart is showing /M0 for another pane"),
            "/C2 is still < 60 s resident"
        );
        // At 62 s /C2 reaches 60 s residency and becomes evictable, so room returns.
        assert_eq!(c.want(&holds, 62_000), None);
        r.chart(c.refused());
        assert_eq!(r.why(DataProduct::Bars, "/C11"), None, "room again");

        // Now add /C11 with /C2 (added 2 s, last_used 15 s) vs /C3 dropped at 70 s (last_used 61 s).
        holds.bars.remove("/C3");
        assert_eq!(c.want(&holds, 70_000), None);
        holds.bars.insert("/C11".into());
        assert_eq!(
            c.want(&holds, 140_000),
            Some(Steer::Uncompare("/C2".into())),
            "LRU /C2 (last_used 15s) beats /C3 (last_used 61s)"
        );
        assert_eq!(c.want(&holds, 140_000), Some(Steer::Compare("/C11".into())));
    }

    #[test]
    fn a_hidden_window_serves_every_resident_comparison_and_names_the_main_only_when_full() {
        use crate::window::refusals::Blocked;

        let mut c = Chart::default();
        let mut holds = ChartHolds {
            bars: set(&["/M0"]),
            ..Default::default()
        };
        assert_eq!(c.want(&holds, 0), Some(Steer::Main("/M0".into())));
        holds.bars.insert("/C1".into());
        assert_eq!(c.want(&holds, 1_000), Some(Steer::Compare("/C1".into())));
        let r = Refusals::default();
        r.chart(c.refused());
        assert_eq!(r.why(DataProduct::Bars, "/C2"), None, "room for another");
        r.block(Some(Blocked::Hidden));
        let hidden = Some("Robinhood Legend is hidden and cannot switch symbols");
        assert_eq!(r.why(DataProduct::Bars, "/M0"), None, "the main streams on");
        assert_eq!(
            r.why(DataProduct::Bars, "/C1"),
            None,
            "a comparison streams on"
        );
        assert_eq!(r.why(DataProduct::Bars, "/C2").as_deref(), hidden);
    }

    #[test]
    fn a_missed_comparison_step_is_asked_again() {
        let mut c = Chart::default();
        let mut holds = ChartHolds {
            equity_depth: set(&["AAPL"]),
            ..Default::default()
        };
        assert_eq!(c.want(&holds, 0), Some(Steer::Main("AAPL".into())));
        holds.bars = set(&["/MES"]);
        let compare = c.want(&holds, 1_000).unwrap();
        assert_eq!(compare, Steer::Compare("/MES".into()));
        c.missed(&compare);
        assert_eq!(c.want(&holds, 2_000), Some(compare.clone()), "added again");

        holds.equity_depth.clear();
        let uncompare = c.want(&holds, 3_000).unwrap();
        assert_eq!(uncompare, Steer::Uncompare("/MES".into()));
        c.missed(&uncompare);
        assert_eq!(c.comparisons.len(), 1, "put back");
        assert_eq!(c.want(&holds, 4_000), Some(uncompare), "removed again");
        let main = c.want(&holds, 4_000).unwrap();
        assert_eq!(main, Steer::Main("/MES".into()));
        c.missed(&main);
        assert_eq!(c.main(), Some("/MES"), "a main stays chosen");
    }

    #[test]
    fn comparison_promoted_to_main_is_uncompared_first_then_steered() {
        let mut c = Chart::default();
        let mut holds = ChartHolds {
            equity_depth: set(&["AAPL"]),
            ..Default::default()
        };
        assert_eq!(c.want(&holds, 0), Some(Steer::Main("AAPL".into())));
        holds.bars = set(&["/MES"]);
        assert_eq!(c.want(&holds, 1_000), Some(Steer::Compare("/MES".into())));

        // Equity depth drops -> /MES promotes from comparison to main: Uncompare first, then Main.
        holds.equity_depth.clear();
        assert_eq!(c.want(&holds, 2_000), Some(Steer::Uncompare("/MES".into())));
        assert_eq!(c.want(&holds, 2_000), Some(Steer::Main("/MES".into())));
        assert_eq!(c.want(&holds, 2_000), None);

        // Also when yielding equity depth directly to a future quote on an already-compared symbol.
        let mut c = Chart::default();
        let mut holds = ChartHolds {
            equity_depth: set(&["AAPL"]),
            ..Default::default()
        };
        assert_eq!(c.want(&holds, 0), Some(Steer::Main("AAPL".into())));
        holds.bars = set(&["/MES"]);
        assert_eq!(c.want(&holds, 1_000), Some(Steer::Compare("/MES".into())));
        holds.future_quotes = set(&["/MES"]);
        assert_eq!(c.want(&holds, 2_000), Some(Steer::Uncompare("/MES".into())));
        assert_eq!(c.want(&holds, 2_000), Some(Steer::Main("/MES".into())));
    }

    #[test]
    fn future_main_matches_continuous_or_front_contract_and_refuses_back_month() {
        let mut c = Chart::default();
        let mut holds = ChartHolds {
            future_quotes: set(&["/MES"]),
            front_contract: Some("/MESH27".into()),
            ..Default::default()
        };
        assert_eq!(c.want(&holds, 0), Some(Steer::Main("/MES".into())));

        let r = Refusals::default();
        r.chart(c.refused());
        for p in [DataProduct::Quotes, DataProduct::Trades, DataProduct::Depth] {
            assert_eq!(r.why(p, "/MES"), None, "continuous {p:?}");
            assert_eq!(r.why(p, "/MESH27"), None, "front contract {p:?}");
            assert_eq!(
                r.why(p, "/MESM27").as_deref(),
                Some("Robinhood Legend's chart is showing /MES for another pane"),
                "back month {p:?}"
            );
            assert_eq!(
                r.why(p, "/MNQ").as_deref(),
                Some("Robinhood Legend's chart is showing /MES for another pane"),
                "other root {p:?}"
            );
        }

        // Dated front contract alone keeps /MES main.
        holds.future_quotes = set(&["/MESH27"]);
        assert_eq!(c.want(&holds, 1_000), None);
        assert_eq!(c.main.as_deref(), Some("/MES"));

        // Dated front contract drops; back month alone does NOT match and releases main.
        holds.future_quotes = set(&["/MESM27"]);
        assert_eq!(c.want(&holds, 2_000), None);
        assert_eq!(c.main, None);
        assert!(c.refused().is_empty());

        // Without front_contract, dated contract does not match even if same root.
        holds.future_quotes = set(&["/MES", "/MESH27"]);
        holds.front_contract = None;
        assert_eq!(c.want(&holds, 3_000), Some(Steer::Main("/MES".into())));
        r.chart(c.refused());
        assert_eq!(
            r.why(DataProduct::Quotes, "/MESH27").as_deref(),
            Some("Robinhood Legend's chart is showing /MES for another pane")
        );

        // Stale front_contract from another root never matches.
        holds.front_contract = Some("/ESH27".into());
        assert_eq!(c.want(&holds, 4_000), None);
        r.chart(c.refused());
        assert_eq!(
            r.why(DataProduct::Quotes, "/ESH27").as_deref(),
            Some("Robinhood Legend's chart is showing /MES for another pane")
        );
    }
}
