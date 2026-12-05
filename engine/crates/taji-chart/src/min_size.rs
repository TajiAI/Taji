//! Per-pane minimum-size hint for pane-layout drag clamps.
//!
//! Lives in `taji-chart` (not `taji-pane-layout`) because [`crate::Pane::min_size`]
//! returns `MinSize` and the trait is defined here. `taji-pane-layout::grid_layout`
//! re-exports `MinSize` + `AxisMin` for layout consumers; the dependency
//! direction `taji-pane-layout → taji-chart` is preserved (no cycle).
//!
//! # Validation discipline
//!
//! Smart constructors ([`AxisMin::proportion`], [`AxisMin::absolute`]) enforce
//! the f32 invariants — finite, positive, `Proportion(p)` ≤ 1.0. Raw enum
//! variants stay `pub` for `match` ergonomics in callers (discouraged at
//! construction, required for pattern matching).
//! Inside `MinSize::DEFAULT` and `impl Pane::min_size` overrides we use raw
//! literals: those values are author-controlled compile-time constants and
//! runtime validation would be cycles wasted.

use std::fmt;

use thiserror::Error;

/// Per-axis minimum-size hint. **Per-axis** because a pane kind may need a
/// `Proportion` width and an `Absolute` height at once.
///
/// `Absolute(px)`: fixed logical pixels regardless of viewport extent. The
/// [`Pane`] trait default. Acceptable values: `px ≥ 0.0` (smart constructor clamps NaN /
/// negative / infinite to `0.0`; zero is legal — phantom-pane sentinel).
///
/// `Proportion(frac)`: fraction of viewport's same-axis extent. Acceptable
/// values: `0.0 < p ≤ 1.0` (smart constructor returns
/// [`MinSizeError::InvalidProportion`] otherwise).
///
/// `PartialEq` derived (a deliberate exception to "no `PartialEq` on layout
/// state"): `AxisMin` is a leaf descriptor type
/// not live state, all f32 inputs pass smart-constructor validation rejecting
/// NaN, and tests need `assert_eq!(stub.min_size(), MinSize { … })` against
/// it.
///
/// [`Pane`]: crate::Pane
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AxisMin {
    /// Fixed logical pixels.
    Absolute(f32),
    /// Fraction of viewport's same-axis extent. `0.0 < p ≤ 1.0`.
    Proportion(f32),
}

impl AxisMin {
    /// Smart constructor for [`AxisMin::Proportion`]. Rejects `0.0`, negative,
    /// NaN, infinite, or `> 1.0`. The upper bound `≤ 1.0` is enforced because
    /// a min above viewport extent is structurally unsatisfiable.
    pub fn proportion(p: f32) -> Result<Self, MinSizeError> {
        if p.is_finite() && p > 0.0 && p <= 1.0 {
            Ok(Self::Proportion(p))
        } else {
            Err(MinSizeError::InvalidProportion { value: p })
        }
    }

    /// Smart constructor for [`AxisMin::Absolute`]. Negative / NaN / infinite
    /// inputs clamp to `0.0` (phantom panes legitimately pass `0.0`; refusing
    /// a clean default for malformed inputs would explode at every test stub).
    /// Total infallibility by design — non-finite is treated as "no min."
    #[must_use]
    pub fn absolute(px: f32) -> Self {
        Self::Absolute(if px.is_finite() && px >= 0.0 { px } else { 0.0 })
    }

    /// Resolve to a concrete pixel extent against the viewport's same-axis
    /// extent. `Absolute(px)` returns `px` unchanged; `Proportion(frac)`
    /// returns `viewport_axis_extent * frac`.
    ///
    /// Layout compute paths call this once per drag-clamp / per-frame to
    /// convert the hint into a concrete clamp ceiling.
    #[must_use]
    pub fn resolve(self, viewport_axis_extent: f32) -> f32 {
        match self {
            Self::Absolute(px) => px,
            Self::Proportion(frac) => viewport_axis_extent * frac,
        }
    }
}

