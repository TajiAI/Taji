//! Bitstamp (`bitstamp`): a pair's live `depth` as order events, the kernel's
//! book, and live `trades`, keyless. It reads nothing on request.

use serde_json::Value;
use taji_plugin::Cx;
use taji_plugin::vendor::brokerage::data_request::{CostClass, ProviderCap};
use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass};
use taji_plugin::vendor::{
    BookScope, Facts, Plan, Seat, Seated, Source, Span, TickAsk, TickTx, Unit, VendorError,
};
use tokio::task::AbortHandle;

use crate::stream::Vendor;

/// Bitstamp's bars row: none, so the walk orders it among the bar-less sources.
static CAP: ProviderCap = ProviderCap {
    classes: &[],
    intervals: &[],
    first: &[],
    narrowed: &[],
    depth: &[],
    adjustments: &[],
    volumeless: &[],
    cost: CostClass::Free,
    // A socket's stream, not a request rate; 0 shows no budget.
    rate_per_min: 0,
    native: &[],
    clip_s: &[],
    basisless: false,
    forms_day: false,
};

/// What Bitstamp declares.
pub static FACTS: Facts = Facts {
    id: crate::ID,
    seat: Seat::Keyless,
    reads: &[
        (InstrumentClass::Crypto, DataProduct::Depth, Span::Live),
        (InstrumentClass::Crypto, DataProduct::Trades, Span::Live),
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
    // `live_orders` is every resting order: the kernel's book has no level cap.
    book: &[(
        InstrumentClass::Crypto,
        BookScope {
            levels: None,
            venues: None,
        },
    )],
    by_order: &[InstrumentClass::Crypto],
    bars_cap: Some(&CAP),
    offer: Some(&crate::offer::OFFER),
    ..Facts::NONE
};

/// Bitstamp's public socket and order book.
pub struct Bitstamp {
    vendor: Vendor,
}

impl Bitstamp {
    #[must_use]
    pub fn new() -> Self {
        Self::at(crate::URL.to_string(), crate::REST.to_string())
    }

    /// Bitstamp's socket at `ws` and order book at `rest`, a test's local vendor.
    #[must_use]
    pub fn at(ws: String, rest: String) -> Self {
        let http = taji_plugin::vendor::brokerage::http::pooled(reqwest::Client::builder())
            .timeout(std::time::Duration::from_secs(20))
            .build()
            .expect("invariant: reqwest client builder accepts a timeout");
        Self {
            vendor: Vendor { ws, rest, http },
        }
    }
}

impl Default for Bitstamp {
    fn default() -> Self {
        Self::new()
    }
}

#[taji_plugin::async_trait]
impl Source for Bitstamp {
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

    async fn read(&self, _cx: &Cx, ask: &Unit) -> Result<Value, VendorError> {
        Err(VendorError::NoSource(format!(
            "bitstamp streams; it reads no {} on request",
            ask.product.wire()
        )))
    }

    fn open_ticks(&self, cx: &Cx, ask: &TickAsk, tx: TickTx) -> Result<AbortHandle, VendorError> {
        if ask.class != InstrumentClass::Crypto
            || !matches!(ask.product, DataProduct::Depth | DataProduct::Trades)
        {
            return Err(VendorError::NoSource(format!(
                "bitstamp streams a pair's depth and trades, not {} {}",
                ask.class.wire(),
                ask.product.wire()
            )));
        }
        Ok(cx.spawn(crate::stream::run(
            self.vendor.clone(),
            ask.symbol(),
            ask.product,
            tx,
        )))
    }
}
