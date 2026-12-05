//! A filing's sections through edgartools (`sections.py`): its contents, or
//! one section's text.

use serde::Deserialize;
use serde_json::json;

use crate::EdgarError;
use crate::edgartools::{Edgar, TIMEOUT, module};

/// One section of a filing, in the filing's own order.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Section {
    /// The item lowercased without spaces (`item1a`, `item5.02`), `document`
    /// for a form with no items.
    pub id: String,
    /// The item's heading as the filing states it.
    pub title: String,
    /// The filing's own text; set only on the section asked for.
    pub text: Option<String>,
    /// edgartools found no text for the item.
    pub failed: bool,
}

/// A filing's contents, or the one section asked for.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FilingSections {
    pub accession: String,
    /// Unpadded (`320193`).
    pub cik: String,
    pub form: String,
    /// `YYYY-MM-DD`.
    pub filed: String,
    /// The SGML header's acceptance, `YYYY-MM-DD HH:MM:SS` in New York
    /// ([`crate::accepted_utc`]); null before 2001.
    pub accepted: Option<String>,
    pub sections: Vec<Section>,
}

impl Edgar {
    /// `accession`'s sections, the text only on the one named `section`
    /// (an empty list where it names none); `None` where EDGAR holds no such
    /// filing.
    ///
    /// # Errors
    /// As [`Edgar::run`].
    pub async fn sections(
        &self,
        accession: &str,
        section: Option<&str>,
    ) -> Result<Option<FilingSections>, EdgarError> {
        let args = json!([accession, section]);
        self.run(&module!("sections"), "sections", args, TIMEOUT)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plain values: a 10-K of two items and an unknown filing.
    const SECTIONS: &str = r#"
def sections(accession, section):
    if accession != "a-1":
        return None
    rows = [{"id": "item1", "title": "Item 1. Business", "text": None, "failed": False},
            {"id": "item1a", "title": "Item 1A. Risk Factors", "text": None, "failed": True}]
    for r in rows:
        if r["id"] == section:
            r["text"] = "the text"
    return {"accession": accession, "cik": "320193", "form": "10-K", "filed": "2025-10-31",
            "accepted": "2025-10-31 06:00:00", "sections": rows}
"#;

    fn standin() -> Edgar {
        crate::edgartools::standin("taji_edgar_sections", SECTIONS)
    }

    /// The text rides only the asked section; an unknown filing is `None`.
    #[tokio::test]
    #[ignore = "runs Python: python_gate.sh"]
    async fn a_section_asked_for_carries_its_text() {
        let edgar = standin();
        let all = edgar
            .sections("a-1", None)
            .await
            .expect("sections")
            .expect("known");
        assert_eq!(
            (all.cik.as_str(), all.accepted.as_deref()),
            ("320193", Some("2025-10-31 06:00:00"))
        );
        assert!(all.sections.iter().all(|s| s.text.is_none()));
        assert!(all.sections[1].failed);
        let one = edgar
            .sections("a-1", Some("item1"))
            .await
            .expect("sections")
            .expect("known");
        assert_eq!(one.sections[0].text.as_deref(), Some("the text"));
        assert_eq!(edgar.sections("zz", None).await.expect("none"), None);
    }

    /// Under edgartools 6, `report[item]` raising `SectionNotFoundError` marks
    /// the section failed (and a missing asked section answers `sections == []`,
    /// which `source::sections` turns into `NotListed`); `filing.obj()` raising
    /// `DataObjectError` or `TenK.items` raising `ParsingError` falls back to
    /// `document`; `TransportError` propagates.
    #[tokio::test]
    #[ignore = "runs Python: python_gate.sh"]
    async fn edgartools_6_section_not_found_data_object_error_and_transport_error() {
        use std::borrow::Cow;
        use taji_plugin::vendor::python::{CallError, Module};

        let (worker, _data) = crate::edgartools::direct_worker();
        let real = module!("sections");
        let id: String = worker
            .call(&real, "item_id", json!(["Item 1A"]), TIMEOUT)
            .await
            .unwrap();
        assert_eq!(id, "item1a");

        let probe = Module {
            key: "taji_edgar_sections_probe",
            file: "sections_probe.py",
            source: Cow::Borrowed(
                r#"
import taji_edgar_sections as sec
from edgar.company_reports import TenK
from edgar.exceptions import DataObjectError, ParsingError, SectionNotFoundError, TransportError

class StubTenK(TenK):
    def __init__(self, fail_transport=False, fail_parse=False):
        self.fail_transport = fail_transport
        self.fail_parse = fail_parse
    @property
    def items(self):
        if self.fail_parse:
            raise ParsingError("bad html")
        return ["Item 1", "Item 1A"]
    def __getitem__(self, key):
        if self.fail_transport:
            raise TransportError("reset", status_code=503)
        if key == "Item 1A":
            raise SectionNotFoundError("no Item 1A")
        return "Item 1. Business\n\nBody."
    def get(self, key, default=None):
        return self[key] if key != "Item 1A" else default

class StubFiling:
    def __init__(self, mode):
        self.mode = mode
        self.header = None
        self.cik = 320193
        self.form = "10-K" if mode != "noxml" else "4"
        self.filing_date = "2025-10-31"
    def obj(self):
        if self.mode == "noxml":
            raise DataObjectError("no XML")
        return StubTenK(fail_transport=(self.mode == "transport"), fail_parse=(self.mode == "parse"))
    def text(self):
        return "Whole filing text"

def check_not_found_and_noxml():
    orig = sec.get_by_accession_number
    try:
        sec.get_by_accession_number = lambda acc: StubFiling("tenk")
        all_rows = sec.sections("0000000001-25-000001", None)
        assert all_rows["sections"][1]["failed"] is True
        assert all_rows["sections"][1]["text"] is None
        missing = sec.sections("0000000001-25-000001", "item99")
        assert missing["sections"] == []

        sec.get_by_accession_number = lambda acc: StubFiling("noxml")
        doc = sec.sections("0000320193-02-000001", "document")
        assert doc["sections"] == [{"id": "document", "title": "4", "text": "Whole filing text", "failed": False}]

        sec.get_by_accession_number = lambda acc: StubFiling("parse")
        parsed = sec.sections("0000000001-25-000001", "document")
        assert parsed["sections"] == [{"id": "document", "title": "10-K", "text": "Whole filing text", "failed": False}]
        return True
    finally:
        sec.get_by_accession_number = orig

def check_transport():
    orig = sec.get_by_accession_number
    sec.get_by_accession_number = lambda acc: StubFiling("transport")
    try:
        return sec.sections("0000000001-25-000001", None)
    finally:
        sec.get_by_accession_number = orig
"#,
            ),
        };
        let ok: bool = worker
            .call(&probe, "check_not_found_and_noxml", json!([]), TIMEOUT)
            .await
            .unwrap();
        assert!(ok);
        let err = worker
            .call::<serde_json::Value>(&probe, "check_transport", json!([]), TIMEOUT)
            .await;
        assert!(
            matches!(&err, Err(CallError::Python(why)) if why.contains("TransportError")),
            "{err:?}"
        );
    }
}
