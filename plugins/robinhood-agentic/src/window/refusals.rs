//! Why the window refuses an ask its plan grants, so routing passes Robinhood over for that ask alone: a
//! process-wide set, since [`crate::source::FACTS`]' `refuses` is a `fn` with no source in hand. The seated window
//! stream writes it as its holds change; an entry leaves when its cause clears.

use std::collections::HashMap;
use std::sync::{LazyLock, PoisonError, RwLock};

use taji_plugin::vendor::brokerage::{DataProduct, Get};

use super::stream::{spell, windowed};

/// Why one `(product, symbol)` entry refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cause {
    /// The chart shows this symbol for a pane, so it refuses every other one; the first held wins.
    Held,
}

/// Each entry, keyed by its product and the symbol as the window's tap spells it.
#[derive(Default)]
pub(crate) struct Refusals(RwLock<HashMap<(DataProduct, String), Cause>>);

/// The window's refusals, which the source's `refuses` reads.
pub(crate) static REFUSALS: LazyLock<Refusals> = LazyLock::new(Refusals::default);

impl Refusals {
    /// The chart holds `symbol`'s bars.
    pub(crate) fn hold(&self, symbol: &str) {
        let mut set = self.0.write().unwrap_or_else(PoisonError::into_inner);
        set.insert((DataProduct::Bars, symbol.to_owned()), Cause::Held);
    }

    /// The chart holds `symbol`'s bars no more.
    pub(crate) fn release(&self, symbol: &str) {
        let mut set = self.0.write().unwrap_or_else(PoisonError::into_inner);
        set.remove(&(DataProduct::Bars, symbol.to_owned()));
    }

    /// Why `symbol`'s `product` is refused.
    fn why(&self, product: DataProduct, symbol: &str) -> Option<String> {
        let set = self.0.read().unwrap_or_else(PoisonError::into_inner);
        set.iter().find_map(|((p, held), cause)| match cause {
            Cause::Held => (*p == product && held != symbol).then(|| {
                // A pair as the person spells it, not the tap's `BTC/USD:CXBITS`.
                let shown = held.split(':').next().unwrap_or(held);
                format!("Robinhood Legend's chart is showing {shown} for another pane")
            }),
        })
    }
}

/// Why the window refuses `ask` of `product`: the first of its window symbols [`REFUSALS`] holds a cause for.
pub(crate) fn refuses(product: DataProduct, ask: &Get) -> Option<String> {
    (ask.symbols.iter())
        .filter(|item| windowed(item))
        .filter_map(|item| spell(item).ok())
        .find_map(|symbol| REFUSALS.why(product, &symbol))
}
