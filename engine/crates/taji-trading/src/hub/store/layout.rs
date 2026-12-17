//! Where the store is and what its datasets are called: the root, and the
//! dataset keys, each catalog row's id their [`dataset_id`] (a bars row's in its
//! tier's [`bars_table`]). Bars
//! `bars:<provider>:<SYMBOL>:<tier>:<adjustment>` (a series' sessions are
//! its spans'), chains
//! `chains:<provider>:<UNDERLYING>`, registrations
//! `series:<name>@<n>`, range products
//! `<product>:<provider>:<class>:<SYMBOL|->:<session>`. Nothing parses a key:
//! the catalog's columns say what a dataset is.

use std::path::{Path, PathBuf};

use taji_brokerage::{Interval, ProviderId, Subject, adjustment_word};
use taji_types::Adjustment;

use super::ledger::Provenance;

/// `TAJI_STORE_DIR`, else [`default_root`]. Created by the first open. Under
/// `TAJI_SNAPSHOT` the in-memory store's, so a snapshot boot never touches a
/// file or a lock.
#[must_use]
pub fn root() -> PathBuf {
    if std::env::var_os("TAJI_SNAPSHOT").is_some_and(|dir| !dir.is_empty()) {
        return super::db::memory_root();
    }
    std::env::var("TAJI_STORE_DIR")
        .ok()
        .filter(|dir| !dir.trim().is_empty())
        .map(PathBuf::from)
        .or_else(fallback_root)
        .unwrap_or_default()
}

#[cfg(not(any(test, feature = "test-support")))]
fn fallback_root() -> Option<PathBuf> {
    default_root()
}

/// A test never resolves the user's store: the process's in-memory one, never
/// a directory.
#[cfg(any(test, feature = "test-support"))]
fn fallback_root() -> Option<PathBuf> {
    Some(super::db::memory_root())
}

/// `$HOME/.local/share/taji/store` (Linux: `$XDG_DATA_HOME/taji/store` when
/// that is absolute, as the state dir's rule is), `%LOCALAPPDATA%\Taji\store`
/// on Windows, beside the state dir, where a Unix-shaped path under the profile
/// was a stray `.local` folder. `None` when the directory is unresolvable
/// (never on macOS in practice).
#[must_use]
pub fn default_root() -> Option<PathBuf> {
    #[cfg(windows)]
    let root = dirs::data_local_dir().map(|d| d.join("Taji").join("store"));
    #[cfg(not(windows))]
    let root = unix_root(
        #[cfg(target_os = "linux")]
        std::env::var_os("XDG_DATA_HOME"),
        #[cfg(not(target_os = "linux"))]
        None,
        std::env::home_dir(),
    );
    root
}

#[cfg(not(windows))]
fn unix_root(xdg: Option<std::ffi::OsString>, home: Option<PathBuf>) -> Option<PathBuf> {
    let data = xdg
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .or_else(|| home.map(|h| h.join(".local/share")))?;
    Some(data.join("taji/store"))
}

/// One provider or registered dataset by id: what a run manifest pins, and
/// how a registration of the same bytes recognises itself.
#[must_use]
pub fn find_id(root: &Path, id: &str) -> Option<Provenance> {
    find_over(root, id, None)
}

/// [`find_id`], its fetches only those reaching into `span` ([`super::pulled`]).
pub(super) fn find_over(root: &Path, id: &str, span: Option<(i64, i64)>) -> Option<Provenance> {
    super::listed(root, super::catalog::Which::Id(dataset_id(id)), span)
        .into_iter()
        .next()
}

/// `bars:<provider>:AAPL:D:split-spinoff`.
#[must_use]
pub fn bars_id(
    provider: ProviderId,
    symbol: &str,
    interval: Interval,
    adjustment: Adjustment,
) -> String {
    format!(
        "bars:{}:{}:{}:{}",
        provider.wire(),
        symbol.to_uppercase(),
        interval.wire(),
        adjustment_word(adjustment),
    )
}

/// The `dataset` a bars row of `key` carries: xxh3-64 of its bytes as an
/// `i64`, whose zone map prunes a read to its series' row groups (a
/// `VARCHAR` id's 12-byte zone-map prefix is every series').
#[must_use]
pub fn dataset_id(key: &str) -> i64 {
    xxhash_rust::xxh3::xxh3_64(key.as_bytes()).cast_signed()
}

/// The table a series of `interval` keeps its rows in.
#[must_use]
pub const fn bars_table(interval: Interval) -> &'static str {
    match interval {
        Interval::OneSecond => "bars_1s",
        Interval::OneMinute => "bars_1m",
        Interval::FiveMinute => "bars_5m",
        Interval::HalfHour => "bars_30m",
        Interval::Hour => "bars_1h",
        Interval::FourHour => "bars_4h",
        Interval::Daily => "bars_d",
    }
}

