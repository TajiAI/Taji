//! Pure additive anchor shifts for the [`Annotation`](super::primitive::Annotation)
//! `ChartObject` impl. Named `math` (not `geometry`) to avoid confusion with
//! [`crate::geometry`], which owns the core chart-space types. Stateless, and
//! `pub(super)`-scoped to the `annotation` module.

use super::value_types::Anchor;
use crate::geometry::AnchorDelta;

/// Shift one anchor by an [`AnchorDelta`], per the anchor's free axes. Pure
/// additive (no clamp). `TimePrice` shifts both; `TimeOnly` / `TimeRange` shift
/// time; `PriceOnly` shifts price.
pub(super) fn shift_anchor(a: &mut Anchor, delta: AnchorDelta) {
    match a {
        Anchor::TimePrice { time, price } => {
            *time += delta.d_time_secs;
            *price += delta.d_price;
        }
        Anchor::TimeOnly { time } => {
            *time += delta.d_time_secs;
        }
        Anchor::PriceOnly { price } => {
            *price += delta.d_price;
        }
        Anchor::TimeRange { start, end } => {
            *start += delta.d_time_secs;
            *end += delta.d_time_secs;
        }
    }
}
