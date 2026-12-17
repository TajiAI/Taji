//! A contract -> its TradeStation symbol: [`spell`] from an [`Instrument`]'s fields (an option
//! `SPXW 261120P5650`, a future its id `ESZ26`), [`occ_to_tradestation`] from an OCC-21 string,
//! and their refusal taxonomy. No I/O,
//! no client, no state -- the same shape as [`crate::stamp`], and for the same
//! reason: it is a vendor CONVENTION, so it belongs at the vendor seam rather
//! than in the caller that consumes it.
//!
//! # The two grammars
//!
//! | Form | Example | Layout |
//! |---|---|---|
//! | OCC-21 | `SPXW  260731C07500000` | `{root:<6}{YYMMDD}{C\|P}{strike x1000:08}` |
//! | TradeStation | `SPXW 260731C7500` | `{root} {YYMMDD}{C\|P}{strike}` |
//!
//! The TradeStation form is **measured, not documented**: both option symbols in
//! this crate's own 121-frame live capture
//! carry it -- `"SPXW 260731C7500"` and
//! `"SPXW 260731P7300"` -- and `quotes.rs`'s module doc already records the
//! literal space as a caveat for URL building.
//!
//! Only two things differ between the two grammars: the root's blank padding
//! (fixed-width in OCC, a single space separator in TradeStation) and the strike
//! scale (thousandths in OCC, dollars in TradeStation, a fractional strike with
//! its decimal: `AAPL 261012C302.5`, quoted on the live host 2026-10-10, the
//! OpenAPI document's own `AAPL 211217C152.5`). Everything else --
//! `YYMMDD`, the right byte -- is byte-identical, which is why this function is
//! a re-spelling rather than a conversion.
//!
//! The field split lives HERE rather than in a shared crate: a vendor crate must
//! not depend on another vendor crate.
//!
//! # What is refused, and why refusing is right
//!
//! The taxonomy below is narrower than a general OCC parser's taxonomy because
//! this function does one direction only (there is no `tradestation_to_occ`:
//! a caller keys a `vendor symbol -> OCC` map at subscription time and never
//! parses a vendor symbol back, so the reverse would be unreachable code).

use rust_decimal::Decimal;
use taji_plugin::vendor::brokerage::{Instrument, OptionRight};

/// A canonical OCC symbol is exactly 21 bytes.
const OCC_LEN: usize = 21;

/// Why an OCC symbol could not be re-spelled for TradeStation.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OccError {
    /// Checked FIRST: every byte index below relies on ASCII to also be a char
    /// boundary.
    #[error("OCC symbol is not ASCII: {input:?}")]
    NotAscii { input: String },

    /// The unpadded 19-char form is not a second valid spelling -- it is
    /// refused here exactly as `taji-robinhood`'s `OccWrongLength` refuses it.
    #[error(
        "OCC symbol must be exactly {} bytes, got {actual} in {input:?}",
        OCC_LEN
    )]
    WrongLength { actual: usize, input: String },

    /// The root (the first 6 bytes with trailing blank padding removed) is
    /// empty, or retains whitespace after that trim.
    ///
    /// Whitespace in a root is fatal HERE in a way it is not in OCC, and that is
    /// the point: the TradeStation spelling uses a single space as its
    /// root/date separator, so a root that itself contains a space produces a
    /// symbol with two separators and no way for a reader -- or the venue -- to
    /// tell which one is structural.
    #[error("OCC root is empty or contains whitespace in {input:?}")]
    BadRoot { input: String },

    /// Structural only: 6 ASCII digits with month in `01..=12` and day in
    /// `01..=31`. Does not reject Feb 31 -- a calendar check is the caller's,
    /// and the venue's, not a symbol grammar's.
    #[error("OCC YYMMDD date field is malformed in {input:?}")]
    MalformedDate { input: String },

    #[error("OCC option right must be 'C' or 'P', got {found:?} in {input:?}")]
    InvalidRight { found: char, input: String },

    #[error("OCC strike field is not 8 ASCII digits in {input:?}")]
    NonNumericStrike { input: String },

    /// A $0 strike does not exist on either side of the translation.
    #[error("OCC strike is zero in {input:?}")]
    ZeroStrike { input: String },

    /// An equity, index, pair or future option: no contract grammar to spell.
    #[error("{input} is not an option or a dated future")]
    NotAContract { input: String },
}

