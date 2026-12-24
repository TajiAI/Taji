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

    /// A number no axis can be: a proportion outside (0, 1] is refused, an
    /// extent below zero or not finite is taken as zero.
    #[test]
    fn a_proportion_out_of_range_is_refused_where_an_absolute_is_clamped_to_zero() {
        for p in [0.5, 1.0, 0.0001] {
            assert_eq!(AxisMin::proportion(p).unwrap(), AxisMin::Proportion(p));
        }
        for p in [
            0.0,
            -0.5,
            1.0001,
            2.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ] {
            assert!(
                matches!(
                    AxisMin::proportion(p),
                    Err(MinSizeError::InvalidProportion { .. })
                ),
                "{p}"
            );
        }
        for (px, kept) in [
            (0.0, 0.0),
            (240.0, 240.0),
            (-100.0, 0.0),
            (f32::NAN, 0.0),
            (f32::INFINITY, 0.0),
            (f32::NEG_INFINITY, 0.0),
        ] {
            assert_eq!(AxisMin::absolute(px), AxisMin::Absolute(kept), "{px}");
        }
        let m = MinSize::absolute(280.0, 200.0);
        assert_eq!(m.width, AxisMin::Absolute(280.0));
        assert_eq!(m.height, AxisMin::Absolute(200.0));
    }

    #[test]
    fn a_min_resolves_to_its_pixels_or_its_share_of_the_viewport_per_axis() {
        for (min, extent, px) in [
            (AxisMin::Absolute(280.0), 1000.0, 280.0),
            (AxisMin::Absolute(0.0), 1000.0, 0.0),
            (AxisMin::Proportion(0.5), 1000.0, 500.0),
            (AxisMin::Proportion(0.5), 2000.0, 1000.0),
            (AxisMin::Proportion(1.0), 800.0, 800.0),
        ] {
            assert_eq!(min.resolve(extent), px, "{min} of {extent}");
        }
        let m = MinSize {
            width: AxisMin::Proportion(0.5),
            height: AxisMin::Absolute(200.0),
        };
        assert_eq!(m.resolve((1240.0, 800.0)), (620.0, 200.0));
        assert_eq!(m.resolve((600.0, 400.0)), (300.0, 200.0));
    }

    #[test]
    fn min_size_defaults_to_240_by_180_pixels() {
        let d = MinSize::DEFAULT;
        assert_eq!(d.width, AxisMin::Absolute(240.0));
        assert_eq!(d.height, AxisMin::Absolute(180.0));
        assert_eq!(d.resolve((1000.0, 1000.0)), (240.0, 180.0));
        assert_eq!(MinSize::default(), MinSize::DEFAULT);
    }

    #[test]
    fn display_format() {
        assert_eq!(format!("{}", AxisMin::Absolute(240.0)), "240px");
        assert_eq!(format!("{}", AxisMin::Proportion(0.5)), "0.50vp");
        assert_eq!(format!("{}", MinSize::DEFAULT), "240px×180px");
    }
}
