//! Why the window refuses an ask its plan grants, so routing passes Robinhood over for that ask alone: a
//! process-wide set, since [`crate::source::FACTS`]' `refuses` is a `fn` with no source in hand. The seated window
//! stream writes it as its holds change; an entry leaves when its cause clears. The window task writes what blocks a
//! steer, so a ready window streams the symbol it holds and refuses only asks for another. The ready tick writes the
//! trades symbols Taji's watchlists have no room for or do not draw ([`Refusals::rows`]), each refused itself.

use std::collections::HashMap;
use std::sync::{LazyLock, PoisonError, RwLock};
use std::time::Duration;

use taji_plugin::vendor::brokerage::{DataProduct, Get};
use tokio::time::Instant;

use super::stream::{spell, spell_row, windowed};

/// Why one `(product, symbol)` entry refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cause {
    /// The chart shows this symbol for a pane, so it refuses every other one; the first held wins.
    Held,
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
            Cause::Held => None,
            Cause::NoRoom => Some("Taji's Robinhood watchlists are full"),
            Cause::Refused => Some("Robinhood refused to add this symbol to Taji's watchlists"),
            Cause::Unrendered => {
                Some("Robinhood Legend's watchlist is not drawing this symbol's row")
            }
        }
    }
}

/// Why the ready window cannot steer its chart to a new symbol.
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
    /// Its refusal, read `now`.
    fn sentence(self, now: Instant) -> String {
        match self {
            Blocked::Hidden => "Robinhood Legend is hidden and cannot switch symbols".into(),
            Blocked::Capped { cap, until } => {
                let (steers, _) = cap.limit();
                let span = match cap {
                    Cap::Minute => "a minute",
                    Cap::Day => "24 hours",
                };
                format!(
                    "Robinhood Legend switched symbols {steers} times in {span}, Taji's cap; it can switch again in {}",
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

/// Each entry, keyed by its product and the symbol as the window's tap spells it, and what blocks a steer.
#[derive(Default)]
pub(crate) struct Refusals {
    set: RwLock<HashMap<(DataProduct, String), Cause>>,
    blocked: RwLock<Option<Blocked>>,
}

/// The window's refusals, which the source's `refuses` reads.
pub(crate) static REFUSALS: LazyLock<Refusals> = LazyLock::new(Refusals::default);

impl Refusals {
    /// The chart holds `symbol`'s bars.
    pub(crate) fn hold(&self, symbol: &str) {
        let mut set = self.set.write().unwrap_or_else(PoisonError::into_inner);
        set.insert((DataProduct::Bars, symbol.to_owned()), Cause::Held);
    }

    /// The chart holds `symbol`'s bars no more.
    pub(crate) fn release(&self, symbol: &str) {
        let mut set = self.set.write().unwrap_or_else(PoisonError::into_inner);
        set.remove(&(DataProduct::Bars, symbol.to_owned()));
    }

    /// The trades symbols Taji's watchlists cannot carry now, each with its cause; every other leaves.
    pub(crate) fn rows(&self, refused: impl IntoIterator<Item = (String, Cause)>) {
        let mut set = self.set.write().unwrap_or_else(PoisonError::into_inner);
        set.retain(|(p, _), _| *p != DataProduct::Trades);
        set.extend(
            refused
                .into_iter()
                .map(|(s, c)| ((DataProduct::Trades, s), c)),
        );
    }

    /// What blocks a steer now, `None` once nothing does.
    pub(crate) fn block(&self, blocked: Option<Blocked>) {
        *self.blocked.write().unwrap_or_else(PoisonError::into_inner) = blocked;
    }

    /// Why `symbol`'s `product` is refused: its own cause, else a blocked steer to any bars symbol not held, else
    /// another symbol held.
    pub(crate) fn why(&self, product: DataProduct, symbol: &str) -> Option<String> {
        let set = self.set.read().unwrap_or_else(PoisonError::into_inner);
        if let Some(cause) = set.get(&(product, symbol.to_owned())) {
            return cause.sentence().map(str::to_string);
        }
        let blocked = *self.blocked.read().unwrap_or_else(PoisonError::into_inner);
        // Only bars are steered.
        if let Some(blocked) = blocked.filter(|_| product == DataProduct::Bars) {
            return Some(blocked.sentence(Instant::now()));
        }
        set.iter().find_map(|((p, held), cause)| {
            (*cause == Cause::Held && *p == product).then(|| {
                // A pair as the person spells it, not the tap's `BTC/USD:CXBITS`.
                let shown = held.split(':').next().unwrap_or(held);
                format!("Robinhood Legend's chart is showing {shown} for another pane")
            })
        })
    }
}

/// Why the window refuses `ask` of `product`: the first of its window symbols [`REFUSALS`] holds a cause for, a trades
/// symbol as its watchlist row is spelled.
pub(crate) fn refuses(product: DataProduct, ask: &Get) -> Option<String> {
    (ask.symbols.iter())
        .filter_map(|item| match product {
            DataProduct::Trades => spell_row(item).ok(),
            _ => windowed(item).then(|| spell(item).ok()).flatten(),
        })
        .find_map(|symbol| REFUSALS.why(product, &symbol))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refusals() -> Refusals {
        let r = Refusals::default();
        r.hold("/MES");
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
        assert_eq!(
            r.why(DataProduct::Bars, "/MES").as_deref(),
            hidden,
            "none held"
        );
        assert_eq!(r.why(DataProduct::Quotes, "/MES"), None, "not steered");
        r.hold("/MES");
        assert_eq!(r.why(DataProduct::Bars, "/MES"), None, "held");
        assert_eq!(
            r.why(DataProduct::Bars, "BTC/USD:CXBITS").as_deref(),
            hidden,
            "over another held"
        );
        r.release("/MES");
        r.block(None);
        assert_eq!(r.why(DataProduct::Bars, "/MES"), None, "visible");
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
                "Robinhood Legend switched symbols 20 times in a minute, Taji's cap; it can switch again in 40 s"
            )
        );
        r.block(Some(Blocked::Capped {
            cap: Cap::Day,
            until: now + Duration::from_secs(3 * 3600 + 4 * 60 + 1),
        }));
        assert_eq!(
            r.why(DataProduct::Bars, "/MES").as_deref(),
            Some(
                "Robinhood Legend switched symbols 1000 times in 24 hours, Taji's cap; it can switch again in 3 h 5 min"
            )
        );
    }
}
