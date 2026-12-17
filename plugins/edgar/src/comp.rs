//! A DEF 14A's summary compensation table through edgartools (`comp.py`),
//! one filing a call.

use serde::Deserialize;
use serde_json::json;

use crate::edgartools::{Edgar, TIMEOUT, decode, module};
use crate::{EdgarError, Filing};

/// One executive's row of one fiscal year, each cell as filed: `None` where
/// the table leaves it blank.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Pay {
    pub name: Option<String>,
    pub title: Option<String>,
    pub year: i64,
    pub salary: Option<i64>,
    pub bonus: Option<i64>,
    pub stock_awards: Option<i64>,
    pub option_awards: Option<i64>,
    pub non_equity: Option<i64>,
    pub pension_change: Option<i64>,
    pub other: Option<i64>,
    pub total: Option<i64>,
}

/// One proxy statement's table.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Table {
    /// The SGML header's acceptance, `YYYY-MM-DD HH:MM:SS` New York time
    /// ([`crate::accepted_utc`]); `None` where the header states none.
    pub accepted: Option<String>,
    /// Why there are no rows: edgartools found no table or could not read it.
    pub error: Option<String>,
    pub rows: Vec<Pay>,
}

impl Edgar {
    /// `filing`'s summary compensation table: a DEF 14A of the index.
    ///
    /// # Errors
    /// As [`Edgar::run`].
    pub async fn comp(&self, filing: &Filing) -> Result<Table, EdgarError> {
        decode(&self.comp_json(filing).await?)
    }

    /// [`Edgar::comp`]'s answer as Python's JSON, which also names the accession.
    ///
    /// # Errors
    /// As [`Edgar::run`].
    pub async fn comp_json(&self, filing: &Filing) -> Result<String, EdgarError> {
        let args = json!([
            filing.accession,
            filing.cik,
            filing.company,
            filing.form,
            filing.filed
        ]);
        self.run_json(&module!("comp"), "comp", args, TIMEOUT).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edgartools::standin;

    const STANDIN: &str = r#"
def comp(accession, cik, company, form, filed):
    if accession == "bad":
        return {"accepted": None, "rows": [], "error": "no summary compensation table"}
    return {"accepted": "2025-01-10 16:00:00", "error": None,
            "rows": [{"name": "Pat Example", "title": "CEO", "year": 2024, "salary": 3000000, "bonus": None,
                      "stock_awards": 57000000, "option_awards": None, "non_equity": 12000000,
                      "pension_change": None, "other": 1500000, "total": 74000000}]}
"#;

    fn filing(accession: &str) -> Filing {
        Filing {
            accession: accession.into(),
            cik: "320193".into(),
            company: None,
            form: "DEF 14A".into(),
            filed: "2025-01-10".into(),
            accepted: None,
            period: None,
            items: Vec::new(),
            primary_doc_description: None,
            url: None,
            fiscal_year_end: None,
        }
    }

    /// A blank cell stays `None`, and a filing with no readable table answers
    /// why.
    #[tokio::test]
    #[ignore = "runs Python: python_gate.sh"]
    async fn a_table_keeps_a_blank_cell_null_and_an_unreadable_one_says_why() {
        let edgar = standin("taji_edgar_comp_standin", STANDIN);
        let got = edgar.comp(&filing("x")).await.expect("comp");
        assert_eq!(got.accepted.as_deref(), Some("2025-01-10 16:00:00"));
        assert_eq!(got.rows.len(), 1);
        let pay = &got.rows[0];
        assert_eq!(
            (pay.year, pay.salary, pay.bonus),
            (2024, Some(3_000_000), None)
        );
        assert_eq!(pay.total, Some(74_000_000));
        let bad = edgar.comp(&filing("bad")).await.expect("comp");
        assert!(bad.rows.is_empty());
        assert_eq!(bad.error.as_deref(), Some("no summary compensation table"));
    }

    /// `pd.NA` in nullable DataFrame cells maps to `None`, never `TypeError`
    /// or `"<NA>"`.
    #[tokio::test]
    #[ignore = "runs Python: python_gate.sh"]
    async fn nullable_na_cells_stay_none() {
        use std::borrow::Cow;
        use taji_plugin::vendor::python::Module;

        let (worker, _data) = crate::edgartools::direct_worker();
        let real = module!("comp");
        let t: Option<String> = worker
            .call(&real, "text", json!(["  Pat  Example  "]), TIMEOUT)
            .await
            .unwrap();
        assert_eq!(t.as_deref(), Some("Pat Example"));

        let probe = Module {
            key: "taji_edgar_comp_probe",
            file: "comp_probe.py",
            source: Cow::Borrowed(
                r#"
import pandas as pd
import taji_edgar_comp as c

def check():
    assert c.text(pd.NA) is None
    assert c.dollars(pd.NA) is None
    return True
"#,
            ),
        };
        let ok: bool = worker
            .call(&probe, "check", json!([]), TIMEOUT)
            .await
            .unwrap();
        assert!(ok);
    }
}
