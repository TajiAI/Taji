//! The [`Annotation`] [`ChartObject`](crate::object::ChartObject) + its
//! primitive shapes + the typed constructors.
//!
//! This module owns the *data* — the struct, the primitive enum, the per-shape
//! `V1` payloads, and the `horizontal` / `trendline` / `rectangle` constructors.
//! The geometric behavior (the `ChartObject` impl) lives in
//! [`chart_object`](super::chart_object); the pure math it leans on lives in
//! [`math`](super::math).

use super::value_types::{Anchor, AnnotationScope, AnnotationStyle};
use crate::id::ObjectId;
use crate::source::ChartObjectSource;

/// One drawn annotation — a manipulable, serializable
/// [`ChartObject`](crate::object::ChartObject) wrapping one of its
/// primitives.
///
/// `PartialEq` (NOT `Eq`) — the primitives hold `f64` anchors, matching the
/// `PartialEq`-only discipline of every other f64-bearing type in the crate
/// ([`ChartPoint`](crate::geometry::ChartPoint), [`AnnotationStyle`]).
///
/// **No `created_at` / `modified_at`**:
/// [`translate`](crate::object::ChartObject::translate) is clockless (no HLC
/// in scope), so a `modified_at` stamped here would be stale after every edit.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct Annotation {
    /// Globally-unique identity (UUID v7).
    pub id: ObjectId,
    /// Which primitive shape this annotation draws.
    pub primitive: AnnotationPrimitive,
    /// Optional caption rendered near the annotation (display layer).
    pub label: Option<String>,
    /// Stroke color / width / dash / opacity.
    pub style: AnnotationStyle,
    /// Visibility / sharing scope.
    pub scope: AnnotationScope,
    /// Legend eye-toggle / render gate.
    pub visible: bool,
    /// Manipulation guard.
    pub locked: bool,
    /// Render z-order within the chart-objects layer.
    pub z_index: i16,
    /// The named group of drawings it sits in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Provenance (owner / desk / model / turn).
    pub source: ChartObjectSource,
}

/// The shape an [`Annotation`] draws. Per-variant `V1` payload structs are
/// intentional forward-versioning: a `HorizontalV2` can land beside `V1`
/// without breaking serialized `V1` payloads.
///
/// Serde is internally-tagged on `"kind"` (NOT `"type"`) for crate-wide
/// consistency with [`Anchor`] / [`AnnotationScope`]; the payload lives under
/// `"payload"`. `#[serde(rename_all = "snake_case")]` makes the discriminant
/// `horizontal` / `trendline` / `rectangle` — this type is on the **agent
/// wire** (it is a field of [`AddAnnotationCmd`](crate::agent_command::AddAnnotationCmd)),
/// so it must speak the uniform snake_case the rest of the contract speaks;
/// mixed casing is a contract gap. `#[non_exhaustive]` per the crate convention for
/// cross-boundary enums.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(tag = "kind", content = "payload", rename_all = "snake_case")]
#[schemars(description = "Which shape to draw on the chart. `horizontal` is a \
    full-width price line at one price level. `trendline` is a segment between \
    two time/price anchors, optionally extended to a viewport edge. `rectangle` \
    is an axis-aligned box spanning two opposite time/price corners. \
    `vertical` is a full-height line at one moment in time. \
    `fib_retracement` is a Fibonacci retracement: price levels at ratios of \
    the move between two time/price anchors. `text` is a note at one \
    time/price point whose content is the top-level `label`. `position` is a \
    long or short position: an entry with a stop and a target over a time \
    span. `drawing` is any other drawing tool, named by \
    `payload.tool`, over its time/price `points`. The \
    shape-specific fields live under `payload`.")]
pub enum AnnotationPrimitive {
    /// A full-width horizontal price line.
    #[schemars(description = "A full-width horizontal line at a single price \
        level (e.g. a support or resistance line). Its `payload.anchor` is a \
        price-only anchor; the line spans the entire visible time range.")]
    Horizontal(HorizontalV1),
    /// A 2-anchor line, optionally extended to the viewport edge(s).
    #[schemars(description = "A straight line segment between two time/price \
        anchors `a` and `b`. Set `extend_left`/`extend_right` to project the \
        line past either endpoint to the chart edge (e.g. a trend channel).")]
    Trendline(TrendlineV1),
    /// A 2-anchor axis-aligned rectangle.
    #[schemars(description = "An axis-aligned rectangle whose two opposite \
        corners are the time/price anchors `a` and `b` (e.g. a highlighted \
        zone or consolidation box). Corner order does not matter.")]
    Rectangle(RectangleV1),
    /// A full-height vertical time line.
    #[schemars(description = "A full-height vertical line at one moment in \
        time (e.g. an event or a session open). Its `payload.anchor` is a \
        time-only anchor; the line spans the entire visible price range.")]
    Vertical(VerticalV1),
    /// Price levels at ratios of the `a`→`b` move.
    #[schemars(description = "A Fibonacci retracement over a swing from \
        time/price anchor `a` to `b`: one horizontal level per ratio in \
        `levels`, at `a.price + ratio * (b.price - a.price)` (0 is `a`, 1 is \
        `b`). The usual levels are [0, 0.236, 0.382, 0.5, 0.618, 0.786, 1].")]
    FibRetracement(FibRetracementV1),
    /// A note at one point; its content is the annotation's `label`.
    #[schemars(description = "A text note at one time/price point. Its \
        content is the annotation's top-level `label`, which is required for \
        this kind; `update_annotation` with a new `label` edits it.")]
    Text(TextV1),
    /// An entry, stop and target over a time span.
    #[schemars(description = "A long or short position: a box from `entry` \
        to `end`, the target zone between the entry price and `target`, the \
        stop zone between it and `stop`. A long needs stop < entry < target, \
        a short target < entry < stop.")]
    Position(PositionV1),
    /// Any other tool: its tool, its points, and a levelled tool's ratios.
    #[schemars(description = "A drawing tool by name (`payload.tool`) \
        over its time/price `points`; see `DrawingTool` for each tool's point \
        count and meaning, which take `levels` and which need a `label`.")]
    Drawing(DrawingV1),
}

