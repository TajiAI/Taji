//! Taji's library: the kernel ([`Kernel`], `kernel.rs`) a binary composes
//! with `Kernel::new().run()`, and every module it is built from, so
//! integration tests drive the data pipeline without the kernel loop.
pub mod agent;
pub mod agent_dispatch;
pub mod annotation_apply;
pub mod badge;
pub mod behind;
pub mod boot;
#[allow(dead_code, reason = "no read takes `calc` yet")]
mod calc;
pub mod catalog;
pub mod customs;
pub mod data;
pub mod desks_dir;
pub mod drawing;
pub mod entitlements;
pub mod exit_trace;
pub mod expected;
#[cfg(any(test, feature = "test-support"))]
pub mod fake;
pub mod frozen;
pub mod history_floor;
pub mod home;
pub mod indicators;
pub mod install;
pub mod instance;
pub mod kernel;
#[cfg(test)]
mod made;
pub mod native;
pub mod opener;
pub mod path_bands;
pub mod paths;
pub mod persist_capture;
pub mod playbooks;
pub mod plugin;
pub mod plugin_check;
pub mod plugin_dev;
pub mod preview_lease;
pub mod python;
pub mod reach;
pub mod recipe;
pub mod recorder;
pub mod report;
pub mod requests;
pub mod resources;
pub mod restore_plan;
pub mod seasonals;
pub mod series;
pub mod sessions;
pub mod stock_panes;
pub mod strategies;
pub mod study;
pub mod subcommands;
pub mod symbol_notes;
pub mod table;
pub mod telemetry;
pub mod tls;
pub mod trading;
pub mod tree;
pub mod undo_arbitration;
pub mod update;
pub mod views;
pub mod watches;
pub mod watchlist;
pub mod wire;
pub mod written;

/// The build's version; a composer's packager sets `TAJI_VERSION`.
pub const VERSION: &str = match option_env!("TAJI_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};

#[cfg(test)]
pub(crate) const CRATE_DIR: &str = concat!(env!("TAJI_CHECKOUT"), "/engine/crates/taji");

/// `read` run to its end on this thread, which no runtime drives: a door's,
/// a plugin's or a blocking task's. A hub read inside spawns onto the hub's
/// own runtime. No polars lazy `collect` may run inside `read`: polars calls
/// `block_in_place`, which panics on a current-thread runtime.
pub fn block_on<F: std::future::Future>(read: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime on this thread")
        .block_on(read)
}

/// A hub read run to its end off any runtime: a sync test's.
#[cfg(test)]
pub(crate) trait Block: std::future::Future + Sized {
    fn block(self) -> Self::Output {
        static DRIVER: std::sync::LazyLock<tokio::runtime::Runtime> =
            std::sync::LazyLock::new(|| tokio::runtime::Runtime::new().expect("a runtime"));
        DRIVER.block_on(self)
    }
}

#[cfg(test)]
impl<F: std::future::Future> Block for F {}

#[cfg(any(test, feature = "test-support"))]
pub(crate) use fake::it;
#[cfg(test)]
pub(crate) use fake::logged;

pub use kernel::Kernel;
