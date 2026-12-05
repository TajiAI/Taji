//! A filing's statements through edgartools (`fundamentals.py`): the income,
//! balance and cash flow face rows as filed, each with the standard edgartools
//! maps it to, and the cover's share count.

use std::collections::BTreeMap;
use std::time::Duration;

use serde::Deserialize;
use serde_json::json;

use crate::EdgarError;
use crate::edgartools::{Edgar, decode, module};

/// A first call imports edgar and fetches a full submission (one FY25 10-K
/// took 13 s).
const STATEMENTS_TIMEOUT: Duration = Duration::from_secs(120);

/// One filing's statements.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Statements {
    /// The SGML header's acceptance, `YYYY-MM-DD HH:MM:SS` New York time
    /// ([`crate::accepted_utc`]).
    pub accepted_et: Option<String>,
    pub items: Vec<Item>,
}

/// One statement row.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Item {
    /// `income`, `balance`, `cash_flow`, or `cover` for the share count.
    pub statement: String,
    /// The filed concept, `us-gaap_Revenues`.
    pub concept: String,
    /// edgartools' standard id, `Revenue`; none where it maps the row to none
    /// (AAPL's change in receivables).
    pub standard: Option<String>,
    /// The confidence of the mapping that chose `standard`; none without one.
    pub confidence: Option<f64>,
    /// Raw XBRL values as decimal text, keyed as edgartools keys periods
    /// (`duration_<start>_<end>`, `instant_<date>`): dollars, the cover's
    /// shares.
    pub values: BTreeMap<String, String>,
}

impl Edgar {
    /// `accession`'s statements; a filing without XBRL has no items.
    ///
    /// # Errors
    /// As [`Edgar::run`].
    pub async fn statements(&self, accession: &str) -> Result<Statements, EdgarError> {
        decode(&self.statements_json(accession).await?)
    }

    /// [`Edgar::statements`]' answer as Python's JSON, which also names the
    /// `accession`.
    ///
    /// # Errors
    /// As [`Edgar::run`].
    pub async fn statements_json(&self, accession: &str) -> Result<String, EdgarError> {
        self.run_json(
            &module!("fundamentals"),
            "statements",
            json!([accession]),
            STATEMENTS_TIMEOUT,
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edgartools::standin;

    const STANDIN: &str = r#"
def statements(accession):
    if accession == "none":
        return {"accepted_et": None, "items": []}
    return {"accepted_et": "2022-04-28 18:00:00", "items": [
        {"statement": "income", "concept": "us-gaap_Revenues", "standard": "Revenue", "confidence": 1.0,
         "values": {"duration_2021-12-26_2022-03-26": "100000000000"}},
        {"statement": "cover", "concept": "dei:EntityCommonStockSharesOutstanding", "standard": "SharesOutstanding",
         "confidence": None, "values": {"instant_2022-04-15": "16000000000"}},
        {"statement": "cash_flow", "concept": "us-gaap_IncreaseDecreaseInAccountsReceivable", "standard": None,
         "confidence": None, "values": {"duration_2021-09-26_2022-03-26": "-1"}}]}
"#;

    /// Python's plain values arrive as typed items, a row edgartools maps to
    /// no standard with none; a filing without XBRL has none.
    #[tokio::test]
    #[ignore = "runs Python: python_gate.sh"]
    async fn statements_arrive_as_items() {
        let edgar = standin("taji_edgar_fundamentals_standin", STANDIN);
        let got = edgar
            .statements("0000000001-22-000001")
            .await
            .expect("statements");
        assert_eq!(got.accepted_et.as_deref(), Some("2022-04-28 18:00:00"));
        assert_eq!(got.items.len(), 3);
        assert_eq!(got.items[0].confidence, Some(1.0));
        assert_eq!(got.items[1].confidence, None);
        assert_eq!(got.items[2].standard, None);
        assert_eq!(
            got.items[0]
                .values
                .get("duration_2021-12-26_2022-03-26")
                .map(String::as_str),
            Some("100000000000")
        );
        assert!(
            edgar
                .statements("none")
                .await
                .expect("none")
                .items
                .is_empty()
        );
    }

    /// Under edgartools 6, `confidence` reads `ReverseIndex.lookup` (not the
    /// 3-tuple `_apply_industry_override` now returns); `ACCESSION` validation
    /// makes a malformed accession raise `LookupError` before any SEC lookup.
    #[tokio::test]
    #[ignore = "runs Python: python_gate.sh"]
    async fn edgartools_6_confidence_with_industry_and_bad_accession() {
        use std::borrow::Cow;
        use taji_plugin::vendor::python::Module;

        let (worker, _data) = crate::edgartools::direct_worker();
        let real = module!("fundamentals");
        let n: Option<String> = worker
            .call(&real, "number", json!([1]), STATEMENTS_TIMEOUT)
            .await
            .unwrap();
        assert_eq!(n.as_deref(), Some("1"));

        let probe = Module {
            key: "taji_edgar_fundamentals_probe",
            file: "fundamentals_probe.py",
            source: Cow::Borrowed(
                r#"
import taji_edgar_fundamentals as f
from edgar.xbrl.standardization.reverse_index import get_reverse_index

def check():
    idx = get_reverse_index()
    assert f.confidence(idx, "us-gaap_Revenues", "Banks") == 1.0
    assert f.confidence(idx, "us-gaap_PremiumsEarnedNet", "Banks") == 0.5
    assert f.confidence(idx, "us-gaap_DoesNotExist", "Banks") is None
    try:
        f.statements("bad")
        raise AssertionError("expected LookupError")
    except LookupError as e:
        assert "bad" in str(e)
    return True
"#,
            ),
        };
        let ok: bool = worker
            .call(&probe, "check", json!([]), STATEMENTS_TIMEOUT)
            .await
            .unwrap();
        assert!(ok);
    }
}
