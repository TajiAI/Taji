//! The chart state the wire serves: bars, viewport, indicator series,
//! sub-pane layout, pane ids and bindings, and undo. Nothing here draws.
//!
//! Bars arrive through `update_bar`/`append_bar`; `append_bar` silently drops
//! a bar before the last stored one and replaces one at the same time, and the
//! seam and live paths both rely on that to stay monotonic.

#![forbid(unsafe_code)]

pub mod engine;
pub mod min_size;
pub mod pane;
pub mod pane_impl;
pub mod time_format;
pub mod viewport;

pub use engine::{ChartEngine, MIN_CHART_EXTENT_PX, VisibleRangeError};
pub use min_size::{AxisMin, MinSize, MinSizeError};
pub use pane::{ChartBinding, DirtyReasons, Pane, PaneBootstrapState, PaneEvent, PaneId, Rect};
pub use pane_impl::{ChartEngineGuard, ChartPane, PipelineSubscription};
pub use taji_chart_objects::{ChartCommand, ChartObject, ChartPoint, ObjectId, Placement};
pub use time_format::TimeFormatter;
pub use viewport::Viewport;
