//! `get_sec_filing_index` as `filings` rows, by symbol: `data.filings[]` of `filing_id`, `form_type`,
//! `description`, `date_filed`, `has_content`, `cik`, `accession_number`, and a `next` cursor that is never
//! followed. `get_sec_filing` as `filing_sections` rows, by accession: `data.table_of_contents.sections[]` of
//! `id`, `title`, `level`, and with a `section` word `data.section.content` on that section's row.
//!
//! The tool reads a `filing_id`, which the hub's ask (an accession) does not carry: a filings read notes each
//! accession's symbol ([`Known`]), and a sections read pages that symbol's index again to find the id. The
//! index states no acceptance instant, no period and no document URL, so those columns stay null.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use chrono::NaiveDate;
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::reference::{self, filing_sections, filings};
use taji_plugin::vendor::brokerage::traits::Raw;
use taji_robinhood_reads::market::raw_of;

use crate::mcp::calls::{DataCall, McpError, SecFiling, SecFilingIndex, data_of, rows_of};
use crate::mcp::market::keep;
use crate::mcp::session::McpSession;

pub const INDEX_FORMAT: &str = "robinhood.filings.v1";
pub const SECTIONS_FORMAT: &str = "robinhood.filing_sections.v1";

const INDEX: &str = "get_sec_filing_index";
const FILING: &str = "get_sec_filing";

/// Accessions this process has read off an index, each with the symbol it was listed under.
const KNOWN_CAP: usize = 20_000;

/// Why [`sections_raw`] read nothing: the filing is not one this provider serves, which the hub passes over,
/// or the venue refused a real call.
#[derive(Debug)]
pub enum SectionsError {
    Unserved(String),
    Venue(McpError),
}

impl From<McpError> for SectionsError {
    fn from(e: McpError) -> Self {
        Self::Venue(e)
    }
}

impl From<SectionsError> for McpError {
    fn from(e: SectionsError) -> Self {
        match e {
            SectionsError::Unserved(said) => Self::Vendor(said),
            SectionsError::Venue(e) => e,
        }
    }
}

#[derive(Default)]
pub struct Known(Mutex<HashMap<String, String>>);

impl Known {
    fn note(&self, frame: &Value) {
        let Ok(data) = data_of(INDEX, frame) else {
            return;
        };
        let Some(symbol) = word(&data["symbol"]) else {
            return;
        };
        let mut known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if known.len() >= KNOWN_CAP {
            known.clear();
        }
        for filing in data["filings"].as_array().into_iter().flatten() {
            if let Some(accession) = word(&filing["accession_number"]) {
                known.insert(accession, symbol.clone());
            }
        }
    }

    fn symbol_of(&self, accession: &str) -> Option<String> {
        let known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        known.get(accession).cloned()
    }
}

fn word(v: &Value) -> Option<String> {
    v.as_str().filter(|s| !s.is_empty()).map(str::to_string)
}

fn date(v: &Value) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(v.as_str()?.get(..10)?, "%Y-%m-%d").ok()
}

/// `symbol`'s first page of the index, noting each accession it lists.
///
/// # Errors
/// The venue's refusal, or [`McpError::Shape`] for a frame with no `filings`.
pub async fn index_raw(session: &McpSession, known: &Known, symbol: &str) -> Result<Raw, McpError> {
    let mut raw = raw_of(INDEX_FORMAT);
    let call = DataCall::SecFilingIndex(SecFilingIndex::new(symbol));
    let frame = keep(session, &mut raw, call).await?;
    check_index(&frame)?;
    known.note(&frame);
    Ok(raw)
}

/// The frame's filings, or the shape refusal where it carries none.
///
/// # Errors
/// [`McpError`] for a refusal, or a frame with no `filings`.
pub fn check_index(frame: &Value) -> Result<(), McpError> {
    rows_of(INDEX, &data_of(INDEX, frame)?, "filings").map(drop)
}

