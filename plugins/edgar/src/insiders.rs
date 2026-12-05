//! Forms 3, 4 and 5 through edgartools (`insiders.py`): one filing's
//! acceptance, issuer, reporting owner and Table I and II lines.

use serde_json::{Value, json};

use crate::edgartools::{Edgar, TIMEOUT, decode, module};
use crate::{EdgarError, Filing};

impl Edgar {
    /// `filing` read as an ownership form, `insiders.py`'s values: `accepted`
    /// the header's (New York, [`crate::accepted_utc`] reads it), `issuer_cik`,
    /// `issuer_name`, `symbol`, `plan_10b5_1`, `owner` and `lines`, empty where
    /// edgartools reads no Form 3, 4 or 5 in it. One request, one call.
    ///
    /// # Errors
    /// As [`Edgar::run`]; [`EdgarError::Decode`] for an answer that is no JSON.
    pub async fn ownership(&self, filing: &Filing) -> Result<Value, EdgarError> {
        decode(&self.ownership_json(filing).await?)
    }

    /// [`Edgar::ownership`]'s answer as Python's JSON text, which also names the accession.
    ///
    /// # Errors
    /// As [`Edgar::run`].
    pub async fn ownership_json(&self, filing: &Filing) -> Result<String, EdgarError> {
        let args = json!([
            filing.cik,
            filing.company,
            filing.form,
            filing.filed,
            filing.accession
        ]);
        self.run(&module!("insiders"), "parse", args, TIMEOUT).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edgartools::standin;

    const PARSE: &str = r#"
import json

def parse(filer, company, form, filed, accession):
    return json.dumps({"accession": accession, "form": form, "filed": filed, "filer": filer, "company": company,
                       "lines": [{"code": "P"}]})
"#;

    /// The index row's values reach Python and its JSON answers as values.
    #[tokio::test]
    #[ignore = "runs Python: python_gate.sh"]
    async fn a_filing_reaches_python_and_answers_its_json() {
        let edgar = standin("taji_edgar_insiders", PARSE);
        let filing = Filing {
            accession: "0000000003-26-000001".into(),
            cik: "320193".into(),
            company: None,
            form: "4".into(),
            filed: "2026-10-05".into(),
            accepted: None,
            period: None,
            items: Vec::new(),
            primary_doc_description: None,
            url: None,
            fiscal_year_end: None,
        };
        let parsed = edgar.ownership(&filing).await.expect("parsed");
        assert_eq!(
            parsed,
            serde_json::json!({"accession": "0000000003-26-000001", "form": "4", "filed": "2026-10-05",
                "filer": "320193", "company": null, "lines": [{"code": "P"}]})
        );
    }

    /// Under edgartools 6, `filing.obj()` on a Form 4 without XML raises
    /// `DataObjectError` instead of returning `None`; `insiders.py` still
    /// answers an empty `lines` payload, while `TransportError` 429 raises
    /// `RateLimited`, and `pd.NA` cells stay `None`.
    #[tokio::test]
    #[ignore = "runs Python: python_gate.sh"]
    async fn edgartools_6_no_xml_returns_empty_lines_and_rate_limit_raises() {
        use std::borrow::Cow;
        use taji_plugin::vendor::python::{CallError, Module};

        let (worker, _data) = crate::edgartools::direct_worker();
        let real = module!("insiders");
        let c: Option<String> = worker
            .call(&real, "cik", json!(["0000320193"]), TIMEOUT)
            .await
            .unwrap();
        assert_eq!(c.as_deref(), Some("320193"));

        let probe = Module {
            key: "taji_edgar_insiders_probe",
            file: "insiders_probe.py",
            source: Cow::Borrowed(
                r#"
import json
import pandas as pd
import taji_edgar_insiders as ins
from edgar.exceptions import DataObjectError, TransportError

class NoXmlFiling:
    def __init__(self, **kw):
        self.url = "https://www.sec.gov/x"
        self.header = None
    def obj(self):
        raise DataObjectError("Form 4 has no XML document")

class LimitedFiling(NoXmlFiling):
    def obj(self):
        raise TransportError("rate limited", status_code=429)

def check_no_xml():
    assert ins.text(pd.NA) is None
    assert ins.number(pd.NA) is None
    orig = ins.Filing
    ins.Filing = NoXmlFiling
    try:
        return json.loads(ins.parse("320193", None, "4", "2002-01-01", "0000320193-02-000001"))
    finally:
        ins.Filing = orig

def check_429():
    orig = ins.Filing
    ins.Filing = LimitedFiling
    try:
        return ins.parse("320193", None, "4", "2026-01-01", "0000320193-26-000001")
    finally:
        ins.Filing = orig
"#,
            ),
        };
        let got: Value = worker
            .call(&probe, "check_no_xml", json!([]), TIMEOUT)
            .await
            .unwrap();
        assert_eq!(got["lines"], json!([]));
        let limited = worker
            .call::<Value>(&probe, "check_429", json!([]), TIMEOUT)
            .await;
        assert_eq!(limited, Err(CallError::RateLimited));
    }
}
