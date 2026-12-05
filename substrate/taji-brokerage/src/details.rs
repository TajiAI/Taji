//! The words a `details` row ([`crate::reference::details`]) is spelled in:
//! an instrument's [`Kind`], its [`PriceFormat`] and its venue's
//! [`exchange_word`].

use crate::InstrumentClass;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Stock,
    Etf,
    Fund,
    Index,
    Future,
    Option,
    FutureOption,
    Crypto,
    Forex,
    Bond,
}

impl Kind {
    /// The kind a class is by itself; an equity is a stock, an ETF or a fund,
    /// which only a source that states the difference may say.
    #[must_use]
    pub const fn of_class(class: InstrumentClass) -> Option<Self> {
        match class {
            InstrumentClass::Equity => None,
            InstrumentClass::Index => Some(Self::Index),
            InstrumentClass::Future => Some(Self::Future),
            InstrumentClass::Option => Some(Self::Option),
            InstrumentClass::Crypto => Some(Self::Crypto),
            InstrumentClass::FutureOption => Some(Self::FutureOption),
            InstrumentClass::Forex => Some(Self::Forex),
        }
    }
}

/// How a price is displayed: `decimals` after the point, or in 1/`fraction`
/// parts (32 for a Treasury's 32nds).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PriceFormat {
    pub decimals: Option<u32>,
    pub fraction: Option<u32>,
}

/// The common word for a venue code where it differs: NYSE Arca lists as
/// AMEX, Cboe BZX as CBOE.
#[must_use]
pub fn exchange_word(code: &str) -> String {
    let code = code.trim().to_ascii_uppercase();
    match code.as_str() {
        "ARCA" | "NYSEARCA" => "AMEX".into(),
        "BATS" => "CBOE".into(),
        _ => code,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_exchange_reads_as_the_common_word() {
        assert_eq!(exchange_word("NYSEARCA"), "AMEX");
        assert_eq!(exchange_word("arca"), "AMEX");
        assert_eq!(exchange_word("BATS"), "CBOE");
        assert_eq!(exchange_word("NASDAQ"), "NASDAQ");
    }
}