/// One index frame's filings as rows, known from the filing day's end, else `seen`; a filing with no
/// accession, CIK or form is dropped.
#[must_use]
pub fn index_rows(frame: &Value, seen: i64) -> Vec<filings::Row> {
    let Ok(data) = data_of(INDEX, frame) else {
        return Vec::new();
    };
    let symbols: Vec<String> = word(&data["symbol"]).into_iter().collect();
    (data["filings"].as_array().into_iter().flatten())
        .filter_map(|filing| {
            let filed = date(&filing["date_filed"]);
            Some(filings::Row {
                accession: word(&filing["accession_number"])?,
                cik: word(&filing["cik"])?,
                form: word(&filing["form_type"])?,
                symbols: symbols.clone(),
                knowable_utc: reference::knowable(None, filed, seen),
                filed,
                title: word(&filing["description"]),
                ..Default::default()
            })
        })
        .collect()
}

/// The entry of `accession` in an index frame's `data`.
fn entry<'a>(data: &'a Value, accession: &str) -> Option<&'a Value> {
    (data["filings"].as_array().into_iter().flatten())
        .find(|f| f["accession_number"].as_str() == Some(accession))
}

/// `accession`'s table of contents, and with `section` that section's text too: the index page it was
/// listed on, then each `get_sec_filing`.
///
/// # Errors
/// [`SectionsError::Unserved`] for an accession no filings read has listed, one off its symbol's first page, or
/// one whose `has_content` is false; the venue's refusal otherwise.
pub async fn sections_raw(
    session: &McpSession,
    known: &Known,
    accession: &str,
    section: Option<&str>,
) -> Result<Raw, SectionsError> {
    let symbol = known.symbol_of(accession).ok_or_else(|| {
        SectionsError::Unserved(format!(
            "robinhood-agentic names no filing {accession}: read the filer's filings first, whose first page of its index lists it"
        ))
    })?;
    let mut raw = raw_of(SECTIONS_FORMAT);
    let call = DataCall::SecFilingIndex(SecFilingIndex::new(&symbol));
    let index = keep(session, &mut raw, call).await?;
    let id = readable(&index, accession)?;
    let mut toc = SecFiling::new(&id);
    keep(session, &mut raw, DataCall::SecFiling(toc.clone())).await?;
    if let Some(section) = section {
        toc.section = Some(section.to_string());
        keep(session, &mut raw, DataCall::SecFiling(toc)).await?;
    }
    Ok(raw)
}

/// `accession`'s `filing_id` in `index`, refused where it is not listed or has no content.
fn readable(index: &Value, accession: &str) -> Result<String, SectionsError> {
    let data = data_of(INDEX, index)?;
    let listed = entry(&data, accession).ok_or_else(|| {
        SectionsError::Unserved(format!(
            "filing {accession} is no longer on the first page of {}'s index",
            word(&data["symbol"]).unwrap_or_default()
        ))
    })?;
    if listed["has_content"].as_bool() != Some(true) {
        return Err(SectionsError::Unserved(format!(
            "filing {accession} has no content: Robinhood reads only a filing whose index states has_content"
        )));
    }
    Ok(word(&listed["filing_id"])
        .ok_or_else(|| McpError::Shape(format!("{INDEX}: filing {accession} has no filing_id")))?)
}

