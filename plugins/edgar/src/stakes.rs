//! A Schedule 13D or 13G's reporting persons through edgartools
//! (`stakes.py`), one filing a call.

use serde::Deserialize;
use serde_json::json;

use crate::edgartools::{Edgar, TIMEOUT, decode, module};
use crate::{EdgarError, Filing};

/// One reporting person of a schedule's cover page; a figure the filing
/// leaves out is `None`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Person {
    /// Unpadded; `None` where the person has none.
    pub cik: Option<String>,
    pub name: Option<String>,
    /// The aggregate amount beneficially owned.
    pub shares: Option<i64>,
    /// The percent of class, as filed (`7.8`).
    pub percent: Option<String>,
}

/// One schedule: what its cover and its header state.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Schedule {
    /// The SGML header's acceptance, `YYYY-MM-DD HH:MM:SS` New York time
    /// ([`crate::accepted_utc`]); `None` where the header states none.
    pub accepted: Option<String>,
    /// Why edgartools could not read the filing; the other fields are then
    /// empty.
    pub error: Option<String>,
    /// False for a filing before SEC's structured XML: its header's filers
    /// and no figures.
    #[serde(default)]
    pub structured: bool,
    #[serde(default)]
    pub issuer_cik: Option<String>,
    #[serde(default)]
    pub issuer_name: Option<String>,
    #[serde(default)]
    pub cusip: Option<String>,
    /// `YYYY-MM-DD`.
    #[serde(default)]
    pub event_date: Option<String>,
    /// A 13D's Item 4.
    #[serde(default)]
    pub purpose: Option<String>,
    /// As the form's name states it.
    #[serde(default)]
    pub amendment_number: Option<i64>,
    #[serde(default)]
    pub persons: Vec<Person>,
}

impl Edgar {
    /// `filing`'s schedule: a Schedule 13D or 13G of the index.
    ///
    /// # Errors
    /// As [`Edgar::run`].
    pub async fn schedule(&self, filing: &Filing) -> Result<Schedule, EdgarError> {
        decode(&self.schedule_json(filing).await?)
    }

    /// [`Edgar::schedule`]'s answer as Python's JSON, which also names the accession.
    ///
    /// # Errors
    /// As [`Edgar::run`].
    pub async fn schedule_json(&self, filing: &Filing) -> Result<String, EdgarError> {
        let args = json!([
            filing.accession,
            filing.cik,
            filing.company,
            filing.form,
            filing.filed
        ]);
        self.run_json(&module!("stakes"), "schedule", args, TIMEOUT)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edgartools::standin;

    const STANDIN: &str = r#"
def schedule(accession, cik, company, form, filed):
    if accession == "bad":
        return {"accepted": None, "error": "ValueError: no XML"}
    return {"accepted": "2024-02-13 16:30:00", "error": None, "structured": True, "issuer_cik": cik,
            "issuer_name": company, "cusip": "000000AA0", "event_date": filed, "purpose": None,
            "amendment_number": None,
            "persons": [{"cik": None, "name": form, "shares": 5, "percent": "7.8"}]}
"#;

    fn filing(accession: &str) -> Filing {
        Filing {
            accession: accession.into(),
            cik: "320193".into(),
            company: Some("Apple Inc.".into()),
            form: "SCHEDULE 13G".into(),
            filed: "2024-02-13".into(),
            accepted: None,
            period: None,
            items: Vec::new(),
            primary_doc_description: None,
            url: None,
            fiscal_year_end: None,
        }
    }

    /// The filing's identity reaches Python as asked, a schedule reads its
    /// persons, and a filing Python could not read answers its error.
    #[tokio::test]
    #[ignore = "runs Python: python_gate.sh"]
    async fn a_schedule_reads_its_persons_and_an_unreadable_one_its_error() {
        let edgar = standin("taji_edgar_stakes_standin", STANDIN);
        let got = edgar.schedule(&filing("x")).await.expect("schedule");
        assert_eq!(got.accepted.as_deref(), Some("2024-02-13 16:30:00"));
        assert_eq!(got.issuer_name.as_deref(), Some("Apple Inc."));
        assert_eq!(
            got.persons,
            [Person {
                cik: None,
                name: Some("SCHEDULE 13G".into()),
                shares: Some(5),
                percent: Some("7.8".into())
            }]
        );
        let bad = edgar.schedule(&filing("bad")).await.expect("schedule");
        assert_eq!(bad.error.as_deref(), Some("ValueError: no XML"));
        assert!(bad.persons.is_empty() && !bad.structured);
    }
}
