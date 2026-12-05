//! The `filing_sections` product: a filing's contents, one section's text,
//! and a 10-K's Item 1A against the prior 10-K's, off edgartools
//! ([`crate::Edgar::sections`]). Read through: edgartools' disk cache
//! holds the documents, so neither the contents nor a text is stored.

use std::collections::HashSet;

use crate::{Filing, FilingSections, Who, accepted_utc};
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::reference::{filing_sections, knowable};

use super::Edgar;
use super::error;
use super::filings::{index, knowable_at};
use super::fundamentals::date;
use taji_plugin::Cx;
use taji_plugin::vendor::Unit;
use taji_plugin::vendor::VendorError;

/// The risk factors' section, and the kernel's diff of it against the prior
/// 10-K's, listed after it on a 10-K that has a prior.
const RISK: &str = "item1a";
const CHANGES: &str = "item1a-changes";
const CHANGES_TITLE: &str = "Risk factors: what changed";

/// `accession`'s sections off edgartools, the text on `section`'s row.
async fn fetch(
    source: &Edgar,
    cx: &Cx,
    accession: &str,
    section: Option<&str>,
) -> Result<FilingSections, VendorError> {
    let edgar = source.client()?;
    let (a, s) = (accession.to_string(), section.map(str::to_string));
    cx.call(async move { edgar.sections(&a, s.as_deref()).await.map_err(error) })
        .await?
        .ok_or_else(|| VendorError::NotListed {
            provider: crate::provider(),
            symbol: accession.to_string(),
        })
}

/// The issuer's latest 10-K accepted before `filing`'s: its index's newest
/// 10-K other than `filing` knowable earlier.
async fn prior_10k(
    source: &Edgar,
    cx: &Cx,
    filing: &FilingSections,
) -> Result<Option<Filing>, VendorError> {
    let Ok(cik) = filing.cik.parse() else {
        return Ok(None);
    };
    let mine = knowable(
        filing.accepted.as_deref().and_then(accepted_utc),
        date(&json!(filing.filed)),
        i64::MAX,
    );
    let all = index(source, cx, &Who::Cik(cik), Some(mine)).await?;
    Ok(all
        .iter()
        .filter(|f| f.form == "10-K" && f.accession != filing.accession && knowable_at(f) < mine)
        .max_by_key(|f| knowable_at(f))
        .cloned())
}

/// A filing's text in paragraphs: split on blank lines, whitespace collapsed.
fn paragraphs(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut open: Vec<&str> = Vec::new();
    for line in text.lines().chain(std::iter::once("")) {
        if line.trim().is_empty() {
            if !open.is_empty() {
                found.push(open.join(" "));
                open.clear();
            }
        } else {
            open.extend(line.split_whitespace());
        }
    }
    found
}

/// The paragraphs of `this` not in `prior`, then those of `prior` not in
/// `this`, each once, in text order.
fn diff(this: &str, prior: &str) -> (Vec<String>, Vec<String>) {
    let (now, before) = (paragraphs(this), paragraphs(prior));
    let only = |from: &[String], other: &[String]| {
        let other: HashSet<&String> = other.iter().collect();
        let mut seen = HashSet::new();
        from.iter()
            .filter(|p| !other.contains(p) && seen.insert(*p))
            .cloned()
            .collect::<Vec<_>>()
    };
    (only(&now, &before), only(&before, &now))
}

fn row(section: &crate::Section, level: i64) -> Value {
    json!({ "id": section.id, "title": section.title, "level": level, "text": section.text,
        "failed": section.failed, "added": [], "removed": [], "prior_accession": null,
        "prior_filed": null })
}

