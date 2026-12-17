//! Stadium — event-sourced execution core: the actor, the risk gate, the
//! lifecycle and projection folds, and the reconcile passes
//! (`reconcile::listed_pass`, `reconcile::reconcile_pass`) that read a venue's
//! orders and positions through `ReconcileOps`. Money is not read here, and the
//! wake and pause machinery that drives a pass is `taji-trading`'s
//! (`spawn_reconcile_driver`). Correctness is pure folds over `&[Event]`;
//! storage sits behind `journal::Journal`. No dep outside this workspace.

#![forbid(unsafe_code)]

pub mod actor;
pub mod auction;
pub mod boot;
pub mod clock;
pub mod discrepancy;
pub mod error;
pub mod event;
pub mod fillpath;
pub mod gate;
pub mod halt;
pub mod hours;
pub mod journal;
pub mod lifecycle;
pub mod projection;
pub mod reconcile;
pub mod reconcile_ops;
pub mod settlement;
pub mod sim;

pub use actor::{AccountSignals, CancelOutcome};
pub use error::{JournalError, StadiumError};