/// How many points a [`DrawingTool`] takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Points {
    Exactly(usize),
    /// A stroke or a path: this many or more.
    AtLeast(usize),
}

impl Points {
    #[must_use]
    pub fn admits(self, n: usize) -> bool {
        match self {
            Points::Exactly(k) => n == k,
            Points::AtLeast(k) => n >= k,
        }
    }
}

impl std::fmt::Display for Points {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Points::Exactly(k) => write!(f, "{k}"),
            Points::AtLeast(k) => write!(f, "{k} or more"),
        }
    }
}

/// What a tool's `levels` are, and the range each ratio may take.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Levels {
    None,
    /// Ratios in `[-max, max]`, at least one.
    Ratios {
        max: f64,
    },
}

/// One table: each tool's variant, wire name, points, levels, and whether its
/// `label` (text, or an icon's symbol) is required.
macro_rules! drawing_tools {
    ($($variant:ident = $name:literal, $points:expr, $levels:expr, $label:expr;)*) => {
        /// A tool drawn through [`DrawingV1`]: its snake_case name, and
        /// the points it takes.
        #[derive(
            Clone,
            Copy,
            Debug,
            PartialEq,
            Eq,
            Hash,
            serde::Serialize,
            serde::Deserialize,
            schemars::JsonSchema,
        )]
        #[serde(rename_all = "snake_case")]
        #[schemars(description = "A drawing tool, each over its `points` (all \
            `time_price`, in drawing order). Lines: `info_line` (2), `trend_angle` (2), \
            `horizontal_ray` (1, rightward), `cross_line` (1). Channels: `parallel_channel` \
            (3: line 0→1 and its parallel through 2), `regression_trend` (2: the closes' \
            regression between the two times, ±2 standard deviations), `flat_top_bottom` (3: \
            line 0→1 and a level at 2's price), `disjoint_channel` (3). Pitchforks (3: \
            handle 0, prongs 1 and 2; levels): `pitchfork`, `schiff_pitchfork`, \
            `modified_schiff_pitchfork`, `inside_pitchfork`. Fibonacci (levels): \
            `trend_based_fib_extension` (3), `fib_channel` (3), `fib_time_zone` (2: verticals \
            at each ratio of the 0→1 bars, ratios to 100), `fib_speed_resistance_fan` (2), \
            `trend_based_fib_time` (3), `fib_circles` (2: centre 0, radius to 1), `fib_spiral` \
            (2, no levels), `fib_speed_resistance_arcs` (2), `fib_wedge` (3), `pitchfan` (3). \
            Gann: `gann_box` (2, levels), `gann_square_fixed` (2), `gann_square` (2), \
            `gann_fan` (2). Patterns, each point a pivot: `xabcd_pattern` (5), \
            `cypher_pattern` (5), `head_and_shoulders` (7), `abcd_pattern` (4), \
            `triangle_pattern` (4), `three_drives_pattern` (7), `elliott_impulse_wave` (6), \
            `elliott_correction_wave` (4), `elliott_triangle_wave` (6), \
            `elliott_double_combo_wave` (4), `elliott_triple_combo_wave` (6). Cycles (2: one \
            period from 0 to 1): `cyclic_lines`, `time_cycles`, `sine_line`. Forecasting: \
            `position_forecast` (2), `bars_pattern` (2: the bars between the times, copied \
            from point 1 on), `ghost_feed` (2 or more), `sector` (3: centre 0, arc from 1 to \
            2). Volume, computed from the bars: `anchored_vwap` (1), \
            `fixed_range_volume_profile` (2), `anchored_volume_profile` (1). Measures: \
            `price_range`, `date_range`, `date_and_price_range` (2). Shapes: `brush` and \
            `highlighter` (2 or more, the stroke), `arrow_marker` and `arrow` (2: tail, \
            head), `arrow_mark_up` and `arrow_mark_down` (1), `rotated_rectangle` (3), `path` \
            (2 or more, open), `circle` (2: centre, rim), `ellipse` (3: the axis 0→1, 2 on the \
            other), `polyline` (3 or more, closed), `triangle` (3), `arc` (3), `curve` (3: \
            end, control, end), `double_curve` (4: end, control, control, end). Annotation, \
            the text the top-level `label`: `note` (1, label required), `price_note` (2), \
            `pin` (1), `table` (1, label required: rows by newline, cells by tab), \
            `callout` (2: target, box; label required), `comment` (1, label required), \
            `price_label` (1), `signpost` (1, label required), `flag_mark` (1). Icons, the \
            symbol the `label`: `emoji` (1: one emoji), `sticker` (1) and `icon` (1), each a \
            name from Taji's sticker or icon set.")]
        #[non_exhaustive]
        pub enum DrawingTool {
            $($variant,)*
        }

        impl DrawingTool {
            /// Every tool, in menu order.
            pub const ALL: &'static [DrawingTool] = &[$(DrawingTool::$variant,)*];

            /// How many points the tool takes.
            #[must_use]
            pub fn points(self) -> Points {
                match self {
                    $(DrawingTool::$variant => $points,)*
                }
            }

            /// What the tool's `levels` are.
            #[must_use]
            pub fn levels(self) -> Levels {
                match self {
                    $(DrawingTool::$variant => $levels,)*
                }
            }

            /// Whether the tool draws its `label` and needs one.
            #[must_use]
            pub fn needs_label(self) -> bool {
                match self {
                    $(DrawingTool::$variant => $label,)*
                }
            }

            /// The wire name, as serde writes it.
            #[must_use]
            pub fn name(self) -> &'static str {
                match self {
                    $(DrawingTool::$variant => $name,)*
                }
            }
        }
    };
}

use Levels::{None as NoLevels, Ratios};
use Points::{AtLeast, Exactly};

const FIB: Levels = Ratios { max: 5.0 };
/// Time ratios run to the Fibonacci numbers: the time zone stops at 89.
const FIB_TIME: Levels = Ratios { max: 100.0 };

