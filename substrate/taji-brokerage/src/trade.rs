//! `Trade` — single executed trade print from a market data provider.
//!
//! Wire-format mirror of a provider's stock-trades response. Carries SIP
//! exchange code + tape designation + condition codes that the engine doesn't
//! normalize away — they're load-bearing for dark-pool VWAP filtering
//! (FINRA ADF exchange code 'D' identifies off-exchange prints).
//!
//! Lives in `taji-brokerage` next to `HistoricalData::fetch_trades` rather
//! than in `taji-types` because it's a denormalized provider-protocol type,
//! not a canonical engine type.

/// A single executed trade print.
#[derive(Debug, Clone)]
pub struct Trade {
    /// Nanoseconds since Unix epoch, UTC.
    pub timestamp_ns: i64,
    /// SIP exchange code (e.g., 'D' for FINRA ADF / dark-pool prints).
    pub exchange: char,
    pub price: rust_decimal::Decimal,
    pub size: u64,
    /// SIP trade condition codes.
    pub conditions: Vec<String>,
    /// Tape designation: 'A' (NYSE) / 'B' (AMEX) / 'C' (NASDAQ).
    pub tape: char,
    /// SIP "update" flag. `None` for a normal trade.
    /// `Some("incorrect")` or `Some("canceled")` marks a retracted trade —
    /// the provider's bar aggregation EXCLUDES these from both OHLC and volume.
    /// Empirically validated 2026-05-12 across 7 RTH days of QQQ SIP data
    /// (zero unexplained diffs once propagated into the aggregator).
    pub update_status: Option<String>,
}
