//! The last rows each read of a written plugin's product served (Fault2: the
//! data outlives the pane that drew it): one file per product and words,
//! `<state dir>/plugins/<id>/served/<sha256 of both>.json`, overwritten by
//! each read answered, its newest [`MAX_LIMIT`] rows and the instant it was
//! served. No version is in its key: after a throw it holds the rows from
//! before it. `get/<id>.<name>?store_only=1` reads it back; an uninstall
//! removes it with the plugin's home.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{PoisonError, RwLock};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use taji_trading::hub::MAX_LIMIT;

use super::health::HealthRead;

/// Taken to read a kept file, and alone to rename one into place: Windows
/// refuses an open of a file while a rename replaces it, where POSIX swaps
/// the name under the reader.
static REPLACING: RwLock<()> = RwLock::new(());

/// One read's last answer.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Served {
    /// When it was served, Unix seconds.
    pub at_utc: i64,
    pub rows: Vec<Value>,
}

/// `read`'s file under `state`; `None` for a product named by no plugin id.
fn path(state: &Path, read: &HealthRead) -> Option<PathBuf> {
    let (id, _) = read.product.split_once('.')?;
    let key = serde_json::to_vec(&(&read.product, &read.words)).ok()?;
    let name = format!("{}.json", crate::install::sha256(&key));
    Some(state.join("plugins").join(id).join("served").join(name))
}

/// `rows`, served now to `read`, kept in place of its last.
pub(crate) fn keep(state: &Path, read: &HealthRead, rows: &[Value]) {
    let Some(path) = path(state, read) else {
        return;
    };
    let served = Served {
        at_utc: taji_types::clock::now().as_second(),
        rows: rows[rows.len().saturating_sub(MAX_LIMIT)..].to_vec(),
    };
    // Its own `.part`: two reads of one product answered at once write two.
    static PARTS: AtomicU64 = AtomicU64::new(0);
    let part = path.with_extension(format!("{}.part", PARTS.fetch_add(1, Ordering::Relaxed)));
    let written = (path.parent().map_or(Ok(()), std::fs::create_dir_all)).and_then(|()| {
        std::fs::write(&part, serde_json::to_vec(&served)?)?;
        let _alone = REPLACING.write().unwrap_or_else(PoisonError::into_inner);
        std::fs::rename(&part, &path)
    });
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    if let Err(e) = written {
        log::warn!("{}: its served rows not kept: {e}", read.product);
    }
}

/// `read`'s last answer, `None` where none is kept.
pub(crate) fn held(state: &Path, read: &HealthRead) -> Option<Served> {
    let path = path(state, read)?;
    let bytes = {
        let _reading = REPLACING.read().unwrap_or_else(PoisonError::into_inner);
        std::fs::read(path).ok()?
    };
    serde_json::from_slice(&bytes)
        .inspect_err(|e| log::warn!("{}: its served rows unreadable: {e}", read.product))
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_rename_leaves_no_part() {
        let state = tempfile::tempdir().unwrap();
        let read = HealthRead {
            product: "acme.rows".into(),
            words: Default::default(),
        };
        let target = path(state.path(), &read).unwrap();
        std::fs::create_dir_all(target.join("in the way")).unwrap();
        keep(state.path(), &read, &[]);
        let left: Vec<_> = (std::fs::read_dir(target.parent().unwrap()).unwrap())
            .map(|entry| entry.unwrap().file_name())
            .filter(|name| name != target.file_name().unwrap())
            .collect();
        assert!(left.is_empty(), "{left:?}");
    }

    #[test]
    fn reads_kept_at_once_leave_one_whole_answer() {
        let state = tempfile::tempdir().unwrap();
        let read = HealthRead {
            product: "acme.rows".into(),
            words: Default::default(),
        };
        keep(state.path(), &read, &[]);
        std::thread::scope(|s| {
            for thread in 1..=8 {
                let (state, read) = (state.path(), &read);
                s.spawn(move || {
                    let rows: Vec<Value> =
                        (0..thread * 500).map(|i| serde_json::json!(i)).collect();
                    for _ in 0..50 {
                        keep(state, read, &rows);
                        assert!(held(state, read).is_some(), "a whole answer is kept");
                    }
                });
            }
        });
    }
}