/// The one frame [`sections_rows`] reads off `frames` (the index page, the table of contents and, where one
/// was asked, a section): `{filing_sections: {accession, filed, sections: [{id, title, level, text}]}}`.
///
/// # Errors
/// [`McpError`] for a frame that is not the tool's answer, or a filing the index does not list as readable.
pub fn sections_frame(frames: &[Value], accession: &str) -> Result<Value, McpError> {
    let [index, toc, rest @ ..] = frames else {
        return Err(McpError::Shape(format!("{FILING}: no table of contents")));
    };
    readable(index, accession).map_err(McpError::from)?;
    let data = data_of(INDEX, index)?;
    let filed = entry(&data, accession).and_then(|f| word(&f["date_filed"]));
    let toc = data_of(FILING, toc)?;
    let mut sections: Vec<Value> = rows_of(FILING, &toc["table_of_contents"], "sections")?
        .iter()
        .filter_map(|s| {
            Some(json!({"id": word(&s["id"])?, "title": word(&s["title"]),
                "level": s["level"].as_i64(), "text": null}))
        })
        .collect();
    for frame in rest {
        let one = &data_of(FILING, frame)?["section"];
        let (Some(id), Some(text)) = (word(&one["section_id"]), one["content"].as_str()) else {
            return Err(McpError::Shape(format!("{FILING}: no section content")));
        };
        match sections.iter_mut().find(|s| s["id"] == id.as_str()) {
            Some(row) => row["text"] = text.into(),
            None => sections.push(
                json!({"id": id, "title": word(&one["section_title"]), "level": null, "text": text}),
            ),
        }
    }
    Ok(json!({"filing_sections": {"accession": accession, "filed": filed, "sections": sections}}))
}

