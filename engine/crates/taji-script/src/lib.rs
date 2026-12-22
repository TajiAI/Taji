//! An agent's indicator, compiled and run on the [`Lane`]: one Rust file, `indicator.rs` (`use taji::*;`),
//! compiled by the bundled `rustc` against Taji's SDK and run under wasmtime with fuel and every memory
//! capped, one instance per bound use. Its `ta` is `taji-ta` linked in, so a script's RSI is the built-in's
//! RSI. A panic, a trap, a run past its fuel or memory past the cap is a [`Fault`] of that instance alone;
//! `docs/architecture/security.md` has the boundary. [`Lane::check`] reports what a script does before a
//! chart draws it. Where [`set_cache`] names a directory, each stored source's module is compiled once, by
//! rustc and by wasmtime, and read from there after, wasmtime's native code only under its [`Seal`], a MAC no
//! other program makes.
//!
//! A strategy module runs under [`strategy::Strategy`], on an engine of its own.

mod check;
mod floor;
#[cfg(test)]
mod heavy_golden;
mod lane;
#[cfg(test)]
mod perf;
mod rustc;
pub mod strategy;
mod wasm;
pub use check::{Drawn, Invariant, PlotStats, Report, TICKED, fixture, fixture_feeds};
pub use lane::{
    Batch, Compiled, DefId, Fault, FaultKind, InstanceId, Lane, NO_DRAWINGS, Seal, Stepped,
    faulted_at, lay, set_cache,
};
pub use rustc::Diagnostic;
pub use rustc::compiler;
#[doc(hidden)]
pub use rustc::{COMMON, RLIB, ROOT, rustc_runs};
pub use wasm::{BAR_FUEL, STEP_FUEL};
#[doc(hidden)]
pub use wasm::{Columns, Told, told};