/// The `get/filing_sections` body of an ask naming `accession` and optionally
/// one `section`: `rows`, each a section's values, with the filing's
/// acceptance as `accepted_utc`.
pub(super) async fn read(source: &Edgar, cx: &Cx, ask: &Unit) -> Result<Value, VendorError> {
    let word = |name: &str| {
        ask.words
            .get(name)
            .map(|w| w.trim())
            .filter(|w| !w.is_empty())
    };
    let accession = word("accession")
        .ok_or_else(|| VendorError::Ask("get/filing_sections needs accession".into()))?;
    let section = word("section").map(str::to_lowercase);
    let changes = section.as_deref() == Some(CHANGES);
    let filing = fetch(
        source,
        cx,
        accession,
        if changes {
            Some(RISK)
        } else {
            section.as_deref()
        },
    )
    .await?;
    if changes && filing.form != "10-K" {
        return Err(VendorError::Ask(format!(
            "{CHANGES} is a 10-K's; {accession} is a {}",
            filing.form
        )));
    }
    let mut rows: Vec<Value> = filing.sections.iter().map(|s| row(s, 1)).collect();
    if changes || (section.is_none() && filing.form == "10-K") {
        let prior = prior_10k(source, cx, &filing).await?;
        let mut diffed = json!({ "id": CHANGES, "title": CHANGES_TITLE, "level": 2, "text": null,
            "failed": false, "added": [], "removed": [],
            "prior_accession": prior.as_ref().map(|p| &p.accession),
            "prior_filed": prior.as_ref().map(|p| &p.filed) });
        if changes {
            let this = filing.sections.first().and_then(|s| s.text.as_deref());
            let before = match &prior {
                Some(prior) => fetch(source, cx, &prior.accession, Some(RISK))
                    .await?
                    .sections
                    .first()
                    .and_then(|s| s.text.clone()),
                None => None,
            };
            if let (Some(this), Some(before)) = (this, &before) {
                let (added, removed) = diff(this, before);
                diffed["added"] = json!(added);
                diffed["removed"] = json!(removed);
            } else if this.is_none() || prior.is_some() {
                diffed["failed"] = json!(true);
            }
            rows = vec![diffed];
        } else if prior.is_some()
            && let Some(at) = rows.iter().position(|r| r["id"] == RISK)
        {
            rows.insert(at + 1, diffed);
        }
    }
    if rows.is_empty() {
        return Err(VendorError::NotListed {
            provider: crate::provider(),
            symbol: format!("{accession} {}", section.unwrap_or_default()),
        });
    }
    Ok(json!({
        "accession": filing.accession, "cik": filing.cik, "form": filing.form, "filed": filing.filed,
        "accepted_utc": filing.accepted.as_deref().and_then(accepted_utc), "rows": rows,
    }))
}

