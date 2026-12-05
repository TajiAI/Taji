//! An agent's TypeScript indicator: stripped to the JS V8 runs with positions
//! kept, then compiled and run on the [`Lane`], one V8 isolate on its own
//! thread whose `ta` is the substrate's wasm, so a script's RSI is the
//! built-in's RSI. The lane runs in the kernel process, V8 15.2.124.1 under
//! `v8` 152.2.0, and is a resource bound, not a security boundary: a run past
//! its CPU budget, a heap past its limit or a throw is a [`Fault`] and the
//! lane goes on, but a script that exploits a V8 bug runs native code as the
//! kernel. The budget holds only while V8 honours `terminate_execution`, which
//! is why TurboFan is off. `docs/architecture/security.md` has the boundary.
//! [`Lane::check`] reports what a script does before a chart draws it.

mod check;
mod cpu;
mod lane;
#[cfg(test)]
mod perf;
#[cfg(test)]
mod series;
mod strip;
pub use check::{Drawn, Invariant, PlotStats, Report, TICKED, TestResult, fixture, fixture_feeds};
pub use lane::{
    Batch, Compiled, DefId, Fault, FaultKind, InstanceId, Lane, NO_DRAWINGS, Stepped, TICK,
};
pub use strip::{Diagnostic, strip};