/// `01..=12` month and `01..=31` day, over 6 ASCII digits. Structural, not
/// calendrical -- see [`OccError::MalformedDate`].
fn date_field_is_wellformed(field: &str) -> bool {
    if field.len() != 6 || !field.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let (Ok(month), Ok(day)) = (field[2..4].parse::<u8>(), field[4..6].parse::<u8>()) else {
        return false;
    };
    (1..=12).contains(&month) && (1..=31).contains(&day)
}

/// `instrument` as TradeStation's `symbols/`, quotes and orders spell it: an option
/// `{root} {YYMMDD}{C|P}{strike}` in dollars (`SPXW 261120P5650`, `AAPL 261012C302.5`), a
/// dated future its two-digit-year id (`ESZ26`).
///
/// # Errors
///
/// [`OccError::BadRoot`] and [`OccError::ZeroStrike`] as [`occ_to_tradestation`];
/// [`OccError::NotAContract`] for any other class.
pub fn spell(instrument: &Instrument) -> Result<String, OccError> {
    let (root, expiry, strike, right) = match instrument {
        Instrument::Option {
            root,
            expiry,
            strike,
            right,
        } => (root, expiry, *strike, right),
        Instrument::Future { .. } => return Ok(instrument.id()),
        other => {
            return Err(OccError::NotAContract { input: other.id() });
        }
    };
    let input = || instrument.id();
    if root.is_empty() || root.chars().any(char::is_whitespace) || !root.is_ascii() {
        return Err(OccError::BadRoot { input: input() });
    }
    if strike <= Decimal::ZERO {
        return Err(OccError::ZeroStrike { input: input() });
    }
    let right = match right {
        OptionRight::Call => 'C',
        OptionRight::Put => 'P',
    };
    Ok(format!(
        "{root} {:02}{:02}{:02}{right}{}",
        expiry.year() % 100,
        expiry.month(),
        expiry.day(),
        strike.normalize()
    ))
}

