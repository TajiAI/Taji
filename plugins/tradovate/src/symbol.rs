//! Taji's dated contract (`MNQZ26`) and Tradovate's (`MNQZ6`, one year digit).

use taji_plugin::vendor::brokerage::{
    BrokerageError, Instrument, dated_future_parts, dated_future_parts_at,
};

const MONTHS: &[u8; 12] = b"FGHJKMNQUVXZ";

/// A dated future as Tradovate's `contract/find` and orders spell it (`MNQZ6`).
///
/// # Errors
///
/// `unsent` for any other class.
pub fn spell(instrument: &Instrument) -> Result<String, BrokerageError> {
    match instrument {
        Instrument::Future { root, year, month } => Ok(render(root, *month, year % 10, 1)),
        other => Err(BrokerageError::unsent(
            crate::BROKER_ID,
            &format!("contract {}", other.id()),
        )),
    }
}

/// `MNQZ6` → `MNQZ26`, the year digit read as [`dated_future_parts`] reads it.
#[must_use]
pub fn inbound(symbol: &str) -> Option<String> {
    let (root, year, month) = dated_future_parts(symbol)?;
    Some(render(root, month, year % 100, 2))
}

/// [`inbound`] as read in `this_year`.
#[must_use]
pub fn inbound_at(symbol: &str, this_year: u16) -> Option<String> {
    let (root, year, month) = dated_future_parts_at(symbol, this_year)?;
    Some(render(root, month, year % 100, 2))
}

fn render(root: &str, month: u8, year: u16, width: usize) -> String {
    let code = char::from(MONTHS[usize::from(month - 1)]);
    format!("{root}{code}{year:0width$}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_contract_crosses_both_ways() {
        let out = |s: &str| spell(&Instrument::of_symbol(s).unwrap()).ok();
        assert_eq!(out("ESZ26").as_deref(), Some("ESZ6"));
        assert_eq!(out("MNQZ26").as_deref(), Some("MNQZ6"));
        assert_eq!(out("ESH30").as_deref(), Some("ESH0"));
        assert_eq!(out("MNQZ6").as_deref(), Some("MNQZ6"));
        assert_eq!(out("AAPL"), None);
        assert_eq!(inbound("AAPL"), None);

        assert_eq!(inbound_at("MNQZ6", 2026).as_deref(), Some("MNQZ26"));
        assert_eq!(inbound_at("ESZ6", 2027).as_deref(), Some("ESZ36"));
        assert_eq!(inbound_at("ESF0", 2029).as_deref(), Some("ESF30"));
        assert_eq!(inbound_at("ESH7", 2026).as_deref(), Some("ESH27"));
        assert_eq!(
            inbound_at("ESH7", 2026).as_deref().and_then(out),
            Some("ESH7".into())
        );
    }
}
