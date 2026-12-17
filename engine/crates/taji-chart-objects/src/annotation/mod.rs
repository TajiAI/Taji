//! Annotations — the manual-drawing `ChartObject` family.
//!
//! One [`Annotation`] wraps one of three v1 primitives (horizontal price line,
//! trendline, rectangle), is manipulable / serializable, and is
//! readable AND writable by an agent as structured data (no screenshot). Split
//! by responsibility so each unit stays focused:
//!
//! - `value_types` — the serde leaf types ([`Anchor`], [`AnnotationScope`],
//!   [`AnnotationStyle`], [`LineStyle`], [`UtcSeconds`]) + the pure `Anchor`
//!   field accessors.
//! - `primitive` — the [`Annotation`] struct, the [`AnnotationPrimitive`]
//!   enum, the per-shape `V1` payloads, the typed constructors, and
//!   [`AnnotationAnchors`] (the absolute-geometry payload of `SetAnchors`).
//! - `patch` — [`AnnotationPatch`] / [`ClearableLabel`] + inverse synthesis
//!   for `UpdateAnnotation` undo.
//! - `math` — pure anchor-delta helpers.
//! - `chart_object` — the [`ChartObject`](crate::object::ChartObject) impl
//!   (aabb / translate / snapshot / content-hash).
//!
//! The submodules are private implementation detail; every public type is
//! re-exported here so the stable path is `crate::annotation::X` (matching the
//! pre-split single-file surface that `lib.rs` and `taji-pane-layout` consume).

mod chart_object;
mod math;
mod patch;
mod primitive;
mod value_types;

#[cfg(test)]
mod test_support;

pub use patch::{AnnotationPatch, ClearableLabel};
pub use primitive::{
    Annotation, AnnotationAnchors, AnnotationPrimitive, DrawingTool, DrawingV1, FibRetracementV1,
    HorizontalV1, Levels, Points, PositionSide, PositionV1, RectangleV1, TextV1, TrendlineV1,
    VerticalV1,
};
pub use value_types::{
    Anchor, AnnotationScope, AnnotationStyle, LineStyle, TEXT_SIZES, TextStyle, UtcSeconds,
    Visibility,
};
