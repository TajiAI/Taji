//! A filing as SEC's submissions index states it, and the acceptance instant
//! of its SGML header: what a filings source answers and the kernel's 13F
//! store keeps.

use serde::{Deserialize, Serialize};

/// One filing in the submissions index, as SEC states it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Filing {
    /// `0000100000-25-000079`.
    pub accession: String,
    /// Unpadded (`100000`).
    pub cik: String,
    /// The filer's name.
    pub company: Option<String>,
    /// The form type (`10-K`, `8-K`).
    pub form: String,
    /// `YYYY-MM-DD`.
    pub filed: String,
    /// SEC's acceptance instant, ISO 8601 with its offset; null on a row of
    /// the quarterly index, which does not carry it.
    pub accepted: Option<String>,
    /// The period of report, `YYYY-MM-DD`.
    pub period: Option<String>,
    /// An 8-K's items (`2.02`).
    pub items: Vec<String>,
    /// SEC's description of the primary document.
    pub primary_doc_description: Option<String>,
    /// The filing's index page on `www.sec.gov`.
    pub url: Option<String>,
    /// The filer's fiscal year end as its submissions state it today, `MMDD`;
    /// null off the market-wide feeds and the full-text search.
    #[serde(default)]
    pub fiscal_year_end: Option<String>,
}

/// The UTC seconds of SEC's acceptance time, `YYYY-MM-DD HH:MM:SS` in
/// America/New_York (an SGML header's `ACCEPTANCE-DATETIME` as a source
/// states it); `None` for any other text or a time New York never had.
#[must_use]
pub fn accepted_utc(et: &str) -> Option<i64> {
    let at = chrono::NaiveDateTime::parse_from_str(et.trim(), "%Y-%m-%d %H:%M:%S").ok()?;
    taji_brokerage::reference::new_york(at.date(), at.time())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_acceptance_is_new_york_time_in_utc() {
        // EDT, then EST.
        assert_eq!(accepted_utc("2022-04-28 18:03:58"), Some(1_651_183_438));
        assert_eq!(accepted_utc("2024-01-02 16:30:00"), Some(1_704_231_000));
        assert_eq!(accepted_utc("2022-04-28"), None);
        assert_eq!(accepted_utc(""), None);
    }
}
