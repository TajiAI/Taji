//! Host for Taji's indicators: [`IndicatorHost`] binds a definition by name
//! off what plugins registered (a plugin's chart [`Layer`] among them) and
//! validates its params, and [`IndicatorBinding`]
//! is the [`ChartObject`](taji_chart_objects::ChartObject) a pane holds for it.
//! `session` classifies the per-bar session fields; [`settings`] splits the
//! reserved settings (`source`, `calc`, `calc_closes`, `offset`, `origin`,
//! `style`) off indicator params and validates them. [`customs`] holds a
//! Desk's agent-written definitions, versioned `name@N`, which bind and
//! validate like a built-in.
//!
//! Dep direction is `taji-indicators-host -> taji-chart-objects` (one-way).

#![forbid(unsafe_code)]

pub mod compute;
pub mod customs;
mod indicator_binding;
mod registry;
mod session;
pub mod settings;

pub use indicator_binding::IndicatorBinding;
pub use registry::{Found, IndicatorHost, Layer, Layers, Missing, Owner, property, taken};
pub use session::{Calendars, Session, SessionSpec, Sessions, nests, yyyymmdd};
pub use settings::validate;