drawing_tools! {
    InfoLine = "info_line", Exactly(2), NoLevels, false;
    TrendAngle = "trend_angle", Exactly(2), NoLevels, false;
    HorizontalRay = "horizontal_ray", Exactly(1), NoLevels, false;
    CrossLine = "cross_line", Exactly(1), NoLevels, false;
    ParallelChannel = "parallel_channel", Exactly(3), NoLevels, false;
    RegressionTrend = "regression_trend", Exactly(2), NoLevels, false;
    FlatTopBottom = "flat_top_bottom", Exactly(3), NoLevels, false;
    DisjointChannel = "disjoint_channel", Exactly(3), NoLevels, false;
    Pitchfork = "pitchfork", Exactly(3), FIB, false;
    SchiffPitchfork = "schiff_pitchfork", Exactly(3), FIB, false;
    ModifiedSchiffPitchfork = "modified_schiff_pitchfork", Exactly(3), FIB, false;
    InsidePitchfork = "inside_pitchfork", Exactly(3), FIB, false;
    TrendBasedFibExtension = "trend_based_fib_extension", Exactly(3), FIB, false;
    FibChannel = "fib_channel", Exactly(3), FIB, false;
    FibTimeZone = "fib_time_zone", Exactly(2), FIB_TIME, false;
    FibSpeedResistanceFan = "fib_speed_resistance_fan", Exactly(2), FIB, false;
    TrendBasedFibTime = "trend_based_fib_time", Exactly(3), FIB, false;
    FibCircles = "fib_circles", Exactly(2), FIB, false;
    FibSpiral = "fib_spiral", Exactly(2), NoLevels, false;
    FibSpeedResistanceArcs = "fib_speed_resistance_arcs", Exactly(2), FIB, false;
    FibWedge = "fib_wedge", Exactly(3), FIB, false;
    Pitchfan = "pitchfan", Exactly(3), FIB, false;
    GannBox = "gann_box", Exactly(2), FIB, false;
    GannSquareFixed = "gann_square_fixed", Exactly(2), NoLevels, false;
    GannSquare = "gann_square", Exactly(2), NoLevels, false;
    GannFan = "gann_fan", Exactly(2), NoLevels, false;
    XabcdPattern = "xabcd_pattern", Exactly(5), NoLevels, false;
    CypherPattern = "cypher_pattern", Exactly(5), NoLevels, false;
    HeadAndShoulders = "head_and_shoulders", Exactly(7), NoLevels, false;
    AbcdPattern = "abcd_pattern", Exactly(4), NoLevels, false;
    TrianglePattern = "triangle_pattern", Exactly(4), NoLevels, false;
    ThreeDrivesPattern = "three_drives_pattern", Exactly(7), NoLevels, false;
    ElliottImpulseWave = "elliott_impulse_wave", Exactly(6), NoLevels, false;
    ElliottCorrectionWave = "elliott_correction_wave", Exactly(4), NoLevels, false;
    ElliottTriangleWave = "elliott_triangle_wave", Exactly(6), NoLevels, false;
    ElliottDoubleComboWave = "elliott_double_combo_wave", Exactly(4), NoLevels, false;
    ElliottTripleComboWave = "elliott_triple_combo_wave", Exactly(6), NoLevels, false;
    CyclicLines = "cyclic_lines", Exactly(2), NoLevels, false;
    TimeCycles = "time_cycles", Exactly(2), NoLevels, false;
    SineLine = "sine_line", Exactly(2), NoLevels, false;
    PositionForecast = "position_forecast", Exactly(2), NoLevels, false;
    BarsPattern = "bars_pattern", Exactly(2), NoLevels, false;
    GhostFeed = "ghost_feed", AtLeast(2), NoLevels, false;
    Sector = "sector", Exactly(3), NoLevels, false;
    AnchoredVwap = "anchored_vwap", Exactly(1), NoLevels, false;
    FixedRangeVolumeProfile = "fixed_range_volume_profile", Exactly(2), NoLevels, false;
    AnchoredVolumeProfile = "anchored_volume_profile", Exactly(1), NoLevels, false;
    PriceRange = "price_range", Exactly(2), NoLevels, false;
    DateRange = "date_range", Exactly(2), NoLevels, false;
    DateAndPriceRange = "date_and_price_range", Exactly(2), NoLevels, false;
    Brush = "brush", AtLeast(2), NoLevels, false;
    Highlighter = "highlighter", AtLeast(2), NoLevels, false;
    ArrowMarker = "arrow_marker", Exactly(2), NoLevels, false;
    Arrow = "arrow", Exactly(2), NoLevels, false;
    ArrowMarkUp = "arrow_mark_up", Exactly(1), NoLevels, false;
    ArrowMarkDown = "arrow_mark_down", Exactly(1), NoLevels, false;
    RotatedRectangle = "rotated_rectangle", Exactly(3), NoLevels, false;
    Path = "path", AtLeast(2), NoLevels, false;
    Circle = "circle", Exactly(2), NoLevels, false;
    Ellipse = "ellipse", Exactly(3), NoLevels, false;
    Polyline = "polyline", AtLeast(3), NoLevels, false;
    Triangle = "triangle", Exactly(3), NoLevels, false;
    Arc = "arc", Exactly(3), NoLevels, false;
    Curve = "curve", Exactly(3), NoLevels, false;
    DoubleCurve = "double_curve", Exactly(4), NoLevels, false;
    Note = "note", Exactly(2), NoLevels, true;
    PriceNote = "price_note", Exactly(2), NoLevels, false;
    Pin = "pin", Exactly(1), NoLevels, false;
    Table = "table", Exactly(1), NoLevels, true;
    Callout = "callout", Exactly(2), NoLevels, true;
    Comment = "comment", Exactly(1), NoLevels, true;
    PriceLabel = "price_label", Exactly(1), NoLevels, false;
    Signpost = "signpost", Exactly(1), NoLevels, true;
    FlagMark = "flag_mark", Exactly(1), NoLevels, false;
    Emoji = "emoji", Exactly(1), NoLevels, true;
    Sticker = "sticker", Exactly(1), NoLevels, true;
    Icon = "icon", Exactly(1), NoLevels, true;
}