/// Re-spell a canonical OCC-21 option symbol in TradeStation's grammar.
///
/// ```
/// use taji_tradestation::occ::occ_to_tradestation;
/// assert_eq!(
///     occ_to_tradestation("SPXW  260731C07500000").unwrap(),
///     "SPXW 260731C7500"
/// );
/// ```
///
/// # Errors
///
/// [`OccError`], one variant per grammar rule. Never falls back to a
/// plausible-looking string.
pub fn occ_to_tradestation(occ: &str) -> Result<String, OccError> {
    if !occ.is_ascii() {
        return Err(OccError::NotAscii {
            input: occ.to_string(),
        });
    }
    if occ.len() != OCC_LEN {
        return Err(OccError::WrongLength {
            actual: occ.len(),
            input: occ.to_string(),
        });
    }

    // ASCII, checked above, so every index below is also a char boundary.
    let root = occ[0..6].trim_end_matches(' ');
    let date = &occ[6..12];
    let right = occ.as_bytes()[12] as char;
    let milli_field = &occ[13..21];

    if root.is_empty() || root.chars().any(char::is_whitespace) {
        return Err(OccError::BadRoot {
            input: occ.to_string(),
        });
    }
    if !date_field_is_wellformed(date) {
        return Err(OccError::MalformedDate {
            input: occ.to_string(),
        });
    }
    if right != 'C' && right != 'P' {
        return Err(OccError::InvalidRight {
            found: right,
            input: occ.to_string(),
        });
    }
    if !milli_field.bytes().all(|b| b.is_ascii_digit()) {
        return Err(OccError::NonNumericStrike {
            input: occ.to_string(),
        });
    }
    // Thousandths of a dollar; exactly 8 ASCII digits (checked above), so inside u32.
    let milli: u32 = milli_field
        .parse()
        .map_err(|_| OccError::NonNumericStrike {
            input: occ.to_string(),
        })?;
    if milli == 0 {
        return Err(OccError::ZeroStrike {
            input: occ.to_string(),
        });
    }

    Ok(format!(
        "{root} {date}{right}{}",
        Decimal::new(milli.into(), 3).normalize()
    ))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_contract_spells_off_its_fields() {
        let spelled = |s: &str| spell(&Instrument::of_symbol(s).unwrap());
        assert_eq!(spelled("SPXW261120P05650000").unwrap(), "SPXW 261120P5650");
        assert_eq!(spelled("SPY260925C00770000").unwrap(), "SPY 260925C770");
        assert_eq!(spelled("ESZ6").unwrap(), "ESZ26");
        assert_eq!(spelled("AAPL211217C00152500").unwrap(), "AAPL 211217C152.5");
        assert!(matches!(spelled("SPY"), Err(OccError::NotAContract { .. })));
    }

    use super::*;

    /// The padding trim is the only root transform, and it is unconditional: a
    /// 6-char root keeps all six, a short one keeps exactly its content.
    #[test]
    fn the_root_field_is_trimmed_of_padding_and_nothing_else() {
        assert_eq!(
            occ_to_tradestation("A     260731C07500000").as_deref(),
            Ok("A 260731C7500")
        );
        assert_eq!(
            occ_to_tradestation("ABCDEF260731C07500000").as_deref(),
            Ok("ABCDEF 260731C7500")
        );
    }

    /// Whole-dollar strikes lose their OCC zero-padding on both ends; a
    /// four-figure strike is not zero-extended and a one-figure strike is not
    /// zero-prefixed.
    #[test]
    fn the_strike_is_whole_dollars_with_no_padding() {
        assert_eq!(
            occ_to_tradestation("SPXW  260731C00001000").as_deref(),
            Ok("SPXW 260731C1")
        );
        assert_eq!(
            occ_to_tradestation("SPXW  260731C99999000").as_deref(),
            Ok("SPXW 260731C99999")
        );
    }

    /// The OpenAPI document's own example (`AAPL 211217C152.5`).
    #[test]
    fn a_fractional_strike_keeps_its_decimal() {
        assert_eq!(
            occ_to_tradestation("AAPL  211217C00152500").as_deref(),
            Ok("AAPL 211217C152.5")
        );
    }

    #[test]
    fn every_grammar_rule_has_its_own_refusal() {
        // Not ASCII -- checked before any byte index is taken.
        assert!(matches!(
            occ_to_tradestation("SPXW\u{00e9} 260731C07500000"),
            Err(OccError::NotAscii { .. })
        ));
        // The unpadded 19-char form is not a second spelling.
        assert!(matches!(
            occ_to_tradestation("SPXW260731C07500000"),
            Err(OccError::WrongLength { actual: 19, .. })
        ));
        // An all-blank root field.
        assert!(matches!(
            occ_to_tradestation("      260731C07500000"),
            Err(OccError::BadRoot { .. })
        ));
        // A root whose own content carries the separator byte.
        assert!(matches!(
            occ_to_tradestation("SP XW 260731C07500000"),
            Err(OccError::BadRoot { .. })
        ));
        // Month 13 and day 32 are structurally out of range.
        assert!(matches!(
            occ_to_tradestation("SPXW  261331C07500000"),
            Err(OccError::MalformedDate { .. })
        ));
        assert!(matches!(
            occ_to_tradestation("SPXW  260732C07500000"),
            Err(OccError::MalformedDate { .. })
        ));
        assert!(matches!(
            occ_to_tradestation("SPXW  2607X1C07500000"),
            Err(OccError::MalformedDate { .. })
        ));
        assert!(matches!(
            occ_to_tradestation("SPXW  260731X07500000"),
            Err(OccError::InvalidRight { found: 'X', .. })
        ));
        assert!(matches!(
            occ_to_tradestation("SPXW  260731C0750000X"),
            Err(OccError::NonNumericStrike { .. })
        ));
        assert!(matches!(
            occ_to_tradestation("SPXW  260731C00000000"),
            Err(OccError::ZeroStrike { .. })
        ));
    }

    /// Feb 31 passes, deliberately. Stated as a test so the boundary of this
    /// function's promise is executable rather than only documented.
    #[test]
    fn the_date_check_is_structural_and_does_not_validate_the_calendar() {
        assert_eq!(
            occ_to_tradestation("SPXW  260231C07500000").as_deref(),
            Ok("SPXW 260231C7500")
        );
    }
}