/// [`sections_frame`]'s rows, known from the filing day's end, else `seen`.
#[must_use]
pub fn sections_rows(frame: &Value, seen: i64) -> Vec<filing_sections::Row> {
    let body = &frame["filing_sections"];
    let Some(accession) = word(&body["accession"]) else {
        return Vec::new();
    };
    let knowable_utc = reference::knowable(None, date(&body["filed"]), seen);
    (body["sections"].as_array().into_iter().flatten())
        .filter_map(|s| {
            Some(filing_sections::Row {
                accession: accession.clone(),
                knowable_utc,
                id: word(&s["id"])?,
                title: word(&s["title"]).unwrap_or_default(),
                level: s["level"].as_i64(),
                text: word(&s["text"]),
                ..Default::default()
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(data: &Value) -> Value {
        json!({"result": {"structuredContent": {"data": data}}})
    }

    fn index() -> Value {
        frame(&json!({"symbol": "SYNA", "next": "c2", "filings": [
            {"filing_id": "f-1", "form_type": "10-K", "description": "Annual report",
             "date_filed": "2026-02-10", "has_content": true, "cik": "9000001",
             "accession_number": "0009000001-26-000001"},
            {"filing_id": "f-2", "form_type": "10-Q", "description": "Quarterly report",
             "date_filed": "2025-05-01T00:00:00Z", "has_content": false, "cik": "9000001",
             "accession_number": "0009000001-25-000002"},
            {"form_type": "8-K", "cik": "9000001"}
        ]}))
    }

    fn toc() -> Value {
        frame(
            &json!({"table_of_contents": {"filing_id": "f-1", "form_type": "10-K", "sections": [
                {"id": "item-1", "title": "Business", "level": 1},
                {"id": "item-1a", "title": "Risk Factors", "level": 2}
            ]}}),
        )
    }

    fn section() -> Value {
        frame(
            &json!({"section": {"filing_id": "f-1", "form_type": "10-K", "section_id": "item-1a",
            "section_title": "Risk Factors", "content": "We depend on one supplier."}}),
        )
    }

    /// The index is its filings, most recent first, one with no accession dropped, each filled as
    /// `Facts` declares and remembered under its symbol; a frame with none is a shape error.
    #[test]
    fn an_index_frame_is_its_filings_in_the_tools_order_or_a_shape_error() {
        use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass};
        check_index(&index()).unwrap();
        let rows = index_rows(&index(), 99);
        crate::source::tests::holds(InstrumentClass::Equity, DataProduct::Filings, &rows);
        let known = Known::default();
        known.note(&index());
        assert_eq!(
            known.symbol_of("0009000001-26-000001").as_deref(),
            Some("SYNA")
        );
        assert_eq!(known.symbol_of("nope"), None);
        let accessions: Vec<_> = rows.iter().map(|r| r.accession.as_str()).collect();
        assert_eq!(
            accessions,
            ["0009000001-26-000001", "0009000001-25-000002"],
            "most recent first, a filing with no accession dropped"
        );
        let a = &rows[0];
        assert_eq!((a.cik.as_str(), a.form.as_str()), ("9000001", "10-K"));
        assert_eq!(a.symbols, ["SYNA"]);
        assert_eq!(a.title.as_deref(), Some("Annual report"));
        assert_eq!(a.filed, NaiveDate::from_ymd_opt(2026, 2, 10));
        assert_eq!(a.knowable_utc, reference::knowable(None, a.filed, 99));
        assert_eq!(
            (a.period, a.url.as_deref(), a.company.as_deref()),
            (None, None, None)
        );
        assert_eq!(rows[1].filed, NaiveDate::from_ymd_opt(2025, 5, 1));

        let without = frame(&json!({}));
        assert!(check_index(&without).is_err(), "no filings");
        assert!(index_rows(&without, 1).is_empty(), "no filings");
    }

    /// A filing's sections as `Facts` declares them, the asked one alone with its text: a
    /// mis-decoded id is matched, and markdown kept, as given. A filing without content, or off
    /// the index's first page, is refused naming it.
    #[test]
    fn sections_carry_the_asked_sections_text_alone_or_the_filing_is_refused() {
        use taji_plugin::vendor::brokerage::{DataProduct, InstrumentClass};
        let acc = "0009000001-26-000001";
        let garbled = frame(
            &json!({"table_of_contents": {"filing_id": "f-1", "form_type": "10-K",
            "sections": [{"id": "item-7-â-md&a", "title": "Item 7 â MD&A", "level": 1},
                         {"id": "item-8", "title": "Statements", "level": 3}]}}),
        );
        let markdown = frame(&json!({"section": {"filing_id": "f-1", "form_type": "10-K",
            "section_id": "item-7-â-md&a", "section_title": "Item 7 â MD&A",
            "content": "## Results\n\n| a | b |\n|---|---|\n"}}));
        for (case, frames, want) in [
            (
                "a section asked",
                vec![index(), toc(), section()],
                [
                    ("item-1", "Business", Some(1), None),
                    (
                        "item-1a",
                        "Risk Factors",
                        Some(2),
                        Some("We depend on one supplier."),
                    ),
                ],
            ),
            (
                "none asked",
                vec![index(), toc()],
                [
                    ("item-1", "Business", Some(1), None),
                    ("item-1a", "Risk Factors", Some(2), None),
                ],
            ),
            (
                "a mis-decoded id and markdown",
                vec![index(), garbled, markdown],
                [
                    (
                        "item-7-â-md&a",
                        "Item 7 â MD&A",
                        Some(1),
                        Some("## Results\n\n| a | b |\n|---|---|\n"),
                    ),
                    ("item-8", "Statements", Some(3), None),
                ],
            ),
        ] {
            let rows = sections_rows(&sections_frame(&frames, acc).expect(case), 99);
            let got: Vec<_> = rows
                .iter()
                .map(|r| (r.id.as_str(), r.title.as_str(), r.level, r.text.as_deref()))
                .collect();
            assert_eq!(got, want, "{case}");
            if want.iter().any(|(.., text)| text.is_some()) {
                crate::source::tests::holds(
                    InstrumentClass::Equity,
                    DataProduct::FilingSections,
                    &rows,
                );
            }
            let filed = NaiveDate::from_ymd_opt(2026, 2, 10);
            for row in &rows {
                assert_eq!(row.accession, acc, "{case}");
                assert_eq!(
                    row.knowable_utc,
                    reference::knowable(None, filed, 99),
                    "{case}"
                );
            }
        }

        for (accession, why) in [
            ("0009000001-25-000002", "no content"),
            ("0009000001-20-000009", "no longer on the first page"),
        ] {
            let e = sections_frame(&[index(), toc()], accession).unwrap_err();
            let said = e.to_string();
            assert!(said.contains(accession) && said.contains(why), "{said}");
        }
    }
}
