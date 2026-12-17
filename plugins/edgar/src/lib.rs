//! SEC EDGAR, the only code that calls `data.sec.gov`, `www.sec.gov` and
//! `efts.sec.gov` ([`HOSTS`]):
//! [`Edgar`], edgartools on EDGAR's Python worker, a family to a
//! `src/<family>.{rs,py}` pair (the filings index and the latest filings of a
//! form, a filing's standardized statements and sections, insiders' Forms 3, 4
//! and 5, a 13F's positions and SEC's Form 13F data sets, a 13D or 13G's
//! reporting persons, a DEF 14A's compensation table and a CUSIP's ticker), sent with the install's declared
//! `User-Agent` (`plugins/edgar/README.md`). They are served as the hub's
//! `edgar` provider by [`source::Edgar`], the source this plugin registers.

#![forbid(unsafe_code)]

mod comp;
mod cusip;
mod edgartools;
mod filings;
mod fundamentals;
mod holdings;
mod insiders;
mod offer;
mod sections;
pub mod source;
mod stakes;

pub use comp::{Pay, Table};
pub use edgartools::{Edgar, rate_limits};
pub use filings::{Hit, Search, Snippet, Who, filings_of, index_of};
pub use fundamentals::{Item, Statements};
pub use holdings::{DataSet, window};
pub use sections::{FilingSections, Section};
pub use stakes::{Person, Schedule};
pub use taji_plugin::vendor::filings::{Filing, accepted_utc};
pub use taji_plugin::vendor::holdings::{Line, Report};

/// The plugin a binary composes: `taji::Kernel::new().add(taji_edgar::Plugin::default)`.
#[derive(Default)]
pub struct Plugin;

impl taji_plugin::Plugin for Plugin {
    fn manifest(&self) -> taji_plugin::Manifest {
        taji_plugin::Manifest::parse(include_str!("../taji-plugin.toml"))
    }

    fn build(&self, b: &mut taji_plugin::Build) {
        b.source(source::Edgar::default);
        b.mark(include_bytes!("../ui/mark.svg").as_slice());
    }
}

/// The id this plugin registers its source under.
pub const ID: &str = "edgar";

/// The provider [`ID`] names.
#[must_use]
pub fn provider() -> taji_plugin::vendor::brokerage::ProviderId {
    taji_plugin::vendor::brokerage::ProviderId::register(ID).expect("a provider id")
}

/// What EDGAR's worker reaches (`plugins/edgar/README.md`).
pub const HOSTS: &[&str] = &["data.sec.gov", "www.sec.gov", "efts.sec.gov"];

/// A history that moved to a new filer: the ticker's CIK, then the CIK that
/// filed the history before it. XOM's ticker maps to the holding company
/// (2,115,436), whose filings start at its own first one; Exxon Mobil
/// Corporation's (34,088) hold the rest.
pub const SUCCESSORS: &[(u64, u64)] = &[(2_115_436, 34_088)];

/// `cik` and the other CIK of its history ([`SUCCESSORS`]), whichever side of
/// the move `cik` is: edgartools resolves XOM to the filer it had before, SEC's
/// ticker file to the one that has it now.
#[must_use]
pub fn history(cik: u64) -> Vec<u64> {
    let mut ciks = vec![cik];
    for (now, earlier) in SUCCESSORS {
        if *now == cik {
            ciks.push(*earlier);
        } else if *earlier == cik {
            ciks.push(*now);
        }
    }
    ciks
}

/// What a 403 or 429 asks of the caller: SEC blocks an offender "for a brief
/// period" and states no length, so the 600 s is Taji's (`plugins/edgar/README.md`).
const RETRY_AFTER_S: u64 = 600;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EdgarError {
    /// HTTP 403 or 429. The caller holds the wait: this crate never retries.
    RateLimited { retry_after_s: u64 },
    /// An edgartools answer that is no JSON.
    Decode(String),
    /// edgartools or the interpreter failed, in Python's words.
    Python(String),
}

impl std::fmt::Display for EdgarError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::RateLimited { retry_after_s } => {
                write!(f, "SEC rate limit, retry after {retry_after_s} s")
            }
            Self::Decode(why) => write!(f, "edgartools answer unreadable: {why}"),
            Self::Python(why) => write!(f, "edgartools: {why}"),
        }
    }
}

impl std::error::Error for EdgarError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_holding_company_leads_to_the_filer_of_its_history() {
        assert_eq!(history(2_115_436), [2_115_436, 34_088]);
        assert_eq!(history(34_088), [34_088, 2_115_436]);
        assert_eq!(history(320_193), [320_193]);
    }
}
