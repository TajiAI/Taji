//! Chart objects: indicators and annotations under one [`ChartObject`] trait. Ids and
//! provenance, the HLC-tagged undo log, the R-tree spatial index, annotation primitives
//! and their store, and the agent command envelope (schemas, ingest, validation).
//!
//! [`ChartObjectState`] keeps `objects` and `spatial_index` in sync through `add`,
//! `remove` and `mutate`. [`record_and_apply`] ([`recording`]) is the only production
//! recording entry point; it captures the pre-state snapshot per the truth table in
//! [`undo`]. `IndicatorBinding` is host-private, not defined here.

#![forbid(unsafe_code)]

pub mod agent_command;
pub mod agent_dto;
pub mod agent_error;
pub mod agent_ingest;
pub mod annotation;
pub mod boundary;
pub mod command;
pub mod geometry;
pub mod hlc;
pub mod id;
pub mod object;
pub mod recording;
pub mod registry;
pub mod snapshot;
pub mod source;
pub mod spatial;
pub mod store;
pub mod undo;

pub use agent_command::{
    AddAnnotationCmd, AddIndicatorCmd, AgentCommand, DeleteObjectCmd, RemoveIndicatorCmd,
    SetAnchorsCmd, SetSymbolCmd, SetTimeframeCmd, SetVisibleRangeCmd, TOOL_ADD_ANNOTATION,
    TOOL_ADD_INDICATOR, TOOL_DELETE_OBJECT, TOOL_REMOVE_INDICATOR, TOOL_SET_ANCHORS,
    TOOL_SET_SYMBOL, TOOL_SET_TIMEFRAME, TOOL_SET_VISIBLE_RANGE, TOOL_UPDATE_ANNOTATION,
    TOOL_UPDATE_INDICATOR, UpdateAnnotationCmd, UpdateIndicatorCmd, agent_tool_schemas,
};
pub use agent_dto::{
    AgentAnnotationPatch, AgentLayoutPreset, AgentLineWidth, AgentPaneKind, AgentPanePosition,
    AgentStyle, AgentWindow, DtoConversionError, PopupRect, timeframe_schema,
};
pub use agent_error::{IngestRejection, RuntimeRejectionCode, SchemaViolation, ViolationCode};
pub use agent_ingest::{
    MAX_ENVELOPE_BYTES, MAX_ENVELOPE_DEPTH, MAX_VIOLATIONS, ingest_chart_command,
};
pub use annotation::{
    Anchor, Annotation, AnnotationAnchors, AnnotationPatch, AnnotationPrimitive, AnnotationScope,
    AnnotationStyle, ClearableLabel, DrawingTool, DrawingV1, FibRetracementV1, HorizontalV1,
    Levels, LineStyle, Points, PositionSide, PositionV1, RectangleV1, TEXT_SIZES, TextStyle,
    TextV1, TrendlineV1, UtcSeconds, VerticalV1, Visibility,
};
pub use boundary::{PaneViewSnapshot, VisibleRangeSnapshot};
pub use command::ChartCommand;
pub use geometry::{AnchorDelta, ChartAabb, ChartCommandError, ChartObjectState, ChartPoint};
pub use hlc::{HlcClock, HybridLogicalClock, NodeId};
pub use id::ObjectId;
pub use object::{Bar, ChartObject, Placement};
pub use recording::{apply_unrecorded, needs_snapshot, record_and_apply, record_and_apply_from};
pub use registry::{IndicatorRegistry, RegistryError};
pub use snapshot::{
    AnnotationSnapshot, ChartObjectSnapshot, ChartObjectSnapshotPayload, IndicatorBindingSnapshot,
};
pub use source::{ChartObjectSource, DeskId, ObjectOwner, TurnId};
pub use spatial::{SpatialEntry, SpatialIndex, SpatialIndexError};
pub use store::{AnnotationFilter, AnnotationRecord, AnnotationSet, AnnotationStore};
pub use undo::{EditSeq, UNDO_STACK_CAPACITY, UndoAct, UndoLogEntry, UndoStack};
