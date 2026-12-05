//! A 13F report as a holdings source reads it, and SEC's Form 13F data sets
//! as the kernel's store holds them ([`Sets`], the source's door to them).

use std::path::Path;

use chrono::NaiveDate;
use serde::Deserialize;
use serde_json::Value;

use super::VendorError;
use super::filings::Filing;

/// One position of a report, aggregated by (CUSIP, put/call).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Line {
    /// The security's CUSIP.
    pub cusip: String,
    /// `PUT` or `CALL`; null on a share or principal position.
    pub put_call: Option<String>,
    /// The issuer's name.
    pub issuer: Option<String>,
    /// The security's class title.
    pub class_title: Option<String>,
    /// An amount of principal, not shares.
    pub principal: bool,
    /// The shares held.
    pub shares: i64,
    /// Dollars, whatever unit the filing stated.
    pub value: i64,
}

/// One 13F-HR or 13F-HR/A.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Report {
    /// The filer's name.
    pub filer_name: Option<String>,
    /// An amendment's `RESTATEMENT` (replaces the report) or `NEW HOLDINGS`
    /// (adds to it); null on an original and where the filing states none.
    pub amendment: Option<String>,
    /// The unit of `value` was resolved off too little evidence to be sure.
    pub ambiguous: bool,
    /// Its positions.
    pub lines: Vec<Line>,
    /// The period of report, `YYYY-MM-DD`.
    #[serde(default)]
    pub period: Option<String>,
    /// The SGML header's acceptance ([`super::filings::accepted_utc`] reads it).
    #[serde(default)]
    pub accepted: Option<String>,
}

/// Whether `c` is a CUSIP's form: letters and digits, so it is safe as an
/// SQL literal.
#[must_use]
pub fn is_cusip(c: &str) -> bool {
    !c.is_empty() && c.chars().all(|ch| ch.is_ascii_alphanumeric())
}

/// A set the store holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldSet {
    /// The set's name.
    pub name: String,
    /// The last day its data covers.
    pub window_end: NaiveDate,
    /// When the store loaded it, in UTC seconds.
    pub loaded_utc: i64,
}

/// A report's accession in a sets read: accession, filer CIK, filer name,
/// quarter, filing date, the total of its lines, acceptance.
pub type Chosen = (
    String,
    i64,
    Option<String>,
    String,
    String,
    String,
    Option<i64>,
);

/// A line in a sets read: accession, CUSIP, put/call, issuer, class title,
/// principal, shares, value, whether its value's unit is ambiguous.
pub type SetLine = (
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    bool,
    String,
    String,
    bool,
);

/// A fund in the directory: CIK, name, the total of its report, its lines.
pub type Fund = (i64, Option<String>, String, i64);

/// A CUSIP's flow in the directory: CUSIP, issuer, net value, the funds
/// buying, the funds selling.
pub type Flow = (String, Option<String>, f64, i64, i64);

/// The 13F sets and the filings beside them, as the kernel's store holds
/// them: what they hold, their loads and pulls, and the reads over their lines.
pub trait Sets: Send + Sync {
    /// The sets held, newest window first.
    ///
    /// # Errors
    /// The store's words.
    fn held(&self) -> Result<Vec<HeldSet>, String>;

    /// `dir`'s staged set `name` (its `SUBMISSION.tsv`, `COVERPAGE.tsv`,
    /// `INFOTABLE.tsv` and `units.tsv`) loaded in one transaction, in place of
    /// any lines a filing put on its own ([`Self::put`]); the lines written.
    ///
    /// # Errors
    /// The store's words.
    fn load(
        &self,
        name: &str,
        window_end: NaiveDate,
        dir: &Path,
        loaded_utc: i64,
    ) -> Result<usize, String>;

    /// `filing`'s `report` put beside the sets' lines.
    ///
    /// # Errors
    /// A filing or report that states no CIK, filing date or period, or the
    /// write unqueued.
    fn put(&self, filing: &Filing, report: &Report) -> Result<(), String>;

    /// A free pull of the 13F set or filing `name`.
    ///
    /// # Errors
    /// The log's words: the vendor is not to be asked.
    fn pull(&self, name: &str) -> Result<Box<dyn Pull>, String>;

    /// The pulls of the set or filing `name` taken in: its lines are written.
    fn taken_in(&self, name: &str);

    /// The accessions among `accessions` whose lines the store holds.
    ///
    /// # Errors
    /// The store's words.
    fn held_accessions(&self, accessions: &[String]) -> Result<Vec<String>, String>;

    /// The newest filing date of a `quarters` report knowable at `at`, its
    /// New York day `day`.
    ///
    /// # Errors
    /// The store's words.
    fn latest_filed(
        &self,
        quarters: &[NaiveDate],
        at: i64,
        day: NaiveDate,
    ) -> Result<Vec<Option<String>>, String>;

    /// The accessions of each (filer, quarter)'s report among `quarters`
    /// knowable at `at`, of the filers holding any of `cusips`.
    ///
    /// # Errors
    /// The store's words.
    fn accessions(
        &self,
        quarters: &[NaiveDate],
        at: i64,
        day: NaiveDate,
        cusips: &[String],
    ) -> Result<Vec<Chosen>, String>;

    /// The lines in `cusips` of [`Self::accessions`]' reports.
    ///
    /// # Errors
    /// The store's words.
    fn lines(
        &self,
        quarters: &[NaiveDate],
        at: i64,
        day: NaiveDate,
        cusips: &[String],
    ) -> Result<Vec<SetLine>, String>;

    /// The 50 largest filers by `quarter`'s report total, off the sets' lines
    /// filed through `through`.
    ///
    /// # Errors
    /// The store's words.
    fn funds(
        &self,
        quarter: NaiveDate,
        at: i64,
        day: NaiveDate,
        through: NaiveDate,
    ) -> Result<Vec<Fund>, String>;

    /// Each CUSIP's net value bought from `prior` to `quarter` over filers
    /// with a report in both, share lines only, off the sets' lines filed
    /// through `through`.
    ///
    /// # Errors
    /// The store's words.
    fn flows(
        &self,
        prior: NaiveDate,
        quarter: NaiveDate,
        at: i64,
        day: NaiveDate,
        through: NaiveDate,
    ) -> Result<Vec<Flow>, String>;
}

/// One pull in the store's log, pending until it ends; dropped open, it ends
/// lost.
pub trait Pull: Send {
    /// One vendor call, in order: `{method, url?, params}` where the caller
    /// knows them, else `{op}`; never a key or an auth header.
    fn call(&mut self, entry: Value);

    /// Its answer: the rows it took in, or the vendor's refusal.
    fn ended(self: Box<Self>, answer: Result<usize, &VendorError>);
}
