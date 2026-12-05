//! A CUSIP's symbol, for the rows that name an issuer by CUSIP (13F, 13D and
//! 13G): `listings` first, which holds stocks and no ETF, then edgartools'
//! bundled table ([`crate::Edgar::tickers`]).

use std::collections::{HashMap, HashSet};

use super::Edgar;
use super::error;
use taji_plugin::Cx;

/// The symbol of each of `cusips` that has one; absent is a null `symbol`.
/// A failed lookup leaves its CUSIPs absent too: a row's symbol is a courtesy,
/// never a reason to refuse it.
pub(crate) async fn symbols(source: &Edgar, cx: &Cx, cusips: &[String]) -> HashMap<String, String> {
    let wanted: HashSet<String> = cusips.iter().cloned().collect();
    let mut found = cx.listed_symbols(wanted.clone()).unwrap_or_else(|why| {
        log::warn!("listings: {why}");
        HashMap::new()
    });
    let rest: Vec<String> = wanted
        .into_iter()
        .filter(|c| !found.contains_key(c))
        .collect();
    if rest.is_empty() {
        return found;
    }
    let Ok(edgar) = source.client() else {
        return found;
    };
    let tickers = cx
        .call(async { edgar.tickers(&rest).await.map_err(error) })
        .await;
    match tickers {
        Ok(tickers) => found.extend(tickers),
        Err(why) => log::warn!("edgar: no symbols for {} CUSIPs: {why}", rest.len()),
    }
    found
}

#[cfg(test)]
mod tests {

    use super::*;
    use taji_trading::hub::fake;

    fn table(
        name: &str,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value, taji_plugin::vendor::python::CallError> {
        if name != "tickers" {
            return Err(crate::source::testing::no_function(name));
        }
        let found = (args[0].as_array().into_iter().flatten())
            .filter(|c| *c == "000000CC6")
            .map(|c| (c.as_str().unwrap_or_default().to_string(), "SPY".into()));
        Ok(serde_json::Value::Object(found.collect()))
    }

    /// A CUSIP `listings` holds is its symbol; one it lacks (an ETF) is
    /// edgartools'; one neither knows is absent.
    #[tokio::test]
    async fn a_cusip_is_a_listings_symbol_else_edgartools() {
        let (hub, edgar) =
            crate::source::testing::edgar_over(crate::source::testing::edgar_fake(table));
        fake::execute(
            &hub.store,
            "INSERT INTO listings (symbol, class, delisted, built_utc, cusip) VALUES
             ('AAPL', 'equity', false, 1, '000000AA0'),
             ('OLD', 'equity', true, 1, '000000001')",
        )
        .expect("listings");
        let cusips: Vec<String> = ["000000AA0", "000000CC6", "000000001"]
            .map(String::from)
            .into();
        let got = symbols(&edgar, &hub.cx(crate::provider()), &cusips).await;
        assert_eq!(
            got,
            HashMap::from([
                ("000000AA0".to_string(), "AAPL".to_string()),
                ("000000CC6".to_string(), "SPY".to_string()),
            ])
        );
    }
}
