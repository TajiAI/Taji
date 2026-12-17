//! Kraken (`kraken`): live crypto `depth` and `trades` off its public socket,
//! one socket per ask ([`crate::stream`]), and a span of past `trades` off its
//! REST ([`crate::rest`]). No key.

use serde_json::{Value, json};
use taji_plugin::Cx;
use taji_plugin::vendor::brokerage::data_request::{CostClass, ProviderCap};
use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass};
use taji_plugin::vendor::{
    BookScope, Facts, Plan, Seat, Seated, Source, Span, TickAsk, TickTx, Unit, VendorError, ticks,
};
use tokio::task::AbortHandle;

/// Kraken's bars row: none, so the walk never asks it.
static CAP: ProviderCap = ProviderCap {
    classes: &[],
    intervals: &[],
    first: &[],
    narrowed: &[],
    depth: &[],
    adjustments: &[],
    volumeless: &[],
    cost: CostClass::Free,
    rate_per_min: 0,
    native: &[],
    clip_s: &[],
    basisless: false,
    forms_day: false,
};

/// What Kraken declares: its book is 1,000 levels a side and no venue MIC.
pub static FACTS: Facts = Facts {
    id: crate::ID,
    seat: Seat::Keyless,
    reads: &[
        (InstrumentClass::Crypto, DataProduct::Depth, Span::Live),
        (InstrumentClass::Crypto, DataProduct::Trades, Span::Live),
        (InstrumentClass::Crypto, DataProduct::Trades, Span::History),
    ],
    fills: &[
        (
            InstrumentClass::Crypto,
            DataProduct::Depth,
            &["side", "price", "size"],
        ),
        (
            InstrumentClass::Crypto,
            DataProduct::Trades,
            &["size", "aggressor"],
        ),
    ],
    book: &[(
        InstrumentClass::Crypto,
        BookScope {
            levels: Some(crate::LEVELS as u16),
            venues: None,
        },
    )],
    bars_cap: Some(&CAP),
    offer: Some(&crate::offer::OFFER),
    ..Facts::NONE
};

/// Kraken's public feed.
#[derive(Default)]
pub struct Kraken;

#[taji_plugin::async_trait]
impl Source for Kraken {
    fn facts(&self) -> &'static Facts {
        &FACTS
    }

    /// Keyless and streams per ask: seated with neither half.
    fn seat(&self, _cx: &Cx) -> Option<Seated> {
        Some(Seated {
            history: None,
            live: None,
            kept: true,
        })
    }

    /// No key, so no plan to learn.
    async fn probe(&self, _cx: &Cx) -> Option<Plan> {
        None
    }

    /// A crypto `trades` span off the REST, at most [`crate::rest::CAP`] prints.
    async fn read(&self, cx: &Cx, ask: &Unit) -> Result<Value, VendorError> {
        let (InstrumentClass::Crypto, DataProduct::Trades) = (ask.class, ask.product) else {
            return Err(VendorError::NoSource(ask.product.wire().to_string()));
        };
        let (Some(symbol), Some(from), Some(to)) = (ask.symbol(), ask.from, ask.to) else {
            return Err(VendorError::Ask(
                "a symbol, from and to are required".into(),
            ));
        };
        let (prints, clamped) = cx
            .call(crate::rest::shared().trades(&symbol, from, to))
            .await?;
        let of = (symbol.as_str(), ask.class, crate::provider());
        let rows = ticks::span_rows(of, ask.product, prints.into_iter().map(Some));
        Ok(json!({ "rows": rows, "clamped": clamped }))
    }

    fn open_ticks(&self, cx: &Cx, ask: &TickAsk, tx: TickTx) -> Result<AbortHandle, VendorError> {
        if ask.class != InstrumentClass::Crypto
            || !matches!(ask.product, DataProduct::Depth | DataProduct::Trades)
        {
            return Err(VendorError::NoSource(format!(
                "kraken streams no {} of {}",
                ask.product.wire(),
                ask.class.wire()
            )));
        }
        Ok(cx.spawn(crate::stream::run(ask.product, ask.symbol(), tx)))
    }
}

/// `rows`' filled columns held to [`FACTS`].
#[cfg(test)]
pub(crate) fn assert_fills(
    class: InstrumentClass,
    product: DataProduct,
    filled: impl IntoIterator<Item = &'static str>,
) {
    taji_plugin::vendor::assert_fills(&FACTS, class, product, filled);
}