/// Per-pane min-size hint as a `(width, height)` pair of [`AxisMin`]s.
///
/// A per-axis pair rather than a single `Absolute(w, h) | Proportion(w, h)`
/// variant, so a pane kind can have a width responsive to the viewport and an
/// absolute height. (ChartPane uses an all-absolute min — a proportional width
/// min froze the ColumnEdge drag on 50/50 layouts — but the per-axis split
/// stays for pane kinds that need the hybrid, such as an inspector or floating
/// panel.)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MinSize {
    pub width: AxisMin,
    pub height: AxisMin,
}

impl MinSize {
    /// Generic-pane default per the [`Pane::min_size`] trait default impl.
    /// `(240 × 180)` absolute matches the previous tuple-default literal.
    /// Stays a raw struct literal: author-controlled compile-time values;
    /// runtime validation would be cycles wasted.
    ///
    /// [`Pane::min_size`]: crate::Pane::min_size
    pub const DEFAULT: Self = Self {
        width: AxisMin::Absolute(240.0),
        height: AxisMin::Absolute(180.0),
    };

    /// Construct from absolute pixel widths + heights. Convenience for
    /// non-chart pane impls (most stubs use this; chart pane uses raw literal
    /// to combine `Proportion` width with `Absolute` height).
    #[must_use]
    pub fn absolute(width_px: f32, height_px: f32) -> Self {
        Self {
            width: AxisMin::absolute(width_px),
            height: AxisMin::absolute(height_px),
        }
    }

    /// Resolve both axes against a viewport `(width, height)` pair. Returns
    /// concrete `(min_width_px, min_height_px)`. Drag-clamp paths call this
    /// once at drag-start to bake the hint into a clamp ceiling.
    #[must_use]
    pub fn resolve(self, viewport: (f32, f32)) -> (f32, f32) {
        (
            self.width.resolve(viewport.0),
            self.height.resolve(viewport.1),
        )
    }
}

impl Default for MinSize {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl fmt::Display for AxisMin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Absolute(px) => write!(f, "{px}px"),
            Self::Proportion(p) => write!(f, "{:.2}vp", p),
        }
    }
}

impl fmt::Display for MinSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}×{}", self.width, self.height)
    }
}

/// Smart-constructor failure for [`AxisMin`]: separate variants per kind, not a
/// `kind: &'static str` discriminator.
///
/// `AxisMin::absolute` is total (clamps malformed inputs to `0.0`) so there's
/// no `InvalidAbsolute` variant — only `InvalidProportion`.
#[derive(Clone, Copy, Debug, Error, PartialEq)]
#[non_exhaustive]
pub enum MinSizeError {
    /// `AxisMin::proportion` rejected `value`. Must be finite, `> 0.0`, `≤ 1.0`.
    /// Above `1.0` rejected because a min above viewport extent is structurally
    /// unsatisfiable. Zero rejected because a zero-min on a `Proportion` axis
    /// is meaningless (use `AxisMin::absolute(0.0)` for phantom-pane sentinels).
    #[error("invalid AxisMin::Proportion value {value}: must be finite, > 0.0, ≤ 1.0")]
    InvalidProportion { value: f32 },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proportion_accepts_valid() {
        assert_eq!(AxisMin::proportion(0.5).unwrap(), AxisMin::Proportion(0.5));
        assert_eq!(AxisMin::proportion(1.0).unwrap(), AxisMin::Proportion(1.0));
        assert_eq!(
            AxisMin::proportion(0.0001).unwrap(),
            AxisMin::Proportion(0.0001)
        );
    }

    #[test]
    fn proportion_rejects_zero() {
        assert!(matches!(
            AxisMin::proportion(0.0),
            Err(MinSizeError::InvalidProportion { .. })
        ));
    }

    #[test]
    fn proportion_rejects_negative() {
        assert!(matches!(
            AxisMin::proportion(-0.5),
            Err(MinSizeError::InvalidProportion { .. })
        ));
    }

    #[test]
    fn proportion_rejects_above_one() {
        assert!(matches!(
            AxisMin::proportion(1.0001),
            Err(MinSizeError::InvalidProportion { .. })
        ));
        assert!(matches!(
            AxisMin::proportion(2.0),
            Err(MinSizeError::InvalidProportion { .. })
        ));
    }