/// A drawing tool: which, its points in order, and a levelled tool's ratios.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawingV1 {
    pub tool: DrawingTool,
    #[schemars(description = "The tool's points in drawing order, each a \
        time/price anchor (`{\"kind\":\"time_price\",\"time\":<utc_seconds>,\"price\":<price>}`); \
        as many as the tool takes.")]
    pub points: Vec<Anchor>,
    #[schemars(description = "A levelled tool's ratios (the fib tools but the \
        spiral, the pitchforks, the pitchfan, the Gann box), at least one, each \
        in [-5, 5] (`fib_time_zone` [-100, 100]); the default for the \
        extension and the fib channel is [0, 0.236, 0.382, 0.5, 0.618, 0.786, 1, \
        1.618, 2.618, 3.618, 4.236]. Absent, or empty, for every other tool.")]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub levels: Vec<f64>,
}

/// Horizontal price line — spans the full visible time range at a fixed price.
/// `anchor` is an [`Anchor::PriceOnly`].
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HorizontalV1 {
    /// The price the line sits at. Expected [`Anchor::PriceOnly`].
    #[schemars(description = "The price level the line sits at, as a \
        price-only anchor (`{\"kind\":\"price_only\",\"price\":123.45}`). The \
        price is in the symbol's quote currency. The line spans the full \
        visible time range.")]
    pub anchor: Anchor,
}

/// Trendline — a segment between two anchors, optionally extended past either
/// endpoint to the viewport edge. `a` / `b` are [`Anchor::TimePrice`].
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TrendlineV1 {
    /// First endpoint. Expected [`Anchor::TimePrice`].
    #[schemars(description = "The first endpoint, as a time/price anchor \
        (`{\"kind\":\"time_price\",\"time\":<utc_seconds>,\"price\":<price>}`). \
        `time` is UTC seconds; `price` is in the symbol's quote currency.")]
    pub a: Anchor,
    /// Second endpoint. Expected [`Anchor::TimePrice`].
    #[schemars(description = "The second endpoint, as a time/price anchor \
        (same shape as `a`).")]
    pub b: Anchor,
    /// Extend the line past `a` (the earlier-time end) to the viewport edge.
    #[schemars(description = "When true, project the line past the \
        earlier-time endpoint to the left chart edge. Default false (segment \
        stops at the anchor).")]
    pub extend_left: bool,
    /// Extend the line past `b` (the later-time end) to the viewport edge.
    #[schemars(description = "When true, project the line past the later-time \
        endpoint to the right chart edge. Default false.")]
    pub extend_right: bool,
}

/// Rectangle — an axis-aligned box spanning two opposite corners. `a` / `b` are
/// [`Anchor::TimePrice`]; the box is the min/max bounds of the two.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RectangleV1 {
    /// One corner. Expected [`Anchor::TimePrice`].
    #[schemars(description = "One corner, as a time/price anchor \
        (`{\"kind\":\"time_price\",\"time\":<utc_seconds>,\"price\":<price>}`). \
        The rectangle is the axis-aligned bounding box of the two corners, so \
        corner order does not matter.")]
    pub a: Anchor,
    /// The opposite corner. Expected [`Anchor::TimePrice`].
    #[schemars(description = "The opposite corner, as a time/price anchor \
        (same shape as `a`).")]
    pub b: Anchor,
}

/// Vertical time line — spans the full visible price range at a fixed time.
/// `anchor` is an [`Anchor::TimeOnly`].
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VerticalV1 {
    /// The time the line sits at. Expected [`Anchor::TimeOnly`].
    #[schemars(description = "The moment the line sits at, as a time-only \
        anchor (`{\"kind\":\"time_only\",\"time\":<utc_seconds>}`). The \
        line spans the full visible price range.")]
    pub anchor: Anchor,
}

/// Fibonacci retracement — levels at ratios of the `a`→`b` price move. `a` / `b`
/// are [`Anchor::TimePrice`].
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FibRetracementV1 {
    /// The swing's start, ratio 0. Expected [`Anchor::TimePrice`].
    #[schemars(description = "The swing's start, ratio 0, as a time/price \
        anchor (`{\"kind\":\"time_price\",\"time\":<utc_seconds>,\"price\":<price>}`).")]
    pub a: Anchor,
    /// The swing's end, ratio 1. Expected [`Anchor::TimePrice`].
    #[schemars(description = "The swing's end, ratio 1, as a time/price \
        anchor; its price must differ from `a`'s.")]
    pub b: Anchor,
    /// Ratios of the `a`→`b` price distance, one level each.
    #[schemars(description = "The ratios to draw a level at, each in [-5, 5], \
        at least one. The usual set is [0, 0.236, 0.382, 0.5, 0.618, 0.786, 1].")]
    pub levels: Vec<f64>,
    /// Carry the levels past the later anchor to the right chart edge.
    #[schemars(description = "When true, the levels run from the swing to \
        the right chart edge; false stops them at the swing's later end.")]
    pub extend_right: bool,
}

/// Text note — one point; the content is [`Annotation::label`].
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TextV1 {
    /// Where the note sits. Expected [`Anchor::TimePrice`].
    #[schemars(description = "Where the note sits, as a time/price anchor \
        (`{\"kind\":\"time_price\",\"time\":<utc_seconds>,\"price\":<price>}`).")]
    pub anchor: Anchor,
}

/// Which way a [`PositionV1`] trades.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[schemars(description = "`long` profits above the entry (target above, stop \
    below); `short` profits below it (target below, stop above).")]
pub enum PositionSide {
    Long,
    Short,
}

impl PositionSide {
    /// Whether `stop`, `entry` and `target` sit in this side's order.
    #[must_use]
    pub fn orders(self, stop: f64, entry: f64, target: f64) -> bool {
        match self {
            PositionSide::Long => stop < entry && entry < target,
            PositionSide::Short => target < entry && entry < stop,
        }
    }
}

