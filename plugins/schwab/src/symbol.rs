//! The one map between Taji's spellings and Schwab's: an OCC option padded to
//! a six-character root (`AAPL  251219C00200000`), a future `/` + root +
//! month code + two-digit year (`/ESZ26`, the bare root its front), a future
//! option `./` + that future + `C|P` + strike (`./OZCZ23C565`), an index
//! `$SPX` (as schwab-rs's streaming documentation spells it).

use taji_plugin::vendor::brokerage::data_request::{dated_future_parts, is_dated_future};
use taji_plugin::vendor::brokerage::{Instrument, Subject};

/// Schwab's spelling of `item`, `None` where Schwab has none here (crypto,
/// forex, a future option naming a trading class, a continuous future but its
/// front, a parent, a spread, a series).
#[must_use]
pub fn spell(item: &Subject) -> Option<String> {
    match item {
        Subject::Instrument(Instrument::Equity { symbol } | Instrument::Index { symbol }) => {
            Some(symbol.clone())
        }
        Subject::Instrument(Instrument::Option { .. }) => {
            let compact: String = item.key().chars().filter(|c| *c != ' ').collect();
            let (root, contract) = compact.split_at(compact.len().checked_sub(15)?);
            Some(format!("{root:<6}{contract}"))
        }
        Subject::Instrument(Instrument::Future { .. }) => dated(&item.key()),
        Subject::Instrument(Instrument::FutureOption { contract }) => {
            let mut words = contract.split(' ');
            let (future, contract) = (words.next()?, words.next()?);
            if words.next().is_some() {
                return None;
            }
            Some(format!(".{}{contract}", dated(future)?))
        }
        Subject::Continuous { spelling } => spelling
            .strip_prefix('@')
            .or_else(|| spelling.strip_suffix("1!"))
            .map(|root| format!("/{root}")),
        Subject::Instrument(Instrument::Crypto { .. } | Instrument::Forex { .. })
        | Subject::Parent { .. }
        | Subject::Spread(_)
        | Subject::Series { .. } => None,
    }
}

/// `/` + root + month code + two-digit year.
fn dated(future: &str) -> Option<String> {
    if !is_dated_future(future) {
        return None;
    }
    let (root, year, month) = dated_future_parts(future)?;
    let code = b"FGHJKMNQUVXZ"[usize::from(month) - 1] as char;
    Some(format!("/{root}{code}{:02}", year % 100))
}

/// The front (`/ES`) of a dated future Schwab sent (`/ESZ26`), `None` for
/// anything else.
#[must_use]
pub fn front(key: &str) -> Option<String> {
    let (root, _, _) = dated_future_parts(key.strip_prefix('/')?)?;
    Some(format!("/{root}"))
}

/// Taji's spelling of a symbol Schwab sent: a dated future loses its `/`, a
/// bare root is the front (`@ES`), a future option reads `<future> <C|P><strike>`;
/// an option keeps its padded OCC, which Taji reads as is.
#[must_use]
pub fn from_schwab(symbol: &str) -> String {
    if let Some(option) = symbol.strip_prefix("./")
        && let Some(at) = option.rfind(['C', 'P'])
        && is_dated_future(&option[..at])
    {
        return format!("{} {}", &option[..at], &option[at..]);
    }
    match symbol.strip_prefix('/') {
        Some(future) if is_dated_future(future) => future.to_string(),
        Some(root) => format!("@{root}"),
        None => symbol.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_taji_item_is_spelled_as_schwab_spells_it() {
        for (taji, schwab) in [
            ("equity:aapl", "AAPL"),
            ("index:$SPX", "$SPX"),
            ("index:$SPX.X", "$SPX"),
            ("option:AAPL251219C00200000", "AAPL  251219C00200000"),
            ("option:SPXW  260925P05000000", "SPXW  260925P05000000"),
            ("continuous:@ES", "/ES"),
            ("continuous:ES1!", "/ES"),
            ("future:ESZ26", "/ESZ26"),
            ("future:MNQH27", "/MNQH27"),
            ("future_option:NQZ26 C30750", "./NQZ26C30750"),
            ("future_option:OZCZ3 P565", "./OZCZ33P565"),
        ] {
            let item: Subject = taji.parse().expect(taji);
            assert_eq!(spell(&item).as_deref(), Some(schwab), "{taji}");
        }
        for none in [
            "crypto:BTC/USD",
            "future_option:NQZ26 C30500 Q1A",
            "continuous:ES.c.0",
        ] {
            let item: Subject = none.parse().expect(none);
            assert_eq!(spell(&item), None, "{none}");
        }
    }

    #[test]
    fn a_schwab_symbol_reads_back_in_tajis_spelling() {
        assert_eq!(from_schwab("/ESZ26"), "ESZ26");
        assert_eq!(from_schwab("/ES"), "@ES");
        assert_eq!(from_schwab("./NQZ26C30750"), "NQZ26 C30750");
        assert_eq!(
            from_schwab("AAPL  251219C00200000"),
            "AAPL  251219C00200000"
        );
        assert_eq!(from_schwab("$SPX"), "$SPX");
        assert_eq!(from_schwab("AAPL"), "AAPL");
    }
}