    #[test]
    fn proportion_rejects_nan_and_infinite() {
        assert!(matches!(
            AxisMin::proportion(f32::NAN),
            Err(MinSizeError::InvalidProportion { .. })
        ));
        assert!(matches!(
            AxisMin::proportion(f32::INFINITY),
            Err(MinSizeError::InvalidProportion { .. })
        ));
        assert!(matches!(
            AxisMin::proportion(f32::NEG_INFINITY),
            Err(MinSizeError::InvalidProportion { .. })
        ));
    }

    #[test]
    fn absolute_accepts_valid() {
        assert_eq!(AxisMin::absolute(0.0), AxisMin::Absolute(0.0));
        assert_eq!(AxisMin::absolute(240.0), AxisMin::Absolute(240.0));
    }

    #[test]
    fn absolute_clamps_negative_to_zero() {
        assert_eq!(AxisMin::absolute(-100.0), AxisMin::Absolute(0.0));
    }

    #[test]
    fn absolute_clamps_nan_and_infinite_to_zero() {
        assert_eq!(AxisMin::absolute(f32::NAN), AxisMin::Absolute(0.0));
        assert_eq!(AxisMin::absolute(f32::INFINITY), AxisMin::Absolute(0.0));
        assert_eq!(AxisMin::absolute(f32::NEG_INFINITY), AxisMin::Absolute(0.0));
    }

    #[test]
    fn absolute_resolve_returns_input() {
        assert_eq!(AxisMin::Absolute(280.0).resolve(1000.0), 280.0);
        assert_eq!(AxisMin::Absolute(0.0).resolve(1000.0), 0.0);
    }

    #[test]
    fn proportion_resolve_scales_with_viewport() {
        assert_eq!(AxisMin::Proportion(0.5).resolve(1000.0), 500.0);
        assert_eq!(AxisMin::Proportion(0.5).resolve(2000.0), 1000.0);
        assert_eq!(AxisMin::Proportion(1.0).resolve(800.0), 800.0);
    }

    #[test]
    fn min_size_default_matches_legacy_tuple() {
        let d = MinSize::DEFAULT;
        assert_eq!(d.width, AxisMin::Absolute(240.0));
        assert_eq!(d.height, AxisMin::Absolute(180.0));
        assert_eq!(d.resolve((1000.0, 1000.0)), (240.0, 180.0));
    }

    #[test]
    fn min_size_absolute_helper() {
        let m = MinSize::absolute(280.0, 200.0);
        assert_eq!(m.width, AxisMin::Absolute(280.0));
        assert_eq!(m.height, AxisMin::Absolute(200.0));
    }

    #[test]
    fn min_size_resolve_per_axis() {
        let m = MinSize {
            width: AxisMin::Proportion(0.5),
            height: AxisMin::Absolute(200.0),
        };
        assert_eq!(m.resolve((1240.0, 800.0)), (620.0, 200.0));
        assert_eq!(m.resolve((600.0, 400.0)), (300.0, 200.0));
    }

    #[test]
    fn min_size_default_impl_matches_const() {
        assert_eq!(MinSize::default(), MinSize::DEFAULT);
    }

    #[test]
    fn axis_min_partial_eq() {
        assert_eq!(AxisMin::Absolute(100.0), AxisMin::Absolute(100.0));
        assert_ne!(AxisMin::Absolute(100.0), AxisMin::Absolute(101.0));
        assert_ne!(AxisMin::Absolute(100.0), AxisMin::Proportion(0.5));
    }

    #[test]
    fn min_size_partial_eq() {
        let a = MinSize::absolute(280.0, 200.0);
        let b = MinSize::absolute(280.0, 200.0);
        assert_eq!(a, b);
    }

    #[test]
    fn display_format() {
        assert_eq!(format!("{}", AxisMin::Absolute(240.0)), "240px");
        assert_eq!(format!("{}", AxisMin::Proportion(0.5)), "0.50vp");
        assert_eq!(format!("{}", MinSize::DEFAULT), "240px×180px");
    }
}