/// Long or short position — `entry` is [`Anchor::TimePrice`], `end` is
/// [`Anchor::TimeOnly`] (the box's right edge).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PositionV1 {
    /// Long or short; fixed for the object's life.
    #[schemars(description = "`long` or `short`; fixed once drawn.")]
    pub side: PositionSide,
    /// Start time and entry price. Expected [`Anchor::TimePrice`].
    #[schemars(description = "The box's left edge and the entry price, as a \
        time/price anchor (`{\"kind\":\"time_price\",\"time\":<utc_seconds>,\"price\":<price>}`).")]
    pub entry: Anchor,
    /// The box's right edge. Expected [`Anchor::TimeOnly`].
    #[schemars(description = "The box's right edge, as a time-only anchor \
        (`{\"kind\":\"time_only\",\"time\":<utc_seconds>}`), later than \
        `entry`'s time.")]
    pub end: Anchor,
    /// The stop price.
    #[schemars(description = "The stop price, in the symbol's quote currency: \
        below the entry for a long, above it for a short.")]
    pub stop: f64,
    /// The target price.
    #[schemars(description = "The target price, in the symbol's quote \
        currency: above the entry for a long, below it for a short.")]
    pub target: f64,
}

/// Absolute anchor geometry for an existing annotation, addressed by primitive
/// shape. This is the payload of
/// [`ChartCommand::SetAnchors`](crate::command::ChartCommand) — the
/// absolute-geometry write in `{time, price}`.
///
/// **Variant-shaped, anchors-only.** Each variant mirrors an
/// [`AnnotationPrimitive`] shape so `SetAnchors` can replace coordinate values
/// WITHOUT changing the annotation's primitive (a `Trendline` payload applied to
/// a `Rectangle` is rejected at apply with
/// [`ChartCommandError::AnchorShapeMismatch`](crate::geometry::ChartCommandError)).
/// Only anchors travel here — a `Trendline`'s `extend_left` / `extend_right`,
/// plus style / label / scope / z-order / lock / visibility, are untouched.
///
/// Serde mirrors [`AnnotationPrimitive`] (`kind` / `payload`, snake_case) and
/// carries `#[non_exhaustive]` for forward variants. It is **on the
/// agent wire** — the `chart.set_anchors` tool's payload embeds it (NOT at the
/// schema root, so the nested `oneOf` is allowed). The
/// `JsonSchema` derive makes it the single source of truth the agent-side Zod is
/// generated from; `#[schemars(description)]` carries model-facing text. No thin
/// DTO is needed: it carries only [`Anchor`] values, which are already
/// wire-clean and reused verbatim — the geometry-only analogue
/// of [`AnnotationPrimitive`], with no GPU/undo-internal representation to hide.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(tag = "kind", content = "payload", rename_all = "snake_case")]
#[schemars(description = "New absolute anchor geometry for an existing \
    annotation, in chart {time, price} coordinates. The `kind` MUST match the \
    target annotation's shape (each annotation kind takes the same-named \
    anchors); a mismatch is rejected. Only the anchors change — a \
    trendline's extend flags, a fib's levels, a position's side, plus style, \
    label, scope, and z-order are left untouched.")]
pub enum AnnotationAnchors {
    /// New price level for an [`AnnotationPrimitive::Horizontal`]. Expected
    /// [`Anchor::PriceOnly`].
    Horizontal {
        /// The new price level (use a `price_only` anchor).
        #[schemars(description = "The new price level for the horizontal line \
            (a `price_only` anchor).")]
        anchor: Anchor,
    },
    /// New endpoints for an [`AnnotationPrimitive::Trendline`]. Expected
    /// [`Anchor::TimePrice`]. The `extend_left` / `extend_right` flags are NOT
    /// touched.
    Trendline {
        /// First endpoint (a `time_price` anchor).
        #[schemars(description = "The trendline's first endpoint (a `time_price` \
            anchor with both a time and a price).")]
        a: Anchor,
        /// Second endpoint (a `time_price` anchor).
        #[schemars(description = "The trendline's second endpoint (a `time_price` \
            anchor); must differ from `a`.")]
        b: Anchor,
    },
    /// New opposite corners for an [`AnnotationPrimitive::Rectangle`]. Expected
    /// [`Anchor::TimePrice`]; corner order does not matter.
    Rectangle {
        /// One corner (a `time_price` anchor).
        #[schemars(description = "One corner of the rectangle (a `time_price` \
            anchor with both a time and a price).")]
        a: Anchor,
        /// The opposite corner (a `time_price` anchor).
        #[schemars(description = "The opposite corner (a `time_price` anchor); \
            must differ from `a` on both axes.")]
        b: Anchor,
    },
    /// New time for an [`AnnotationPrimitive::Vertical`]. Expected
    /// [`Anchor::TimeOnly`].
    Vertical {
        /// The new time (use a `time_only` anchor).
        #[schemars(description = "The new moment for the vertical line \
            (a `time_only` anchor).")]
        anchor: Anchor,
    },
    /// New swing for an [`AnnotationPrimitive::FibRetracement`]; its levels and
    /// `extend_right` are NOT touched.
    FibRetracement {
        /// The swing's start (a `time_price` anchor).
        #[schemars(description = "The swing's new start, ratio 0 (a \
            `time_price` anchor).")]
        a: Anchor,
        /// The swing's end (a `time_price` anchor).
        #[schemars(description = "The swing's new end, ratio 1 (a \
            `time_price` anchor); its price must differ from `a`'s.")]
        b: Anchor,
    },
    /// New point for an [`AnnotationPrimitive::Text`].
    Text {
        /// The new point (a `time_price` anchor).
        #[schemars(description = "The note's new point (a `time_price` anchor).")]
        anchor: Anchor,
    },
    /// The whole geometry of an [`AnnotationPrimitive::Position`]; its side is
    /// NOT touched.
    Position {
        /// Start time and entry price (a `time_price` anchor).
        #[schemars(description = "The new left edge and entry price (a \
            `time_price` anchor).")]
        entry: Anchor,
        /// The right edge (a `time_only` anchor).
        #[schemars(description = "The new right edge (a `time_only` anchor), \
            later than `entry`'s time.")]
        end: Anchor,
        /// The stop price.
        #[schemars(description = "The new stop price, on the position's \
            stop side of the entry.")]
        stop: f64,
        /// The target price.
        #[schemars(description = "The new target price, on the position's \
            target side of the entry.")]
        target: f64,
    },
    /// New points for an [`AnnotationPrimitive::Drawing`]; its tool and levels
    /// are NOT touched.
    Drawing {
        #[schemars(description = "The drawing's new points (`time_price` \
            anchors), as many as its tool takes.")]
        points: Vec<Anchor>,
    },
}