/// [`adjustment_word`] read back.
#[must_use]
pub fn adjustment_of(word: &str) -> Option<Adjustment> {
    [
        Adjustment::Raw,
        Adjustment::Split,
        Adjustment::SplitSpinoff,
        Adjustment::SplitDividendSpinoff,
    ]
    .into_iter()
    .find(|adjustment| adjustment_word(*adjustment) == word)
}

/// The id a held chain of `underlying` off `provider` is stored under, its
/// item's: `chains:<provider>:index:$SPX`.
#[must_use]
pub fn chain_id(underlying: &Subject, provider: ProviderId) -> String {
    format!("chains:{}:{underlying}", provider.wire())
}

/// The held chain of `underlying`, the first provider's that holds one: the
/// build's ties, then any other provider in the catalog by wire id, then a
/// generated one last, so a vendor's chain is read over it.
#[must_use]
pub fn find_chain(root: &Path, underlying: &Subject) -> Option<Provenance> {
    let catalog = super::db::catalog(root).ok()?;
    chain_order(&catalog, underlying)
        .into_iter()
        .find_map(|p| find_id(root, &chain_id(underlying, p)))
}

/// The ledger of the held chain of `underlying` for the New York session
/// `date` (`YYYY-MM-DD`), the first provider's in [`find_chain`]'s order
/// whose `held` holds that day.
#[must_use]
pub fn chain_day(root: &Path, underlying: &Subject, date: &str) -> Option<Provenance> {
    ny_day(date.parse().ok()?)?;
    let catalog = super::db::catalog(root).ok()?;
    chain_order(&catalog, underlying).into_iter().find_map(|p| {
        let id = chain_id(underlying, p);
        catalog
            .read(|c| super::catalog::holds_day(c, dataset_id(&id), date))
            .ok()
            .filter(|held| *held)
            .and_then(|_| find_id(root, &id))
    })
}

pub use taji_plugin::vendor::read::ny_day;

/// The build's [`Ties::chains`](taji_brokerage::data_request::Ties::chains),
/// then every other provider holding a chain for `underlying` in `catalog`
/// sorted by wire id, then [`ProviderId::SYNTHETIC`].
fn chain_order(catalog: &super::catalog::Catalog, underlying: &Subject) -> Vec<ProviderId> {
    let mut order: Vec<ProviderId> = (crate::hub::ties::build().chains.iter())
        .filter_map(|id| ProviderId::from_wire(id))
        .collect();
    let symbol = underlying.to_string();
    if let Ok(words) = catalog.read(|c| super::catalog::chain_providers(c, &symbol)) {
        for word in words {
            if let Some(p) = super::catalog::stored(&word)
                && p != ProviderId::SYNTHETIC
                && !order.contains(&p)
            {
                order.push(p);
            }
        }
    }
    order.push(ProviderId::SYNTHETIC);
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_root_is_platform_native() {
        let root = default_root().expect("a home directory");
        #[cfg(target_os = "macos")]
        assert_eq!(
            Some(root),
            std::env::home_dir().map(|h| h.join(".local/share/taji/store"))
        );
        #[cfg(target_os = "linux")]
        assert!(root.ends_with("taji/store"), "{root:?}");
        #[cfg(windows)]
        assert!(
            root.ends_with(r"AppData\Local\Taji\store"),
            "Windows default should sit under %LOCALAPPDATA%, got {root:?}"
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn the_unix_root_follows_an_absolute_xdg_data_home() {
        let home = Some(PathBuf::from("/home/me"));
        assert_eq!(
            unix_root(Some("/mnt/data".into()), home.clone()),
            Some(PathBuf::from("/mnt/data/taji/store"))
        );
        for unusable in [None, Some("".into()), Some("relative".into())] {
            assert_eq!(
                unix_root(unusable, home.clone()),
                Some(PathBuf::from("/home/me/.local/share/taji/store"))
            );
        }
        assert_eq!(unix_root(None, None), None);
    }

    /// Python's `xxhash.xxh3_64_intdigest` (4.0.2) of the same keys, two's
    /// complement: what `ui/walk/seed.py` writes.
    #[test]
    fn a_dataset_id_is_seed_pys() {
        assert_eq!(
            dataset_id("bars:alpaca:AAPL:D:split-spinoff"),
            -4_373_485_262_927_652_308
        );
        assert_eq!(
            dataset_id("bars:alpaca:AAPL:1m:split-spinoff"),
            1_636_433_291_353_555_640
        );
    }

    #[test]
    fn a_test_build_never_falls_back_to_the_users_store() {
        let fallback = fallback_root().unwrap();
        assert!(fallback.starts_with(std::env::temp_dir()));
        assert_ne!(Some(fallback), default_root());
    }
}
