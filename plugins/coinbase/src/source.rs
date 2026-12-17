//! Coinbase (`coinbase`): a pair's live `depth`, its whole book, and `trades`, live off
//! the socket and history off the REST prints ([`crate::rest`]), keyless.

use serde_json::{Value, json};
use taji_plugin::Cx;
use taji_plugin::vendor::brokerage::data_request::{CostClass, ProviderCap};
use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass};
use taji_plugin::vendor::{
    BookScope, Facts, Plan, Seat, Seated, Source, Span, TickAsk, TickTx, Unit, VendorError,
};
use tokio::task::AbortHandle;

use crate::feed::{Channel, Feed};

/// Coinbase's bars row: none, so the walk orders it among the bar-less sources.
static CAP: ProviderCap = ProviderCap {
    classes: &[],
    intervals: &[],
    first: &[],
    narrowed: &[],
    depth: &[],
    adjustments: &[],
    volumeless: &[],
    cost: CostClass::Free,
    // A socket's limit, not a request rate (`plugins/coinbase/README.md`); 0 shows no budget.
    rate_per_min: 0,
    native: &[],
    clip_s: &[],
    basisless: false,
    forms_day: false,
};

/// What Coinbase declares.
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
            &["size", "delayed", "aggressor"],
        ),
    ],
    // `level2` is the whole book: its docs name no level count (fetched 2026-12-10).
    book: &[(
        InstrumentClass::Crypto,
        BookScope {
            levels: None,
            venues: None,
        },
    )],
    bars_cap: Some(&CAP),
    offer: Some(&crate::offer::OFFER),
    ..Facts::NONE
};

/// Coinbase's public socket and REST prints.
pub struct Coinbase {
    url: String,
    rest: crate::rest::Rest,
}

impl Coinbase {
    #[must_use]
    pub fn new() -> Self {
        Self::at(crate::stream::URL.to_string())
    }

    /// Coinbase at `url`, a test's local socket.
    #[must_use]
    pub fn at(url: String) -> Self {
        Self {
            url,
            rest: crate::rest::Rest::new(crate::rest::URL),
        }
    }
}

impl Default for Coinbase {
    fn default() -> Self {
        Self::new()
    }
}

#[taji_plugin::async_trait]
impl Source for Coinbase {
    fn facts(&self) -> &'static Facts {
        &FACTS
    }

    /// Keyless: linked with neither half; each stream dials its own socket.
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

    /// A pair's prints over `[from, to)`, ascending, the first [`crate::rest::CAP`] of
    /// them `clamped`.
    async fn read(&self, cx: &Cx, ask: &Unit) -> Result<Value, VendorError> {
        let (InstrumentClass::Crypto, DataProduct::Trades, Some(symbol), Some(from), Some(to)) =
            (ask.class, ask.product, ask.symbol(), ask.from, ask.to)
        else {
            return Err(VendorError::NoSource(format!(
                "coinbase reads a pair's trades over a span, not {} {}",
                ask.class.wire(),
                ask.product.wire()
            )));
        };
        let (rows, clamped) = cx.call(self.rest.trades(&symbol, from, to)).await?;
        Ok(json!({ "rows": rows, "clamped": clamped }))
    }

    fn open_ticks(&self, cx: &Cx, ask: &TickAsk, tx: TickTx) -> Result<AbortHandle, VendorError> {
        let channel = (Some(ask.class).filter(|c| *c == InstrumentClass::Crypto))
            .and_then(|_| Channel::of(ask.product))
            .ok_or_else(|| {
                VendorError::NoSource(format!(
                    "coinbase streams a pair's depth and trades, not {} {}",
                    ask.class.wire(),
                    ask.product.wire()
                ))
            })?;
        let feed = Feed::new(channel, &ask.symbol());
        Ok(cx.spawn(crate::stream::run(self.url.clone(), feed, tx)))
    }
}
