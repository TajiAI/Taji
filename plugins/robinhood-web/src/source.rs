//! Robinhood Legend's window as a data source, never a venue: live 1m bars of an equity, a crypto pair or a future's
//! front continuous, one symbol at a time, off the window's [`RhWebStream`]. Keyless: the sign-in lives in Chrome's
//! profile. Off until its setting `data.robinhood-web` is `true` ([`FACTS`]' `opt_in`); the window runs while the hub
//! reads it ([`Source::switch`]) and is down, which passes the provider over, while it is not ready.

use std::sync::Arc;

use serde_json::Value;
use taji_plugin::Cx;
use taji_plugin::vendor::brokerage::data_request::{CostClass, Interval, ProviderCap};
use taji_plugin::vendor::brokerage::{DataProduct, EquitySession, InstrumentClass};
use taji_plugin::vendor::types::Adjustment;
use taji_plugin::vendor::{self as plugin, Plan, Seated, Source, Span, Unit, VendorError};

use crate::RhWebStream;
use crate::window::Shared;

const CLASSES: &[InstrumentClass] = &[
    InstrumentClass::Equity,
    InstrumentClass::Crypto,
    InstrumentClass::Future,
];

/// Its bars row: the window's live 1m `Candle`s, no history.
static CAP: ProviderCap = ProviderCap {
    classes: CLASSES,
    intervals: &[Interval::OneMinute],
    first: &[],
    narrowed: &[],
    depth: &[],
    // Robinhood's own candles, as agentic's are; an index has no splits.
    adjustments: &[Adjustment::SplitSpinoff],
    volumeless: &[],
    cost: CostClass::Free,
    rate_per_min: 0,
    native: &[],
    clip_s: &[],
    basisless: false,
    forms_day: false,
};

/// A candle's `vwap` and `count`.
const BAR: &[&str] = &["vwap", "trade_count"];

/// What it serves of an equity past the regular session.
const BARS: &[DataProduct] = &[DataProduct::Bars];

pub(crate) static FACTS: plugin::Facts = plugin::Facts {
    id: "robinhood-web",
    seat: taji_plugin::vendor::Seat::Keyless,
    opt_in: true,
    reads: &[
        (InstrumentClass::Equity, DataProduct::Bars, Span::Live),
        (InstrumentClass::Crypto, DataProduct::Bars, Span::Live),
        (InstrumentClass::Future, DataProduct::Bars, Span::Live),
    ],
    fills: &[
        (InstrumentClass::Equity, DataProduct::Bars, BAR),
        (InstrumentClass::Crypto, DataProduct::Bars, BAR),
        (InstrumentClass::Future, DataProduct::Bars, BAR),
    ],
    sessions: &[
        (InstrumentClass::Equity, EquitySession::Extended, BARS),
        (InstrumentClass::Equity, EquitySession::H24, BARS),
        (InstrumentClass::Equity, EquitySession::Pre, BARS),
        (InstrumentClass::Equity, EquitySession::Post, BARS),
    ],
    overnight_live: true,
    // The window charts one symbol, so the hub sends a second to the next provider before it asks.
    capacity: &[(DataProduct::Bars, 1)],
    bars_cap: Some(&CAP),
    offer: Some(&crate::offer::OFFER),
    ..plugin::Facts::NONE
};

/// Robinhood Legend's window, the source's one stream.
pub(crate) struct RobinhoodWeb {
    window: Arc<Shared>,
}

impl RobinhoodWeb {
    pub(crate) fn new(window: Arc<Shared>) -> Self {
        Self { window }
    }
}

#[taji_plugin::async_trait]
impl Source for RobinhoodWeb {
    fn facts(&self) -> &'static plugin::Facts {
        &FACTS
    }

    /// A window stream, live and kept, on no login; the window starts at [`Source::switch`], not here.
    fn seat(&self, _cx: &Cx) -> Option<Seated> {
        let stream = Arc::new(RhWebStream::window(self.window.end()));
        self.window.seat(&stream);
        Some(Seated {
            history: None,
            live: Some(stream),
            kept: true,
        })
    }

    /// No plan: the window reads what Legend's page reads.
    async fn probe(&self, _cx: &Cx) -> Option<Plan> {
        None
    }

    async fn read(&self, _cx: &Cx, ask: &Unit) -> Result<Value, VendorError> {
        Err(VendorError::NoSource(format!(
            "robinhood-web streams live bars; it reads no {} on request",
            ask.product.wire()
        )))
    }

    fn down(&self) -> Option<plugin::Downed> {
        self.window.down()
    }

    fn reopens(&self) -> bool {
        true
    }

    /// The window's sidecar may start again, and its task runs the page again, or a new Chrome.
    fn reopen(&self) {
        self.window.reopen();
    }

    /// The window runs while the hub reads the provider; its Chrome closes when it stops.
    fn switch(&self, cx: &Cx, on: bool) {
        if on {
            let moved = cx.clone();
            self.window
                .start(|task| cx.spawn(task), move || moved.moved());
        } else {
            self.window.stop();
        }
    }
}

#[cfg(test)]
mod tests;
