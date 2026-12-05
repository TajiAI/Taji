//! A CUSIP's ticker off edgartools' bundled table (`cusip.py`): 13F, 13D and
//! 13G rows name an issuer by CUSIP.

use std::collections::HashMap;

use serde_json::json;

use crate::EdgarError;
use crate::edgartools::{Edgar, TIMEOUT, module};

impl Edgar {
    /// The symbol of each of `cusips` the table holds, a class share's hyphen
    /// as `listings` spells it (a dot); one call per batch.
    ///
    /// # Errors
    /// As [`Edgar::run`].
    pub async fn tickers(&self, cusips: &[String]) -> Result<HashMap<String, String>, EdgarError> {
        if cusips.is_empty() {
            return Ok(HashMap::new());
        }
        self.run(&module!("cusip"), "tickers", json!([cusips]), TIMEOUT)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edgartools::standin;

    const STANDIN: &str = r#"
def tickers(cusips):
    return {c: "BRK.B" for c in cusips if c == "000000DD4"}
"#;

    /// A CUSIP the table lacks is absent from the answer, and an empty batch
    /// asks Python nothing.
    #[tokio::test]
    #[ignore = "runs Python: python_gate.sh"]
    async fn tickers_answers_the_cusips_the_table_holds() {
        let edgar = standin("taji_edgar_cusip_standin", STANDIN);
        let got = edgar
            .tickers(&["000000DD4".into(), "000000000".into()])
            .await
            .expect("tickers");
        assert_eq!(
            got,
            HashMap::from([("000000DD4".to_string(), "BRK.B".to_string())])
        );
        assert!(edgar.tickers(&[]).await.expect("none").is_empty());
    }
}
