//! `Quote` -- a real-time top-of-book price quote for a symbol: market-data
//! vocabulary (`MarketData::quote`, the venue adapters), not order vocabulary.
//! Prices and volume are `Decimal`, exact from the vendor's text.

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

/// A real-time price quote for a symbol.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Quote {
    pub symbol: String,
    pub bid: Option<Decimal>,
    pub ask: Option<Decimal>,
    pub last: Decimal,
    pub volume: Decimal,
    /// Unix seconds
    pub timestamp: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quote_with_optional_fields() {
        let quote = Quote {
            symbol: "AAPL".to_string(),
            bid: None,
            ask: None,
            last: Decimal::new(18550, 2),
            volume: Decimal::from(50_000_000),
            timestamp: 1712160000,
        };
        let json = serde_json::to_string(&quote).unwrap();
        let deserialized: Quote = serde_json::from_str(&json).unwrap();
        assert_eq!(deserialized.bid, None);
        assert_eq!(deserialized, quote);
    }
}
