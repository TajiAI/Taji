//! Boot-time decisions, extracted from `main()` so they are unit-testable
//! without a tokio runtime or a window. Mirrors `taji::agent_dispatch`: pure
//! decision logic lives here; `main()` calls it.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use taji_types::DeskId;

/// Whether boot issues the initial pipeline subscription. `snapshot` mirrors
/// `std::env::var_os("TAJI_SNAPSHOT")`; `restored` is whether a restored desk
/// names a chart pane to pre-load.
///
/// Only a restored pane is waiting for those bars. A snapshot boot carries its
/// own, and a fresh boot has no desk: asking for the default symbol there
/// answers a keyless user with "No data for RKLB" for a symbol they never chose.
#[must_use]
pub fn subscribes_at_boot(snapshot: Option<&OsStr>, restored: bool) -> bool {
    snapshot.is_none() && restored
}

/// Whether boot opens the hub store and reads the Desks and the kept globals.
/// `snapshot` mirrors `std::env::var_os("TAJI_SNAPSHOT")`.
///
/// A snapshot boot reads a recording off disk and writes nothing: no store,
/// no Desk directory, nothing kept in the settings.
#[must_use]
pub fn opens_store_at_boot(snapshot: Option<&OsStr>) -> bool {
    snapshot.is_none()
}

/// The Desk directories a boot that seats none still reads (`Native::desk_dirs`):
/// a snapshot boot seats no Desk, so the ones under `desks`
/// (`desks_dir::desks_dir`) are read once here. Every other boot seats its
/// Desks and finds them in `desk_dirs`.
#[must_use]
pub fn unseated_desks(snapshot: Option<&OsStr>, desks: Option<&Path>) -> Vec<(DeskId, PathBuf)> {
    match desks {
        Some(dir) if snapshot.is_some() => crate::desks_dir::load(dir)
            .into_iter()
            .map(|(path, meta, _, _)| (meta.id, path))
            .collect(),
        _ => Vec::new(),
    }
}

/// The chart viewport a headless process (`TAJI_HEADLESS=1`) works against: a
/// pane is state, and it is sized whether or not anything draws it. The numbers
/// are a plain 720p chart area — visible range, bar spacing, the object
/// hit-boxes a client reads and each pane's rect are all
/// derived from them, so they need to be ordinary rather than exact.
pub const HEADLESS_CHART_W: f64 = 1280.0;
pub const HEADLESS_CHART_H: f64 = 720.0;

/// The same viewport as a rect, for the bounds every Desk's layout is sized
/// by ([`Desks::on_window_resized`]). There is no frame to feed it from, so
/// without this a layout keeps `window_bounds() == None`: no pane is sized and
/// no point hits a pane.
///
/// [`Desks::on_window_resized`]: taji_pane_layout::Desks::on_window_resized
#[must_use]
pub fn headless_viewport() -> taji_chart::Rect {
    taji_chart::Rect::new(0.0, 0.0, HEADLESS_CHART_W as f32, HEADLESS_CHART_H as f32)
}

/// The log target of [`step`]'s lines, which the window's starting page reads
/// off `taji.log` (`window/src/starting.ts`).
pub const STEP: &str = "taji::boot";

/// A step of the boot a person waits on, in the words the starting page shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The bundle's resources laid into the Taji home ([`crate::resources::lay_bundled`]).
    Laying,
    /// The `at`th of the `of` bundled plugins admitted, counted from 1.
    Plugins { at: usize, of: usize },
    /// The trading root booted.
    Trading,
}

impl std::fmt::Display for Step {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Laying => f.write_str("laying Taji's files"),
            Self::Plugins { at, of } => write!(f, "starting plugins {at} of {of}"),
            Self::Trading => f.write_str("starting the trading core"),
        }
    }
}

/// `step`'s line in the log, under [`STEP`].
pub fn step(step: Step) {
    log::info!(target: STEP, "{step}");
}

#[cfg(test)]
mod tests {

    use super::*;

    /// A snapshot boot writes nothing: a pre-M12b Desk's flat playbook stays
    /// where it is, for the stateful boot to move.
    #[test]
    fn a_snapshot_boot_leaves_a_flat_playbook_in_place() {
        let dir = tempfile::tempdir().expect("a temp desks dir");
        let desk = taji_pane_layout::Desk::new(taji_pane_layout::PaneLayout::create());
        let path = crate::desks_dir::create(dir.path(), &desk).expect("a desk");
        let flat = path.join(crate::desks_dir::PLAYBOOKS).join("swing.md");
        std::fs::create_dir_all(flat.parent().unwrap()).unwrap();
        std::fs::write(&flat, "flat text").unwrap();

        let unseated = unseated_desks(Some(OsStr::new("/tmp/snap")), Some(dir.path()));
        assert_eq!(unseated, [(desk.id, path.clone())]);
        assert_eq!(std::fs::read_to_string(&flat).unwrap(), "flat text");
        assert!(
            !path
                .join(crate::desks_dir::PLAYBOOKS)
                .join("swing")
                .exists()
        );
    }

    #[test]
    fn a_snapshot_boot_subscribes_to_nothing() {
        assert!(!subscribes_at_boot(
            Some(OsStr::new("/tmp/snap-rklb")),
            true
        ));
        assert!(subscribes_at_boot(None, true));
    }

    #[test]
    fn a_fresh_boot_subscribes_to_nothing() {
        assert!(!subscribes_at_boot(None, false));
    }

    #[test]
    fn a_snapshot_boot_opens_no_store() {
        assert!(!opens_store_at_boot(Some(OsStr::new("/tmp/snap-rklb"))));
        assert!(opens_store_at_boot(None));
    }

    #[test]
    fn a_boot_step_reads_as_the_starting_page_says_it() {
        assert_eq!(Step::Laying.to_string(), "laying Taji's files");
        assert_eq!(
            Step::Plugins { at: 3, of: 12 }.to_string(),
            "starting plugins 3 of 12"
        );
        assert_eq!(Step::Trading.to_string(), "starting the trading core");
    }
}