/// The `filing_sections` rows `raw` (a [`read`] body) holds, each knowable at
/// its filing's acceptance, else the end of its filing date, else
/// `first_seen`; a section edgartools could not extract says so.
pub(crate) fn filing_sections_rows(raw: &Value, first_seen: i64) -> Vec<filing_sections::Row> {
    let text = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let list = |v: &Value| -> Vec<String> {
        v.as_array()
            .into_iter()
            .flatten()
            .filter_map(text)
            .collect()
    };
    let knowable_utc = knowable(
        raw["accepted_utc"].as_i64(),
        date(&raw["filed"]),
        first_seen,
    );
    let Some(accession) = text(&raw["accession"]) else {
        return Vec::new();
    };
    raw["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            Some(filing_sections::Row {
                accession: accession.clone(),
                knowable_utc,
                id: text(&r["id"])?,
                title: text(&r["title"]).unwrap_or_default(),
                level: r["level"].as_i64(),
                text: text(&r["text"]),
                added: list(&r["added"]),
                removed: list(&r["removed"]),
                prior_accession: text(&r["prior_accession"]),
                prior_filed: date(&r["prior_filed"]),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    /// Two years of one filer's risk factors: a heading, a kept paragraph
    /// (reflowed across lines the second year), and one paragraph each year
    /// alone, the added one twice.
    const THIS: &str = "Item 1A.\u{a0}Risk Factors\n\nWe depend on one\nsupplier.\n\nNew tariffs could raise costs.\n\nNew tariffs could raise costs.\n";
    const PRIOR: &str = "Item 1A.\u{a0}Risk Factors\n\nWe depend on one supplier.\n\n\n\nWe rely on a few customers.";

    #[test]
    fn a_diff_is_the_paragraphs_each_year_alone() {
        let (added, removed) = diff(THIS, PRIOR);
        assert_eq!(added, ["New tariffs could raise costs."]);
        assert_eq!(removed, ["We rely on a few customers."]);
        assert_eq!(diff(PRIOR, PRIOR), (Vec::new(), Vec::new()));
    }

    /// The body's rows: known at the acceptance, else the end of the filing
    /// date; a failed extraction is flagged, never a guessed text.
    #[test]
    fn rows_are_known_at_the_filings_acceptance_and_flag_a_failed_extraction() {
        let body = json!({ "accession": "0000000001-25-000001", "accepted_utc": 1_761_904_800,
            "filed": "2025-10-31", "rows": [
            { "id": "item1a", "title": "Item 1A. Risk Factors", "level": 1, "text": "t",
              "failed": false, "added": [], "removed": [], "prior_accession": null, "prior_filed": null },
            { "id": "item1a-changes", "title": "c", "level": 2, "text": null, "failed": false,
              "added": ["a"], "removed": ["r"], "prior_accession": "p", "prior_filed": "2024-11-01" },
            { "id": "item9", "title": "Item 9.", "level": 1, "text": null, "failed": true },
        ]});
        let rows = filing_sections_rows(&body, 1);
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|r| r.knowable_utc == 1_761_904_800));
        assert_eq!(rows[0].text.as_deref(), Some("t"));
        assert_eq!(
            (rows[1].added.as_slice(), rows[1].prior_accession.as_deref()),
            (&["a".to_string()][..], Some("p"))
        );
        assert_eq!(rows[1].prior_filed, Some("2024-11-01".parse().unwrap()));
        let undated = filing_sections_rows(
            &json!({ "accession": "a", "filed": "2025-10-30",
            "rows": [{ "id": "document", "title": "4" }] }),
            1,
        );
        assert_eq!(undated[0].knowable_utc, 1_761_883_200);
        assert!(
            taji_plugin::vendor::brokerage::reference::filing_sections::to_batch(&rows).is_ok()
        );
    }

    /// One stand-in for both seams a read calls: a filer's index (its 10-Ks
    /// of 2023, 2024 and 2025, and an 8-K) and each filing's sections.
    fn edgar(name: &str, args: &Value) -> Result<Value, taji_plugin::vendor::python::CallError> {
        let filing = |accession: &str, form: &str, filed: &str, accepted: Option<&str>| {
            json!({"accession": accession, "cik": "320193", "company": null, "form": form,
                "filed": filed, "accepted": accepted, "period": null, "items": [],
                "primary_doc_description": null, "url": null})
        };
        let index = json!([
            filing(
                "k-25",
                "10-K",
                "2025-10-31",
                Some("2025-10-31T10:00:00+00:00")
            ),
            filing("e-24", "8-K", "2025-02-01", None),
            filing(
                "k-24",
                "10-K",
                "2024-11-01",
                Some("2024-11-01T10:00:00+00:00")
            ),
            filing(
                "k-23",
                "10-K",
                "2023-11-03",
                Some("2023-11-03T10:00:00+00:00")
            ),
        ]);
        let text = |accession: &str| match accession {
            "k-25" => Some("Item 1A. Risk Factors\n\nOld risk.\n\nNew risk."),
            "k-24" => Some("Item 1A. Risk Factors\n\nOld risk.\n\nGone risk."),
            "k-23" => Some("Item 1A. Risk Factors\n\nOld risk."),
            _ => None,
        };
        let accepted = |accession: &str| match accession {
            "k-25" => Some("2025-10-31 06:00:00"),
            "k-24" => Some("2024-11-01 06:00:00"),
            "k-23" => Some("2023-11-03 06:00:00"),
            _ => None,
        };
        match name {
            "index" => Ok(index),
            "sections" => {
                let (accession, section) = (args[0].as_str().unwrap_or_default(), &args[1]);
                if text(accession).is_none() && accession != "e-24" {
                    return Ok(Value::Null);
                }
                let form = if accession == "e-24" { "8-K" } else { "10-K" };
                let row = |id: &str, title: &str| {
                    let text = (section == id).then(|| text(accession)).flatten();
                    json!({"id": id, "title": title, "text": text, "failed": false})
                };
                let mut rows = if form == "8-K" {
                    vec![row("item2.02", "Item 2.02 Results")]
                } else {
                    vec![
                        row("item1", "Item 1. Business"),
                        row("item1a", "Item 1A. Risk Factors"),
                    ]
                };
                if !section.is_null() {
                    rows.retain(|r| r["id"] == *section);
                }
                let filed = (index.as_array().into_iter().flatten())
                    .find(|f| f["accession"] == accession)
                    .map(|f| f["filed"].clone());
                Ok(
                    json!({"accession": accession, "cik": "320193", "form": form, "filed": filed,
                    "accepted": accepted(accession), "sections": rows}),
                )
            }
            _ => Err(crate::source::testing::no_function(name)),
        }
    }

    fn ask(accession: &str, section: Option<&str>) -> Unit {
        let mut words =
            std::collections::BTreeMap::from([("accession".to_string(), accession.to_string())]);
        words.extend(section.map(|s| ("section".to_string(), s.to_string())));
        Unit {
            product: taji_plugin::vendor::brokerage::DataProduct::FilingSections,
            class: taji_plugin::vendor::brokerage::InstrumentClass::Equity,
            asked: None,
            from: None,
            to: None,
            limit: None,
            words,
            refresh: false,
        }
    }

    fn seated() -> (crate::source::testing::Seat, Arc<Edgar>) {
        crate::source::testing::edgar_over(crate::source::testing::edgar_fake(edgar))
    }

    fn ids(body: &Value) -> Vec<&str> {
        body["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].as_str().unwrap())
            .collect()
    }

    /// A 10-K's contents list `item1a-changes` after `item1a` once a prior
    /// 10-K exists (the 8-K between is no prior); the oldest has none. Its
    /// text read answers both lists against the 2024 10-K, and a section's
    /// own read its text; an 8-K has no changes; an unknown filing or section
    /// is not listed.
    #[tokio::test]
    async fn a_10k_lists_its_risk_changes_and_reads_them_against_the_prior_10k() {
        let (hub, edgar) = seated();
        let cx = hub.cx(crate::provider());
        let toc = read(&edgar, &cx, &ask("k-25", None)).await.unwrap();
        assert_eq!(ids(&toc), ["item1", "item1a", "item1a-changes"]);
        assert_eq!(toc["rows"][2]["prior_accession"], "k-24");
        assert_eq!(toc["accepted_utc"], 1_761_904_800);
        let oldest = read(&edgar, &cx, &ask("k-23", None)).await.unwrap();
        assert_eq!(ids(&oldest), ["item1", "item1a"]);

        let changes = read(&edgar, &cx, &ask("k-25", Some("item1a-changes")))
            .await
            .unwrap();
        let row = &changes["rows"][0];
        assert_eq!(
            (
                &row["added"],
                &row["removed"],
                &row["prior_accession"],
                &row["prior_filed"]
            ),
            (
                &json!(["New risk."]),
                &json!(["Gone risk."]),
                &json!("k-24"),
                &json!("2024-11-01")
            )
        );
        let first = read(&edgar, &cx, &ask("k-23", Some("item1a-changes")))
            .await
            .unwrap();
        let row = &first["rows"][0];
        assert_eq!(
            (&row["added"], &row["removed"], &row["prior_accession"]),
            (&json!([]), &json!([]), &Value::Null)
        );

        let risk = read(&edgar, &cx, &ask("k-25", Some("ITEM1A")))
            .await
            .unwrap();
        assert_eq!(ids(&risk), ["item1a"]);
        assert!(
            risk["rows"][0]["text"]
                .as_str()
                .unwrap()
                .contains("New risk.")
        );

        let on_8k = read(&edgar, &cx, &ask("e-24", Some("item1a-changes"))).await;
        assert!(matches!(on_8k, Err(VendorError::Ask(_))));
        let unknown = read(&edgar, &cx, &ask("zz", None)).await;
        assert!(matches!(unknown, Err(VendorError::NotListed { .. })));
        let no_section = read(&edgar, &cx, &ask("k-25", Some("item99"))).await;
        assert!(matches!(no_section, Err(VendorError::NotListed { .. })));
    }
}
