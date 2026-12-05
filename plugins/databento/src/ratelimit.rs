//! The historical gateway's budgets, one per endpoint family. The vendor
//! counts per team, which the process cannot see, so every client of its
//! gateway shares one set; a client at a mock server, which no vendor counts,
//! holds its own.

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use taji_plugin::vendor::brokerage::queue::{Budget, Spend};

const SECOND: Duration = Duration::from_secs(1);
const MINUTE: Duration = Duration::from_secs(60);
/// Metadata calls a second.
pub(crate) const METADATA: u32 = 20;

#[derive(Clone)]
pub(crate) struct Families([Arc<Budget>; 6]);

static GATEWAY: LazyLock<Families> = LazyLock::new(Families::own);

impl Families {
    /// The set every client of the vendor's gateway counts against.
    pub(crate) fn gateway() -> Self {
        GATEWAY.clone()
    }

    pub(crate) fn own() -> Self {
        Self([
            Budget::new("databento timeseries", 100, SECOND),
            Budget::new("databento symbology", 100, SECOND),
            Budget::new("databento metadata", METADATA, SECOND),
            Budget::new("databento batch-list", 20, SECOND),
            Budget::new("databento batch-submit", 20, MINUTE),
            // The vendor states no limit on file listings or downloads.
            Budget::unlimited("databento batch-files"),
        ])
    }

    /// The budget a call on `endpoint` counts against; a download's label falls
    /// to `batch-files`.
    pub(crate) fn of(&self, endpoint: &str) -> &Arc<Budget> {
        let at = if endpoint.starts_with("timeseries.") {
            0
        } else if endpoint.starts_with("symbology.") {
            1
        } else if endpoint.starts_with("metadata.") {
            2
        } else if endpoint == "batch.list_jobs" || endpoint == "batch.get_job_details" {
            3
        } else if endpoint == "batch.submit_job" {
            4
        } else {
            5
        };
        &self.0[at]
    }

    /// Every family's state and what it serves.
    fn spend(&self) -> Vec<Spend> {
        const SCOPES: [(&str, &[&str]); 6] = [
            ("timeseries", &["bars", "trades", "quotes", "depth"]),
            ("symbology", &["reference"]),
            ("metadata", &["reference"]),
            ("batch_list", &["bars"]),
            ("batch_submit", &["bars"]),
            ("batch_files", &["bars"]),
        ];
        (self.0.iter().zip(SCOPES))
            .map(|(budget, (name, draws))| budget.spend().as_scope(name, draws))
            .collect()
    }
}

/// The gateway's families: the vendor counts per team, so one set per process.
#[must_use]
pub fn rate_limits() -> Vec<Spend> {
    GATEWAY.spend()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_scope_answers_with_its_draws() {
        let all = Families::own().spend();
        let names: Vec<_> = all.iter().map(|s| (s.name.as_str(), s.quota)).collect();
        assert_eq!(
            names,
            [
                ("timeseries", Some(100)),
                ("symbology", Some(100)),
                ("metadata", Some(METADATA)),
                ("batch_list", Some(20)),
                ("batch_submit", Some(20)),
                ("batch_files", None),
            ]
        );
        assert_eq!(rate_limits().len(), 6);
    }
}
