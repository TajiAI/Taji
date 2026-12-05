//! The filings index through edgartools (`filings.py`): a filer's, the
//! newest of a form market-wide, and EDGAR's full-text search.

use serde::Deserialize;
use serde_json::json;

use crate::edgartools::{Edgar, TIMEOUT, decode, module};
use crate::{EdgarError, Filing, history};

/// `latest` may read a quarterly index file a week at a time, and a first
/// read downloads it; `search` reads ten documents after its page.
const LATEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

/// One full-text hit: its filing (no acceptance instant, no fiscal year end),
/// the tickers SEC lists for its CIK, and where the query's first term is in
/// its document.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Hit {
    pub filing: Filing,
    pub symbols: Vec<String>,
    pub snippet: Option<Snippet>,
}

/// The text either side of a match, and the match as the document spells it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Snippet {
    pub before: String,
    pub hit: String,
    pub after: String,
}

/// One EFTS page: its hits, newest filed first, and EFTS's count of every hit.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Search {
    pub total: u64,
    pub hits: Vec<Hit>,
}

/// A filer: a symbol, or a CIK.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Who {
    Symbol(String),
    Cik(u64),
}

/// The filings a submissions or latest answer states.
///
/// # Errors
/// [`EdgarError::Decode`] where `page` is none.
pub fn filings_of(page: &str) -> Result<Vec<Filing>, EdgarError> {
    decode(page)
}

/// The filings of `pages` ([`Edgar::index_pages`]' answers), newest first.
///
/// # Errors
/// As [`filings_of`].
pub fn index_of(pages: &[impl AsRef<str>]) -> Result<Vec<Filing>, EdgarError> {
    let mut all = Vec::new();
    for page in pages {
        all.extend(filings_of(page.as_ref())?);
    }
    all.sort_by(|a, b| (&b.filed, &b.accepted).cmp(&(&a.filed, &a.accepted)));
    Ok(all)
}

impl Edgar {
    /// Every filing of `who` and of the filers of its history ([`history`]),
    /// older submissions pages included, newest first; an unknown filer has
    /// none. Forms and a count are the caller's filters.
    ///
    /// # Errors
    /// As [`Edgar::run`].
    pub async fn index(&self, who: &Who) -> Result<Vec<Filing>, EdgarError> {
        let pages = self.index_pages(who).await?;
        index_of(&pages.iter().map(|(_, page)| page).collect::<Vec<_>>())
    }

    /// [`Edgar::index`]'s calls, each a filer and Python's JSON of its filings: `who`'s,
    /// then each other filer of its history.
    ///
    /// # Errors
    /// As [`Edgar::run`].
    pub async fn index_pages(&self, who: &Who) -> Result<Vec<(Who, String)>, EdgarError> {
        let first = self.submissions(who).await?;
        let cik = match who {
            Who::Cik(cik) => Some(*cik),
            Who::Symbol(_) => filings_of(&first)?.first().and_then(|f| f.cik.parse().ok()),
        };
        let mut pages = vec![(who.clone(), first)];
        for earlier in cik.map(history).into_iter().flatten().skip(1) {
            let who = Who::Cik(earlier);
            let page = self.submissions(&who).await?;
            pages.push((who, page));
        }
        Ok(pages)
    }

    async fn submissions(&self, who: &Who) -> Result<String, EdgarError> {
        let who = match who {
            Who::Symbol(symbol) => json!(symbol),
            Who::Cik(cik) => json!(cik),
        };
        self.run_json(&module!("filings"), "index", json!([who]), TIMEOUT)
            .await
    }

    /// The newest `limit` filings of `forms`, newest first, market-wide. With
    /// no `before`, SEC's current feed, then the quarterly index a week at a
    /// time back; with one (`YYYY-MM-DD`), only the index, for days before it.
    /// A row of the index carries no acceptance instant.
    ///
    /// # Errors
    /// As [`Edgar::run`].
    pub async fn latest(
        &self,
        forms: &[&str],
        limit: usize,
        before: Option<chrono::NaiveDate>,
    ) -> Result<Vec<Filing>, EdgarError> {
        filings_of(&self.latest_json(forms, limit, before).await?)
    }

