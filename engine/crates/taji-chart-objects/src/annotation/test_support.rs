//! Shared `#[cfg(test)]` fixtures for the annotation submodule tests.
//!
//! The behavioral suite ([`chart_object`](super::chart_object)), the patch
//! suite ([`patch`](super::patch)), and the primitive serde suite
//! ([`primitive`](super::primitive)) all build `Annotation`s from the same
//! default style / scope / source + the `tp` time-price anchor shorthand.
//! Centralized here so the fixtures are defined once (DRY) rather than copied
//! per test module.

use super::value_types::{Anchor, AnnotationScope, AnnotationStyle};
use crate::annotation::LineStyle;
use crate::source::{ChartObjectSource, DeskId, ObjectOwner};
use uuid::Uuid;

/// Default opaque-white solid 2px style for tests.
pub(crate) fn test_style() -> AnnotationStyle {
    AnnotationStyle {
        color: 0xFF_FF_FF_FF,
        width: 2.0,
        line_style: LineStyle::Solid,
        opacity: 1.0,
        text: None,
    }
}

pub(crate) fn test_scope() -> AnnotationScope {
    AnnotationScope::Desk
}

pub(crate) fn test_source() -> ChartObjectSource {
    ChartObjectSource {
        owner: ObjectOwner::User,
        desk_id: DeskId(Uuid::now_v7()),
        model: None,
        turn_id: None,
    }
}

pub(crate) fn tp(time: f64, price: f64) -> Anchor {
    Anchor::TimePrice { time, price }
}
