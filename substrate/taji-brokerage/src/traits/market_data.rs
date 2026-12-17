//! `MarketData` — sealed supertrait composing `HistoricalData + LiveStream`.
//!
//! The "complete market data provider" alias. Engine consumers that want
//! both REST and WS surfaces use `dyn MarketData`. Sites that only need
//! REST (or only WS) narrow to `dyn HistoricalData` / `dyn LiveStream`
//! directly.
//!
//! The sealed pattern (via `private::Sealed` opt-in) reserves the right to
//! evolve the supertrait set without breaking downstream consumers — only
//! providers that explicitly impl `Sealed` are blessed as `MarketData`,
//! and the brokerage crate decides which providers qualify.
//!
//! Replaces the prior
//! `MarketData::get_bars` / `BarProvider::fetch_*` unification — there's
//! one canonical `get_bars` now, on `HistoricalData`).

use crate::traits::historical_data::HistoricalData;
use crate::traits::live_stream::LiveStream;

/// Sealing module — providers must explicitly impl `Sealed` to be blessed
/// as `MarketData`. Lives in a `private`-style module so the convention
/// signals "don't impl this casually".
pub mod private {
    pub trait Sealed {}
}

/// Complete market data provider — both REST historical surface and live
/// streaming. A producer with both halves implements both; a batch-only
/// producer implements only `HistoricalData` and is NOT `MarketData`.
pub trait MarketData: HistoricalData + LiveStream + private::Sealed {}

impl<T: HistoricalData + LiveStream + private::Sealed> MarketData for T {}