    /// [`Edgar::latest`]'s answer as Python's JSON.
    ///
    /// # Errors
    /// As [`Edgar::run`].
    pub async fn latest_json(
        &self,
        forms: &[&str],
        limit: usize,
        before: Option<chrono::NaiveDate>,
    ) -> Result<String, EdgarError> {
        let before = before.map(|day| day.to_string());
        let args = json!([forms, limit, before]);
        self.run_json(&module!("filings"), "latest", args, LATEST_TIMEOUT)
            .await
    }

    /// One EFTS page of filings whose text holds `query`, of `forms` (any
    /// without), filed `start..=end`, `who`'s or every company's without,
    /// at most `limit` (100 at most), newest filed first; the newest ten
    /// carry a snippet where their document holds the query's first term.
    ///
    /// # Errors
    /// As [`Edgar::run`].
    pub async fn search(
        &self,
        query: &str,
        forms: &[String],
        who: Option<&Who>,
        (start, end): (chrono::NaiveDate, chrono::NaiveDate),
        limit: usize,
    ) -> Result<Search, EdgarError> {
        let who = match who {
            None => json!(null),
            Some(Who::Symbol(symbol)) => json!(symbol),
            Some(Who::Cik(cik)) => json!(cik),
        };
        let args = json!([
            query,
            forms,
            who,
            start.to_string(),
            end.to_string(),
            limit.clamp(1, 100)
        ]);
        self.run(&module!("filings"), "search", args, LATEST_TIMEOUT)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edgartools::standin;

    /// Plain values: two CIKs (XOM's holding company and Exxon Mobil
    /// Corporation) and a company of one filing, each call counted.
    const INDEX: &str = r#"
calls = []

def row(accession, cik, filed, accepted):
    return {"accession": accession, "cik": str(cik), "company": None, "form": "10-K", "filed": filed,
            "accepted": accepted, "period": None, "items": [], "primary_doc_description": None, "url": None}

BY_CIK = {
    2115436: [row("b-2", 2115436, "2025-02-20", "2025-02-20T17:00:00+00:00")],
    34088: [row("a-1", 34088, "2024-02-21", "2024-02-21T16:00:00+00:00"),
            row("a-0", 34088, "2024-02-21", "2024-02-21T15:00:00+00:00")],
    320193: [row("c-1", 320193, "2025-10-31", None)],
}

def index(who):
    calls.append(who)
    return BY_CIK.get(2115436 if who == "XOM" else 320193 if who == "AAPL" else who, [])
"#;

    fn accessions(rows: &[Filing]) -> Vec<&str> {
        rows.iter().map(|f| f.accession.as_str()).collect()
    }

    /// By symbol or by CIK, a history's filers are merged, newest first, a
    /// filer without filings or unknown has none, and a filer with no
    /// predecessor is read once.
    #[tokio::test]
    #[ignore = "runs Python: python_gate.sh"]
    async fn an_index_merges_the_filers_of_a_history_newest_first() {
        let edgar = standin("taji_edgar_index", INDEX);
        let by_symbol = edgar
            .index(&Who::Symbol("XOM".into()))
            .await
            .expect("index");
        assert_eq!(accessions(&by_symbol), ["b-2", "a-1", "a-0"]);
        let by_cik = edgar.index(&Who::Cik(2_115_436)).await.expect("index");
        assert_eq!(by_cik, by_symbol);
        let aapl = edgar
            .index(&Who::Symbol("AAPL".into()))
            .await
            .expect("index");
        assert_eq!(accessions(&aapl), ["c-1"]);
        assert_eq!(edgar.index(&Who::Cik(320_193)).await.expect("index"), aapl);
        assert!(
            edgar
                .index(&Who::Symbol("ZZZZQQ".into()))
                .await
                .expect("none")
                .is_empty()
        );
    }

    const LATEST: &str = r#"
def latest(forms, limit, before):
    return [{"accession": "x", "cik": "1", "company": None, "form": forms[0], "filed": before or "now",
             "accepted": None, "period": None, "items": [], "primary_doc_description": None, "url": None}] * limit
"#;

    /// The forms, the count and the day before which the walk starts reach
    /// Python as asked.
    #[tokio::test]
    #[ignore = "runs Python: python_gate.sh"]
    async fn latest_asks_python_for_its_forms_count_and_day() {
        let edgar = standin("taji_edgar_latest", LATEST);
        let day = chrono::NaiveDate::from_ymd_opt(2024, 3, 1);
        let rows = edgar.latest(&["4"], 5, day).await.expect("latest");
        assert_eq!(rows.len(), 5);
        assert_eq!(
            (rows[0].form.as_str(), rows[0].filed.as_str()),
            ("4", "2024-03-01")
        );
        assert_eq!(
            edgar.latest(&["8-K"], 1, None).await.expect("latest")[0].filed,
            "now"
        );
    }

    const SEARCH: &str = r#"
def search(query, forms, who, start, end, limit):
    filing = {"accession": "x", "cik": "320193", "company": None, "form": forms[0], "filed": start,
              "accepted": None, "period": None, "items": [], "primary_doc_description": None, "url": None}
    snippet = {"before": f"{who!r} ", "hit": query, "after": f" {end} {limit}"}
    return {"total": 9, "hits": [{"filing": filing, "symbols": ["AAPL"], "snippet": snippet},
                                 {"filing": filing, "symbols": [], "snippet": None}]}
"#;

    /// The query, forms, filer (none, a symbol or a CIK), both dates and a
    /// limit held to EFTS's page reach Python; a hit's filing reads without a
    /// fiscal year end.
    #[tokio::test]
    #[ignore = "runs Python: python_gate.sh"]
    async fn a_search_asks_python_for_its_words() {
        let edgar = standin("taji_edgar_search", SEARCH);
        let day = |d: &str| d.parse::<chrono::NaiveDate>().unwrap();
        let span = (day("2001-01-01"), day("2026-10-27"));
        let forms = ["10-K".to_string()];
        let found = edgar
            .search("tariff", &forms, None, span, 500)
            .await
            .expect("search");
        assert_eq!((found.total, found.hits.len()), (9, 2));
        let hit = &found.hits[0];
        assert_eq!(
            (hit.filing.form.as_str(), hit.filing.filed.as_str()),
            ("10-K", "2001-01-01")
        );
        assert_eq!(hit.filing.fiscal_year_end, None);
        let snippet = hit.snippet.as_ref().expect("a snippet");
        assert_eq!(
            (
                snippet.before.as_str(),
                snippet.hit.as_str(),
                snippet.after.as_str()
            ),
            ("None ", "tariff", " 2026-10-27 100")
        );
        assert_eq!(found.hits[1].snippet, None);
        let aapl = Who::Symbol("AAPL".into());
        let by_symbol = edgar
            .search("tariff", &forms, Some(&aapl), span, 5)
            .await
            .expect("search");
        assert_eq!(
            by_symbol.hits[0].snippet.as_ref().unwrap().before,
            "'AAPL' "
        );
        let by_cik = edgar
            .search("t", &forms, Some(&Who::Cik(320_193)), span, 5)
            .await
            .expect("search");
        assert_eq!(by_cik.hits[0].snippet.as_ref().unwrap().before, "320193 ");
    }

    /// Nullable `pd.NA` values in `text` and `entry(..., accepted, ...)` stay
    /// `None` rather than raising or becoming `"<NA>"`.
    #[tokio::test]
    #[ignore = "runs Python: python_gate.sh"]
    async fn nullable_na_values_stay_none() {
        use std::borrow::Cow;
        use taji_plugin::vendor::python::Module;

        let (worker, _data) = crate::edgartools::direct_worker();
        let real = module!("filings");
        let t: Option<String> = worker
            .call(&real, "text", json!(["10-K"]), TIMEOUT)
            .await
            .unwrap();
        assert_eq!(t.as_deref(), Some("10-K"));

        let probe = Module {
            key: "taji_edgar_filings_probe",
            file: "filings_probe.py",
            source: Cow::Borrowed(
                r#"
from datetime import date
import pandas as pd
import taji_edgar_filings as f

def check():
    assert f.text(pd.NA) is None
    row = f.entry("0000000001-25-000001", "320193", "Apple Inc.", "10-K", date(2025, 10, 31), pd.NA, None, [], None)
    assert row["accepted"] is None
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
