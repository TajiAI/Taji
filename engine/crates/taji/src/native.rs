//! The compiled-in tier's door: what a plugin built into this kernel reaches
//! of it, through [`taji_plugin::Build::native`] downcast to [`Native`]. No
//! stability promise (`docs/architecture/plugins.md` § What separates the two
//! tiers?): a kernel change that breaks a caller is fixed in the same commit.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use taji_types::DeskId;

/// Every Desk directory this run holds.
#[derive(Default)]
struct DeskIndex {
    /// Each Desk's directory, made at its first persist pass or at once by a
    /// new Desk. A rename never moves it.
    dirs: HashMap<DeskId, PathBuf>,
    /// Each Desk read off the desks directory at boot that is not a Desk of
    /// this run (it would not restore, or the boot is a snapshot's,
    /// `boot::unseated_desks`): its files are still read.
    unrestored: Vec<(DeskId, PathBuf)>,
}

/// The kernel as a compiled-in plugin reaches it. One, shared by every
/// plugin's [`taji_plugin::Build`].
pub struct Native {
    desks: Option<PathBuf>,
    plane: Mutex<Option<Arc<crate::trading::Plane>>>,
    index: Mutex<DeskIndex>,
    on_account: OnceLock<Box<dyn Fn() -> Vec<String> + Send + Sync>>,
}

impl Native {
    #[must_use]
    pub fn new(desks: Option<PathBuf>) -> Self {
        Self {
            desks,
            plane: Mutex::default(),
            index: Mutex::default(),
            on_account: OnceLock::new(),
        }
    }

    /// The history plane every read goes through: the seated root's hub, else
    /// the dataset cache. From a verb or a worker, never from `build`:
    /// the trading root boots after every plugin is built.
    ///
    /// # Panics
    /// Before the trading root's first boot.
    #[must_use]
    pub fn hub(&self) -> Arc<dyn taji_trading::hub::HistoryPlane> {
        lock(&self.plane)
            .clone()
            .expect("the trading root boots before any verb runs")
    }

    /// The kernel's Desks root, `None` on a stateless or snapshot boot; its
    /// files through `crate::desks_dir`'s pub fns.
    #[must_use]
    pub fn desks(&self) -> Option<PathBuf> {
        self.desks.clone()
    }

    /// `desk`'s directory, once it has one this run.
    #[must_use]
    pub fn desk_dir(&self, desk: DeskId) -> Option<PathBuf> {
        lock(&self.index).dirs.get(&desk).cloned()
    }

    /// Every Desk directory this run holds, the ones that would not restore
    /// and a snapshot's included.
    #[must_use]
    pub fn desk_dirs(&self) -> Vec<(DeskId, PathBuf)> {
        let index = lock(&self.index);
        index
            .dirs
            .iter()
            .map(|(id, path)| (*id, path.clone()))
            .chain(index.unrestored.iter().cloned())
            .collect()
    }

    /// `f` names the nodes an account's move moved, which the loop frames
    /// after it frames the account; in `build`.
    ///
    /// # Panics
    /// On a second.
    pub fn on_account(&self, f: Box<dyn Fn() -> Vec<String> + Send + Sync>) {
        assert!(self.on_account.set(f).is_ok(), "a second account hook");
    }

    /// What [`Self::on_account`]'s hook names, none without one.
    pub(crate) fn account_moved(&self) -> Vec<String> {
        self.on_account.get().map(|f| f()).unwrap_or_default()
    }

    /// The plane [`Self::hub`] answers with from now on.
    pub(crate) fn seat_plane(&self, plane: Arc<crate::trading::Plane>) {
        *lock(&self.plane) = Some(plane);
    }

    /// `desk` made its directory at `path`.
    pub(crate) fn desk_made(&self, desk: DeskId, path: PathBuf) {
        lock(&self.index).dirs.insert(desk, path);
    }

    /// `desk` restored at boot from `path`.
    pub fn desk_restored(&self, desk: DeskId, path: PathBuf) {
        lock(&self.index).dirs.insert(desk, path);
    }

    /// `path` is a Desk's directory this run does not seat.
    pub(crate) fn desk_unrestored(&self, desk: DeskId, path: PathBuf) {
        lock(&self.index).unrestored.push((desk, path));
    }

    /// `desk` was deleted: its directory, where it had one this run.
    pub(crate) fn desk_deleted(&self, desk: DeskId) -> Option<PathBuf> {
        lock(&self.index).dirs.remove(&desk)
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
