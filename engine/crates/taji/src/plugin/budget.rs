//! A plugin's own data budget, `<state>/plugins/<id>/data_budget.json`, which
//! you set by hand in Taji's window (`plugins/budget`). It sits in the
//! plugin's home, outside its write grant (`data/` and `tmp/`), and is a file
//! rather than an install record's member because a bundled plugin has no
//! record; uninstall removes it with the home, and an install with no record
//! of its id, or from another publisher, clears it. Nothing else clears it: a
//! written, `TAJI_PLUGINS` or bundled plugin reads a budget left under its id
//! by whatever held that id before.

use std::path::{Path, PathBuf};

use rust_decimal::Decimal;
use schemars::JsonSchema;
use serde::Serialize;
use taji_trading::hub::budget::{DEVICE_JSON, device_at, set_device_at};

/// What `plugins/budget` answers: the plugin's budget as written and its spend.
#[derive(Debug, Serialize, JsonSchema)]
pub struct PluginBudgetSet {
    /// The plugin's id.
    pub id: String,
    /// Its data budget in USD, a decimal string.
    #[serde(with = "taji_brokerage::read::usd_string")]
    #[schemars(with = "String")]
    pub data_budget: Decimal,
    /// What every pull naming it cost, in USD, a decimal string.
    #[serde(with = "taji_brokerage::read::usd_string")]
    #[schemars(with = "String")]
    pub spent_usd: Decimal,
}

fn home(state: &Path, id: &str) -> PathBuf {
    state.join("plugins").join(id)
}

/// Plugin `id`'s ceiling, $0 until set.
#[must_use]
pub fn ceiling(state: &Path, id: &str) -> Decimal {
    device_at(&home(state, id)).unwrap_or_default()
}

/// Plugin `id`'s ceiling replaced, its home made owner-only where absent.
///
/// # Errors
/// The write's.
pub fn set(state: &Path, id: &str, usd: Decimal) -> std::io::Result<()> {
    let home = home(state, id);
    taji_persist::private_dir(&home)?;
    set_device_at(&home, usd)
}

/// Plugin `id`'s ceiling back to $0, by its file removed.
///
/// # Errors
/// The removal's, but for an absent file.
pub fn cleared(state: &Path, id: &str) -> std::io::Result<()> {
    match std::fs::remove_file(home(state, id).join(DEVICE_JSON)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        done => done,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_budget_is_zero_until_set_and_kept_outside_the_write_grant() {
        let state = tempfile::tempdir().unwrap();
        assert_eq!(ceiling(state.path(), "gex"), Decimal::ZERO);
        set(state.path(), "gex", Decimal::new(25, 1)).unwrap();
        assert_eq!(ceiling(state.path(), "gex"), Decimal::new(25, 1));
        assert_eq!(ceiling(state.path(), "other"), Decimal::ZERO);
        assert!(state.path().join("plugins/gex/data_budget.json").is_file());
    }
}
