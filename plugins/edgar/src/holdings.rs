//! A 13F-HR's positions, and SEC's Form 13F data sets (every filer's 13Fs of
//! a filing window), through edgartools (`holdings.py`).

use std::path::Path;
use std::time::Duration;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::json;
use taji_plugin::vendor::python;

use crate::edgartools::{Edgar, TIMEOUT, decode, module};
use crate::{EdgarError, Filing, Report};

/// A big filer's information table is megabytes, and the first call carries
/// `import edgar`.
const REPORT_TIMEOUT: Duration = Duration::from_secs(120);

/// A set's download (about 100 MB) and its units job (41 s measured).
const LOAD_TIMEOUT: Duration = Duration::from_secs(600);

/// One of SEC's Form 13F data sets: the 13Fs SEC accepted from `start` to
/// `end`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DataSet {
    pub name: String,
    pub url: String,
    pub start: NaiveDate,
    pub end: NaiveDate,
}

#[derive(Deserialize)]
struct Link {
    name: String,
    url: String,
}

/// A set's filing window off its name: `01jun2026-31aug2026`, or a calendar
/// quarter, `2023q4`, before 2024.
#[must_use]
pub fn window(name: &str) -> Option<(NaiveDate, NaiveDate)> {
    if let Some((start, end)) = name.split_once('-') {
        let day = |d: &str| NaiveDate::parse_from_str(d, "%d%b%Y").ok();
        return Some((day(start)?, day(end)?));
    }
    let (year, quarter) = name.split_once('q')?;
    let (year, quarter): (i32, u32) = (year.parse().ok()?, quarter.parse().ok()?);
    if !(1..=4).contains(&quarter) {
        return None;
    }
    let start = NaiveDate::from_ymd_opt(year, quarter * 3 - 2, 1)?;
    let next = start.checked_add_months(chrono::Months::new(3))?;
    Some((start, next.pred_opt()?))
}

impl Edgar {
    /// `filing`'s positions (a 13F-HR or 13F-HR/A of the index).
    ///
    /// # Errors
    /// As [`Edgar::run`].
    pub async fn report(&self, filing: &Filing) -> Result<Report, EdgarError> {
        decode(&self.report_json(filing).await?)
    }

    /// [`Edgar::report`]'s answer as Python's JSON, which also names the accession.
    ///
    /// # Errors
    /// As [`Edgar::run`].
    pub async fn report_json(&self, filing: &Filing) -> Result<String, EdgarError> {
        let args = json!([
            filing.cik,
            filing.company,
            filing.form,
            filing.filed,
            filing.accession
        ]);
        self.run_json(&module!("holdings"), "report", args, REPORT_TIMEOUT)
            .await
    }

    /// The 13F-HRs filed from `start` through `originals_until` and the
    /// 13F-HR/As through `until`, oldest first, off the quarterly index: rows
    /// with no acceptance instant or period.
    ///
    /// # Errors
    /// As [`Edgar::run`].
    pub async fn filed(
        &self,
        start: NaiveDate,
        originals_until: NaiveDate,
        until: NaiveDate,
    ) -> Result<Vec<Filing>, EdgarError> {
        let days = json!([
            start.to_string(),
            originals_until.to_string(),
            until.to_string()
        ]);
        self.run(&module!("holdings"), "filed", days, TIMEOUT).await
    }

    /// SEC's Form 13F data sets, newest window first; a link whose name
    /// states no window is dropped.
    ///
    /// # Errors
    /// As [`Edgar::run`].
    pub async fn sets(&self) -> Result<Vec<DataSet>, EdgarError> {
        let links: Vec<Link> = self
            .run(&module!("holdings"), "sets", json!([]), TIMEOUT)
            .await?;
        let mut sets: Vec<DataSet> = links
            .into_iter()
            .filter_map(|l| {
                let (start, end) = window(&l.name)?;
                Some(DataSet {
                    name: l.name,
                    url: l.url,
                    start,
                    end,
                })
            })
            .collect();
        sets.sort_by_key(|set| std::cmp::Reverse(set.end));
        Ok(sets)
    }

    /// Each of `urls`' `Content-Length`, `None` where SEC states none.
    ///
    /// # Errors
    /// As [`Edgar::run`].
    pub async fn sizes(&self, urls: &[String]) -> Result<Vec<Option<u64>>, EdgarError> {
        self.run(&module!("holdings"), "sizes", json!([urls]), TIMEOUT)
            .await
    }

    /// The set at `url` into `dir`, which must exist: its `SUBMISSION.tsv`,
    /// `COVERPAGE.tsv` and `INFOTABLE.tsv`, and `units.tsv` (accession,
    /// multiplier, ambiguous), each information table's `VALUE` unit as
    /// edgartools resolves a filing's. Answers the accessions resolved.
    ///
    /// # Errors
    /// As [`Edgar::run`].
    pub async fn load(&self, url: &str, dir: &Path) -> Result<u64, EdgarError> {
        let args = json!([url, dir.to_string_lossy()]);
        // Its own lane: minutes on `fore` would refuse every other read there after 30 s.
        python::background(
            "edgar-13f",
            self.run(&module!("holdings"), "load", args, LOAD_TIMEOUT),
        )
        .await
    }