impl AnnotationAnchors {
    /// Extract the current anchors of `primitive` verbatim (no normalization).
    ///
    /// Used to synthesize the snapshot-based [`ChartCommand::SetAnchors`]
    /// undo inverse: applying `SetAnchors(of(prior_primitive))` restores the
    /// exact prior coordinates — byte-identical, because it is an absolute set.
    ///
    /// Exhaustive — NO `_` wildcard: a future [`AnnotationPrimitive`] variant
    /// must force an anchors-shape decision here at compile time.
    #[must_use]
    pub fn of(primitive: &AnnotationPrimitive) -> Self {
        match primitive {
            AnnotationPrimitive::Horizontal(h) => {
                AnnotationAnchors::Horizontal { anchor: h.anchor }
            }
            AnnotationPrimitive::Trendline(t) => AnnotationAnchors::Trendline { a: t.a, b: t.b },
            AnnotationPrimitive::Rectangle(r) => AnnotationAnchors::Rectangle { a: r.a, b: r.b },
            AnnotationPrimitive::Vertical(v) => AnnotationAnchors::Vertical { anchor: v.anchor },
            AnnotationPrimitive::FibRetracement(f) => {
                AnnotationAnchors::FibRetracement { a: f.a, b: f.b }
            }
            AnnotationPrimitive::Text(t) => AnnotationAnchors::Text { anchor: t.anchor },
            AnnotationPrimitive::Position(p) => AnnotationAnchors::Position {
                entry: p.entry,
                end: p.end,
                stop: p.stop,
                target: p.target,
            },
            AnnotationPrimitive::Drawing(d) => AnnotationAnchors::Drawing {
                points: d.points.clone(),
            },
        }
    }

    /// Whether these anchors address the same primitive *shape* as `primitive`
    /// (a `SetAnchors` must not change an annotation's variant). The apply arm
    /// calls this before mutating; a `false` is
    /// [`ChartCommandError::AnchorShapeMismatch`](crate::geometry::ChartCommandError).
    ///
    /// Exhaustive over the [`AnnotationAnchors`] variants (no `_`) so a new
    /// shape forces a decision.
    #[must_use]
    pub fn matches_primitive(&self, primitive: &AnnotationPrimitive) -> bool {
        match self {
            AnnotationAnchors::Horizontal { .. } => {
                matches!(primitive, AnnotationPrimitive::Horizontal(_))
            }
            AnnotationAnchors::Trendline { .. } => {
                matches!(primitive, AnnotationPrimitive::Trendline(_))
            }
            AnnotationAnchors::Rectangle { .. } => {
                matches!(primitive, AnnotationPrimitive::Rectangle(_))
            }
            AnnotationAnchors::Vertical { .. } => {
                matches!(primitive, AnnotationPrimitive::Vertical(_))
            }
            AnnotationAnchors::FibRetracement { .. } => {
                matches!(primitive, AnnotationPrimitive::FibRetracement(_))
            }
            AnnotationAnchors::Text { .. } => matches!(primitive, AnnotationPrimitive::Text(_)),
            AnnotationAnchors::Position { .. } => {
                matches!(primitive, AnnotationPrimitive::Position(_))
            }
            AnnotationAnchors::Drawing { points } => {
                matches!(primitive, AnnotationPrimitive::Drawing(d) if d.points.len() == points.len())
            }
        }
    }
}

impl Annotation {
    /// Construct a [`Annotation`] with a fresh UUID v7 identity (`visible`,
    /// not `locked`, `z_index = 0`, no `label`).
    fn new(
        primitive: AnnotationPrimitive,
        style: AnnotationStyle,
        scope: AnnotationScope,
        source: ChartObjectSource,
    ) -> Self {
        Self {
            id: ObjectId::new(),
            primitive,
            label: None,
            style,
            scope,
            visible: true,
            locked: false,
            z_index: 0,
            group: None,
            source,
        }
    }

    /// A full-width horizontal price line at `price`.
    #[must_use]
    pub fn horizontal(
        price: f64,
        style: AnnotationStyle,
        scope: AnnotationScope,
        source: ChartObjectSource,
    ) -> Self {
        Self::new(
            AnnotationPrimitive::Horizontal(HorizontalV1 {
                anchor: Anchor::PriceOnly { price },
            }),
            style,
            scope,
            source,
        )
    }

    /// A 2-anchor trendline. `a` / `b` should be [`Anchor::TimePrice`].
    #[must_use]
    pub fn trendline(
        a: Anchor,
        b: Anchor,
        extend_left: bool,
        extend_right: bool,
        style: AnnotationStyle,
        scope: AnnotationScope,
        source: ChartObjectSource,
    ) -> Self {
        Self::new(
            AnnotationPrimitive::Trendline(TrendlineV1 {
                a,
                b,
                extend_left,
                extend_right,
            }),
            style,
            scope,
            source,
        )
    }

    /// A 2-anchor rectangle. `a` / `b` should be [`Anchor::TimePrice`].
    #[must_use]
    pub fn rectangle(
        a: Anchor,
        b: Anchor,
        style: AnnotationStyle,
        scope: AnnotationScope,
        source: ChartObjectSource,
    ) -> Self {
        Self::new(
            AnnotationPrimitive::Rectangle(RectangleV1 { a, b }),
            style,
            scope,
            source,
        )
    }

    /// Construct an [`Annotation`] from an already-formed [`AnnotationPrimitive`]
    /// plus an optional `label` (the agent write path).
    ///
    /// The `horizontal` / `trendline` / `rectangle` constructors above build the
    /// primitive from loose axes (the human FSM's collected anchors) and never
    /// set a label. The agent path is the mirror case: the agent supplies a
    /// complete `primitive` (validated by the ingest gate) and an optional
    /// caption, so this takes the primitive verbatim — no destructure-then-
    /// reconstruct — and carries the `label` through. Identity is a fresh
    /// UUID v7; `visible`/`locked`/`z_index` default exactly as [`Self::new`].
    #[must_use]
    pub fn from_primitive(
        primitive: AnnotationPrimitive,
        label: Option<String>,
        style: AnnotationStyle,
        scope: AnnotationScope,
        source: ChartObjectSource,
    ) -> Self {
        Self {
            label,
            ..Self::new(primitive, style, scope, source)
        }
    }

