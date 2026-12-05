//! The plain output types the kernel reads: colours resolved to `0xAARRGGBB`.

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Point {
    pub time: i64,
    pub value: f64,
    /// `false` marks a warm-up or undefined sample (renderer skips it).
    pub valid: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineStyle {
    Solid,
    Dashed,
    Dotted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkerShape {
    Circle,
}

/// `Sign`: up when value >= baseline. `Direction`: up when value exceeds the
/// previous valid column. `Candle`: up when the bar closes at or above its open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistogramColorRule {
    Sign,
    Direction,
    Candle,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HistogramStyle {
    pub baseline: f64,
    pub up_color: u32,
    pub down_color: u32,
    pub rule: HistogramColorRule,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OutputRenderKind {
    Line,
    Band(u32),
    Histogram(HistogramStyle),
    Marker(MarkerShape),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub color: u32,
    pub width: f32,
    pub line_style: LineStyle,
    pub render_kind: OutputRenderKind,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    pub name: String,
    pub points: Vec<Point>,
    pub style: Style,
}
