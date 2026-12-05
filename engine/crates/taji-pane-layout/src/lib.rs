//! PaneLayout — geometric layout root + the product `Desk`.
//!
//! `PaneLayout` places a layout's panes on the canvas through the split
//! [`tree`]; `Desks` / `Desk` build the runtime state on top of it.

#![forbid(unsafe_code)]

pub mod desk;
pub mod error;
pub mod pane_layout;
pub mod persist;
pub mod settings;
pub mod tree;

pub use desk::{
    Alert, Axis, ChartStyle, Condition, Day, Desk, DeskLayout, Desks, DesksError, DesksResult,
    Fired, Flag, Hours, Link, Listed, Note, Notify, Operand, PaneView, Plot, Repeat, SECTION,
    Scale, Schedule, SeriesRecord, ShelvedList, Spot, State, SymbolDisplay, SymbolNote, Sync,
    Trigger, ViewPane, Watch, WatchColumn, Watchlists, When, price_words,
};
pub use error::{PaneLayoutError, Result};
pub use pane_layout::{
    KindPane, PaneLayout, annotation_shows_on_pane, filter_annotations_for_pane,
};
pub use persist::{
    DeskLayoutRecord, DeskMeta, IndicatorRebind, IndicatorRecord, LAYOUT_SCHEMA_VERSION,
    LayoutRecord, LayoutSlot, PaneKindRecord, PaneRecord, PersistDecodeError, RestoreError,
    ShelvedLayout, VisibleRangeRecord, capture, capture_pane_view_snapshots, decode, encode,
};
pub use settings::ChartSettings;
pub use tree::{Position, Preset, Tree, TreeError};