    /// Replace this annotation's anchor coordinates with `anchors` (
    /// the [`ChartCommand::SetAnchors`](crate::command::ChartCommand) apply
    /// path). Anchors-only: a `Trendline`'s `extend_left` / `extend_right`, a
    /// `FibRetracement`'s `levels` / `extend_right`, plus
    /// style / label / scope / z-order / lock / visibility, are untouched — which
    /// is exactly why the snapshot-based undo inverse can be anchors-only and
    /// stay byte-identical (the [`Annotation`] is clockless — see the struct
    /// rustdoc — so no `modified_at` drifts under this write).
    ///
    /// The apply arm has already validated that `anchors`
    /// [`matches_primitive`](AnnotationAnchors::matches_primitive) this
    /// annotation (a mismatch is surfaced as
    /// [`ChartCommandError::AnchorShapeMismatch`](crate::geometry::ChartCommandError)
    /// before this runs). A mismatch reaching here is therefore a caller bug:
    /// `debug_assert!` loud in dev, no-op in release (the anchors are simply not
    /// written, leaving the annotation unchanged).
    pub fn set_anchors(&mut self, anchors: &AnnotationAnchors) {
        match (&mut self.primitive, anchors) {
            (AnnotationPrimitive::Horizontal(h), AnnotationAnchors::Horizontal { anchor }) => {
                h.anchor = *anchor;
            }
            (AnnotationPrimitive::Trendline(t), AnnotationAnchors::Trendline { a, b }) => {
                t.a = *a;
                t.b = *b;
            }
            (AnnotationPrimitive::Rectangle(r), AnnotationAnchors::Rectangle { a, b }) => {
                r.a = *a;
                r.b = *b;
            }
            (AnnotationPrimitive::Vertical(v), AnnotationAnchors::Vertical { anchor }) => {
                v.anchor = *anchor;
            }
            (
                AnnotationPrimitive::FibRetracement(f),
                AnnotationAnchors::FibRetracement { a, b },
            ) => {
                f.a = *a;
                f.b = *b;
            }
            (AnnotationPrimitive::Text(t), AnnotationAnchors::Text { anchor }) => {
                t.anchor = *anchor;
            }
            (
                AnnotationPrimitive::Position(p),
                AnnotationAnchors::Position {
                    entry,
                    end,
                    stop,
                    target,
                },
            ) => {
                p.entry = *entry;
                p.end = *end;
                p.stop = *stop;
                p.target = *target;
            }
            (AnnotationPrimitive::Drawing(d), AnnotationAnchors::Drawing { points }) => {
                d.points.clone_from(points);
            }
            (_, mismatched) => debug_assert!(
                false,
                "set_anchors shape mismatch (apply arm must validate matches_primitive first): \
                 primitive={} anchors={mismatched:?}",
                self.kind(),
            ),
        }
    }