    /// Every CUSIP edgartools' bundled table names `symbol`'s (a class
    /// share's hyphen read as a dot).
    ///
    /// # Errors
    /// As [`Edgar::run`].
    pub async fn cusips(&self, symbol: &str) -> Result<Vec<String>, EdgarError> {
        self.run(&module!("holdings"), "cusips", json!([symbol]), TIMEOUT)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sets_window_is_its_name() {
        let d = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
        assert_eq!(
            window("01jun2026-31aug2026"),
            Some((d("2026-06-01"), d("2026-08-31")))
        );
        assert_eq!(
            window("01jan2024-29feb2024"),
            Some((d("2024-01-01"), d("2024-02-29")))
        );
        assert_eq!(window("2023q4"), Some((d("2023-10-01"), d("2023-12-31"))));
        assert_eq!(window("2023q5"), None);
        assert_eq!(window("form13f"), None);
    }

    /// A read issued while a data set loads answers before the load ends: a
    /// rendezvous, so no clock decides. The load holds until the read has
    /// answered, and the read answers only once the load is out, so a read
    /// queued behind the load on one lane never answers.
    #[tokio::test]
    #[ignore = "runs Python: python_gate.sh"]
    async fn a_read_issued_during_a_set_load_is_not_held_behind_it() {
        use std::borrow::Cow;
        use taji_plugin::vendor::python::Module;

        let edgar = crate::edgartools::standin(
            "taji_edgar_13f_rendezvous",
            r#"
import sys
import threading

gate = sys.__dict__.setdefault(
    "taji_edgar_13f_gate",
    {"out": threading.Event(), "read": threading.Event()},
)

def load(url, dir):
    gate["out"].set()
    if not gate["read"].wait(35):
        raise TimeoutError("no read answered during the load")
    return 1

def read():
    if not gate["out"].wait(25):
        raise TimeoutError("the load never began")
    gate["read"].set()
    return "read"
"#,
        );
        let read = Module {
            key: "taji_edgar_unused",
            file: "unused.py",
            source: Cow::Borrowed(""),
        };
        let (loaded, read) = tokio::join!(
            edgar.load("https://example.org/set.zip", Path::new("unused")),
            edgar.run::<String>(&read, "read", json!([]), TIMEOUT)
        );
        assert_eq!(read, Ok("read".into()));
        assert_eq!(loaded, Ok(1));
    }

    /// Under edgartools 6, `sizes` uses `uncached_http_client()` (since
    /// `http_client(bypass_cache=True)` no longer bypasses cache), `limited`
    /// handles both `TransportError` and `httpx2.HTTPStatusError`, and
    /// `text`/`number` handle nullable `pd.NA`.
    #[tokio::test]
    #[ignore = "runs Python: python_gate.sh"]
    async fn edgartools_6_uncached_client_httpx2_and_pd_na() {
        use std::borrow::Cow;
        use taji_plugin::vendor::python::{CallError, Module};

        let (worker, _data) = crate::edgartools::direct_worker();
        let real = module!("holdings");
        let t: Option<String> = worker
            .call(&real, "text", json!([" 000000AA0 "]), TIMEOUT)
            .await
            .unwrap();
        assert_eq!(t.as_deref(), Some("000000AA0"));

        let probe = Module {
            key: "taji_edgar_holdings_probe",
            file: "holdings_probe.py",
            source: Cow::Borrowed(
                r#"
from contextlib import contextmanager
import httpx2
import pandas as pd
import taji_edgar_holdings as h
from edgar.exceptions import TransportError

def check_na_and_uncached():
    assert h.text(pd.NA) is None
    assert h.number(pd.NA) == 0
    called = []
    class Resp:
        status_code = 200
        headers = {"content-length": "42"}
    class Client:
        def head(self, url, follow_redirects=True):
            return Resp()
    @contextmanager
    def fake_uncached():
        called.append(True)
        yield Client()
    orig = h.uncached_http_client
    h.uncached_http_client = fake_uncached
    try:
        assert h.sizes(["https://www.sec.gov/a.zip"]) == [42]
        assert called == [True]
    finally:
        h.uncached_http_client = orig
    return True

def check_httpx2_429():
    req = httpx2.Request("GET", "https://www.sec.gov/")
    resp = httpx2.Response(429, request=req)
    h.limited(httpx2.HTTPStatusError("429", request=req, response=resp))

def check_transport_403():
    h.limited(TransportError("403", status_code=403))
"#,
            ),
        };
        let ok: bool = worker
            .call(&probe, "check_na_and_uncached", json!([]), TIMEOUT)
            .await
            .unwrap();
        assert!(ok);
        assert_eq!(
            worker
                .call::<serde_json::Value>(&probe, "check_httpx2_429", json!([]), TIMEOUT)
                .await,
            Err(CallError::RateLimited)
        );
        assert_eq!(
            worker
                .call::<serde_json::Value>(&probe, "check_transport_403", json!([]), TIMEOUT)
                .await,
            Err(CallError::RateLimited)
        );
    }
}