    /// The primitive kind as a stable string for structured records / the
    /// scene-dump and the agent read model
    /// ([`AnnotationStore`](crate::store::AnnotationStore)).
    ///
    /// Exhaustive — NO `_` wildcard: a future [`AnnotationPrimitive`] variant
    /// must force a decision here at compile time rather than silently fall
    /// through to a wrong or missing kind string.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match &self.primitive {
            AnnotationPrimitive::Horizontal(_) => "horizontal",
            AnnotationPrimitive::Trendline(_) => "trendline",
            AnnotationPrimitive::Rectangle(_) => "rectangle",
            AnnotationPrimitive::Vertical(_) => "vertical",
            AnnotationPrimitive::FibRetracement(_) => "fib_retracement",
            AnnotationPrimitive::Text(_) => "text",
            AnnotationPrimitive::Position(_) => "position",
            AnnotationPrimitive::Drawing(d) => d.tool.name(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annotation::test_support::{test_scope, test_source, test_style, tp};

    #[test]
    fn annotation_primitive_serde_kind_content_roundtrip() {
        let prims = [
            AnnotationPrimitive::Horizontal(HorizontalV1 {
                anchor: Anchor::PriceOnly { price: 100.0 },
            }),
            AnnotationPrimitive::Trendline(TrendlineV1 {
                a: tp(0.0, 10.0),
                b: tp(60.0, 20.0),
                extend_left: false,
                extend_right: true,
            }),
            AnnotationPrimitive::Rectangle(RectangleV1 {
                a: tp(0.0, 10.0),
                b: tp(60.0, 20.0),
            }),
            AnnotationPrimitive::Vertical(VerticalV1 {
                anchor: Anchor::TimeOnly { time: 60.0 },
            }),
            AnnotationPrimitive::FibRetracement(FibRetracementV1 {
                a: tp(0.0, 10.0),
                b: tp(60.0, 20.0),
                levels: vec![0.0, 0.382, 0.618, 1.0],
                extend_right: true,
            }),
            AnnotationPrimitive::Text(TextV1 {
                anchor: tp(30.0, 15.0),
            }),
            AnnotationPrimitive::Position(PositionV1 {
                side: PositionSide::Short,
                entry: tp(0.0, 15.0),
                end: Anchor::TimeOnly { time: 60.0 },
                stop: 16.0,
                target: 13.0,
            }),
        ];
        for p in prims {
            let j = serde_json::to_string(&p).unwrap();
            assert!(j.contains("\"kind\":"), "expected internal `kind` tag: {j}");
            assert!(
                j.contains("\"payload\":"),
                "expected `payload` content field: {j}"
            );
            assert_eq!(serde_json::from_str::<AnnotationPrimitive>(&j).unwrap(), p);
        }
    }

    #[test]
    fn annotation_primitive_tags_are_snake_case() {
        // This type is on the agent wire, so its discriminant
        // must be snake_case (`horizontal` — not PascalCase `Horizontal`).
        // Regression guard so a future refactor can't re-introduce mixed casing.
        let j = serde_json::to_string(&AnnotationPrimitive::Horizontal(HorizontalV1 {
            anchor: Anchor::PriceOnly { price: 1.0 },
        }))
        .unwrap();
        assert!(j.contains("\"kind\":\"horizontal\""), "json: {j}");
        assert!(!j.contains("Horizontal"), "no PascalCase on the wire: {j}");
    }

    #[test]
    fn annotation_full_serde_roundtrip() {
        let ann = Annotation::trendline(
            tp(0.0, 10.0),
            tp(60.0, 20.0),
            true,
            false,
            test_style(),
            test_scope(),
            test_source(),
        );
        let j = serde_json::to_string(&ann).unwrap();
        assert_eq!(serde_json::from_str::<Annotation>(&j).unwrap(), ann);
    }

    // ── AnnotationAnchors (the SetAnchors payload) ──────────────────────

    #[test]
    fn annotation_anchors_serde_kind_content_roundtrip() {
        let anchors = [
            AnnotationAnchors::Horizontal {
                anchor: Anchor::PriceOnly { price: 100.0 },
            },
            AnnotationAnchors::Trendline {
                a: tp(0.0, 10.0),
                b: tp(60.0, 20.0),
            },
            AnnotationAnchors::Rectangle {
                a: tp(0.0, 10.0),
                b: tp(60.0, 20.0),
            },
            AnnotationAnchors::Position {
                entry: tp(0.0, 15.0),
                end: Anchor::TimeOnly { time: 60.0 },
                stop: 14.0,
                target: 17.0,
            },
        ];
        for a in anchors {
            let j = serde_json::to_string(&a).unwrap();
            assert!(j.contains("\"kind\":"), "expected internal `kind` tag: {j}");
            assert!(
                j.contains("\"payload\":"),
                "expected `payload` content field: {j}"
            );
            assert!(
                !j.contains("Horizontal") && !j.contains("Trendline"),
                "snake_case wire: {j}"
            );
            assert_eq!(serde_json::from_str::<AnnotationAnchors>(&j).unwrap(), a);
        }
    }

    #[test]
    fn annotation_anchors_of_extracts_verbatim() {
        let h = AnnotationPrimitive::Horizontal(HorizontalV1 {
            anchor: Anchor::PriceOnly { price: 42.0 },
        });
        assert_eq!(
            AnnotationAnchors::of(&h),
            AnnotationAnchors::Horizontal {
                anchor: Anchor::PriceOnly { price: 42.0 }
            }
        );

        // `of` reads the anchors regardless of the trendline's extend flags —
        // those are not part of the anchor set.
        let t = AnnotationPrimitive::Trendline(TrendlineV1 {
            a: tp(1.0, 2.0),
            b: tp(3.0, 4.0),
            extend_left: true,
            extend_right: true,
        });
        assert_eq!(
            AnnotationAnchors::of(&t),
            AnnotationAnchors::Trendline {
                a: tp(1.0, 2.0),
                b: tp(3.0, 4.0)
            }
        );

        let r = AnnotationPrimitive::Rectangle(RectangleV1 {
            a: tp(5.0, 6.0),
            b: tp(7.0, 8.0),
        });
        assert_eq!(
            AnnotationAnchors::of(&r),
            AnnotationAnchors::Rectangle {
                a: tp(5.0, 6.0),
                b: tp(7.0, 8.0)
            }
        );
    }

    #[test]
    fn annotation_anchors_matches_primitive_is_shape_exact() {
        let horiz = AnnotationPrimitive::Horizontal(HorizontalV1 {
            anchor: Anchor::PriceOnly { price: 1.0 },
        });
        let trend = AnnotationPrimitive::Trendline(TrendlineV1 {
            a: tp(0.0, 0.0),
            b: tp(1.0, 1.0),
            extend_left: false,
            extend_right: false,
        });
        let rect = AnnotationPrimitive::Rectangle(RectangleV1 {
            a: tp(0.0, 0.0),
            b: tp(1.0, 1.0),
        });

        let h_anchors = AnnotationAnchors::Horizontal {
            anchor: Anchor::PriceOnly { price: 2.0 },
        };
        let t_anchors = AnnotationAnchors::Trendline {
            a: tp(2.0, 2.0),
            b: tp(3.0, 3.0),
        };
        let r_anchors = AnnotationAnchors::Rectangle {
            a: tp(2.0, 2.0),
            b: tp(3.0, 3.0),
        };

        assert!(h_anchors.matches_primitive(&horiz));
        assert!(t_anchors.matches_primitive(&trend));
        assert!(r_anchors.matches_primitive(&rect));

        // Cross-shape pairings are all rejected.
        assert!(!h_anchors.matches_primitive(&trend));
        assert!(!t_anchors.matches_primitive(&rect));
        assert!(!r_anchors.matches_primitive(&horiz));
    }

    #[test]
    fn set_anchors_replaces_coords_and_leaves_extend_flags() {
        // Trendline: anchors replaced, extend flags untouched.
        let mut t = Annotation::trendline(
            tp(0.0, 10.0),
            tp(60.0, 20.0),
            true,  // extend_left
            false, // extend_right
            test_style(),
            test_scope(),
            test_source(),
        );
        t.set_anchors(&AnnotationAnchors::Trendline {
            a: tp(5.0, 50.0),
            b: tp(99.0, 88.0),
        });
        match &t.primitive {
            AnnotationPrimitive::Trendline(tv) => {
                assert_eq!(tv.a, tp(5.0, 50.0));
                assert_eq!(tv.b, tp(99.0, 88.0));
                assert!(tv.extend_left, "extend_left untouched by set_anchors");
                assert!(!tv.extend_right, "extend_right untouched by set_anchors");
            }
            other => panic!("expected trendline, got {other:?}"),
        }

        // Horizontal: price-only anchor replaced.
        let mut h = Annotation::horizontal(10.0, test_style(), test_scope(), test_source());
        h.set_anchors(&AnnotationAnchors::Horizontal {
            anchor: Anchor::PriceOnly { price: 77.0 },
        });
        match &h.primitive {
            AnnotationPrimitive::Horizontal(hv) => {
                assert_eq!(hv.anchor, Anchor::PriceOnly { price: 77.0 });
            }
            other => panic!("expected horizontal, got {other:?}"),
        }
    }
}
