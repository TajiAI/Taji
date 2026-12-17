//! Lines, labels, boxes and polylines: values made, edited and deleted
//! through [`Out`], and the drawings JSON they answer with the tables, cards
//! and bars panel.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::{self, Write};

use crate::Color;
use crate::declare::Caps;
use crate::out::Out;
use crate::panels::Panels;
use crate::table::Tables;
use crate::text::quote;

/// A kind's oldest are deleted down to its cap only once a new one passes
/// the cap by this many.
const SLACK: usize = 5;
/// How far a bar-index x reaches from the bar running: 500 bars ahead,
/// 10,000 back.
const AHEAD: f64 = 500.0;
const BACK: usize = 10_000;
/// Every `SWEEP` bars each drawing takes its bar-index xs' times while the
/// ring still holds them.
const SWEEP: usize = 1000;
pub(crate) const RING: usize = BACK + 1 + SWEEP;
/// What an indicator holding no drawing answers.
pub(crate) const NONE: &str = r#"{"lines":[],"labels":[],"boxes":[],"polylines":[],"tables":[]}"#;
/// The most characters a drawing's or cell's text holds.
const TEXT: usize = 40_960;

/// How a drawing's x is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XLoc {
    /// A bar index, `ctx.index as f64`: 500 bars ahead of the bar running
    /// at most, 10,000 back.
    BarIndex,
    /// A bar's time, `bar.time as f64`.
    BarTime,
}

words! {
    /// How a label's y is read.
    YLoc {
        /// At its y.
        Price = "price",
        /// Above its bar's high; y is unread.
        AboveBar = "abovebar",
        /// Below its bar's low; y is unread.
        BelowBar = "belowbar",
    }
}

words! {
    /// Which way a line or box runs on past its ends.
    Extend {
        None = "none",
        Left = "left",
        Right = "right",
        Both = "both",
    }
}

words! {
    /// A line's dash, or an arrow head at x1, x2 or both.
    LineStyle {
        Solid = "solid",
        Dashed = "dashed",
        Dotted = "dotted",
        ArrowLeft = "arrow_left",
        ArrowRight = "arrow_right",
        ArrowBoth = "arrow_both",
    }
}

words! {
    /// A box border's or polyline's dash.
    Dash {
        Solid = "solid",
        Dashed = "dashed",
        Dotted = "dotted",
    }
}

words! {
    /// Text alignment across.
    Align {
        Left = "left",
        Center = "center",
        Right = "right",
    }
}

words! {
    /// Text alignment up and down.
    VAlign {
        Top = "top",
        Center = "center",
        Bottom = "bottom",
    }
}

words! {
    /// Text size.
    Size {
        Auto = "auto",
        Tiny = "tiny",
        Small = "small",
        Normal = "normal",
        Large = "large",
        Huge = "huge",
    }
}

words! {
    /// A label's shape, Pine's `label.style_*`.
    LabelStyle {
        None = "none",
        XCross = "xcross",
        Cross = "cross",
        TriangleUp = "triangleup",
        TriangleDown = "triangledown",
        Flag = "flag",
        Circle = "circle",
        ArrowUp = "arrowup",
        ArrowDown = "arrowdown",
        LabelUp = "label_up",
        LabelDown = "label_down",
        LabelLeft = "label_left",
        LabelRight = "label_right",
        LabelLowerLeft = "label_lower_left",
        LabelLowerRight = "label_lower_right",
        LabelUpperLeft = "label_upper_left",
        LabelUpperRight = "label_upper_right",
        LabelCenter = "label_center",
        Square = "square",
        Diamond = "diamond",
        TextOutline = "text_outline",
    }
}

/// A line from (x1, y1) to (x2, y2): `out.line(Line { x1, y1, x2, y2,
/// ..Line::default() })`. A y is a price, na for none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
    pub xloc: XLoc,
    pub extend: Extend,
    pub color: Color,
    /// 1 to 4.
    pub width: u8,
    pub style: LineStyle,
}

impl Default for Line {
    fn default() -> Self {
        Line {
            x1: f64::NAN,
            y1: f64::NAN,
            x2: f64::NAN,
            y2: f64::NAN,
            xloc: XLoc::BarIndex,
            extend: Extend::None,
            color: Color::BLUE,
            width: 1,
            style: LineStyle::Solid,
        }
    }
}

/// A label at (x, y): `out.label(Label { x, y, text: "hi".into(),
/// ..Label::default() })`.
#[derive(Debug, PartialEq)]
pub struct Label {
    pub x: f64,
    pub y: f64,
    pub xloc: XLoc,
    pub yloc: YLoc,
    /// Up to 40,960 characters.
    pub text: String,
    pub color: Color,
    pub style: LabelStyle,
    pub textcolor: Color,
    pub size: Size,
    pub textalign: Align,
    pub tooltip: Option<String>,
}

taji_ta::clone_fields!(Label {
    x,
    y,
    xloc,
    yloc,
    text,
    color,
    style,
    textcolor,
    size,
    textalign,
    tooltip
});

impl Default for Label {
    fn default() -> Self {
        Label {
            x: f64::NAN,
            y: f64::NAN,
            xloc: XLoc::BarIndex,
            yloc: YLoc::Price,
            text: String::new(),
            color: Color::BLUE,
            style: LabelStyle::LabelDown,
            textcolor: Color::WHITE,
            size: Size::Normal,
            textalign: Align::Center,
            tooltip: None,
        }
    }
}

/// A box from `left` to `right`, `top` to `bottom` (Pine's `box`):
/// `out.boxed(Boxed { left, top, right, bottom, ..Boxed::default() })`.
#[derive(Debug, PartialEq)]
pub struct Boxed {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub xloc: XLoc,
    pub extend: Extend,
    pub border_color: Option<Color>,
    /// 1 to 4.
    pub border_width: u8,
    pub border_style: Dash,
    pub bg: Option<Color>,
    /// Up to 40,960 characters.
    pub text: String,
    pub text_color: Color,
    pub text_size: Size,
    pub text_halign: Align,
    pub text_valign: VAlign,
}

taji_ta::clone_fields!(Boxed {
    left,
    top,
    right,
    bottom,
    xloc,
    extend,
    border_color,
    border_width,
    border_style,
    bg,
    text,
    text_color,
    text_size,
    text_halign,
    text_valign
});

impl Default for Boxed {
    fn default() -> Self {
        Boxed {
            left: f64::NAN,
            top: f64::NAN,
            right: f64::NAN,
            bottom: f64::NAN,
            xloc: XLoc::BarIndex,
            extend: Extend::None,
            border_color: Some(Color::BLUE),
            border_width: 1,
            border_style: Dash::Solid,
            bg: Some(Color::BLUE),
            text: String::new(),
            text_color: Color::BLACK,
            text_size: Size::Auto,
            text_halign: Align::Center,
            text_valign: VAlign::Center,
        }
    }
}

/// One point of a [`Polyline`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// A line through up to 10,000 points: `out.polyline(Polyline { points,
/// ..Polyline::default() })`.
#[derive(Debug, PartialEq)]
pub struct Polyline {
    pub points: Vec<Point>,
    pub xloc: XLoc,
    pub curved: bool,
    /// Joins the last point to the first.
    pub closed: bool,
    pub line_color: Option<Color>,
    pub fill_color: Option<Color>,
    pub line_style: Dash,
    /// 1 to 4.
    pub line_width: u8,
}

taji_ta::clone_fields!(Polyline {
    points,
    xloc,
    curved,
    closed,
    line_color,
    fill_color,
    line_style,
    line_width
});

impl Default for Polyline {
    fn default() -> Self {
        Polyline {
            points: Vec::new(),
            xloc: XLoc::BarIndex,
            curved: false,
            closed: false,
            line_color: Some(Color::BLUE),
            fill_color: None,
            line_style: Dash::Solid,
            line_width: 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MarkKind {
    Line,
    Label,
    Boxed,
    Polyline,
}

/// A drawing made by [`Out::line`], [`Out::label`], [`Out::boxed`] or
/// [`Out::polyline`]. Keep it in a field to edit or delete the drawing later.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    kind: MarkKind,
    id: u64,
}

/// A bar index or time and the time it was last read as, held while the
/// ring holds its bar.
#[derive(Clone, Copy)]
struct At {
    x: f64,
    t: f64,
}

impl Default for At {
    fn default() -> Self {
        At {
            x: f64::NAN,
            t: f64::NAN,
        }
    }
}

impl At {
    /// Takes `x`'s time while the ring holds it; else keeps the one held.
    fn hold(&mut self, x: f64, times: &Times) -> &At {
        let t = times.of(x);
        if !t.is_nan() {
            (self.x, self.t) = (x, t);
        }
        self
    }
}

fn whole(x: f64) -> bool {
    x.is_finite() && x == crate::math::floor(x)
}

/// The bars' times a bar-index x is served as: the last [`RING`] bars' by
/// index modulo `RING`, and the first two bars', which an x before the
/// series extrapolates from. Not rolled back: a forming bar writes its own
/// index's time, which its close writes again.
pub(crate) struct Times {
    /// Reserved once at `RING`, and only for an indicator that calls
    /// `d.drawings()`: guest pages never shrink, so a ring grown by doubling
    /// would keep its freed copies resident too.
    pub(crate) ring: Option<Vec<f64>>,
    time0: f64,
    time1: f64,
    /// The index of the bar running, -1 before the first.
    bar: f64,
}

impl Times {
    pub(crate) fn new(draws: bool) -> Self {
        Times {
            ring: draws.then(|| Vec::with_capacity(RING)),
            time0: f64::NAN,
            time1: f64::NAN,
            bar: -1.0,
        }
    }

    /// Bar `index` runs at `time`; true when the drawings sweep.
    pub(crate) fn record(&mut self, index: usize, time: f64) -> bool {
        self.bar = index as f64;
        if let Some(ring) = &mut self.ring {
            let k = index % RING;
            if k < ring.len() {
                ring[k] = time;
            } else {
                ring.push(time);
            }
        }
        match index {
            0 => self.time0 = time,
            1 => self.time1 = time,
            _ => {}
        }
        index.is_multiple_of(SWEEP)
    }

    /// Bar `x`'s time while the ring holds it; na for any other x.
    fn of(&self, x: f64) -> f64 {
        if !whole(x) || x < 0.0 || x > self.bar {
            return f64::NAN;
        }
        match (x as usize, &self.ring) {
            (0, _) => self.time0,
            (1, _) => self.time1,
            (i, Some(ring)) if x > self.bar - RING as f64 => ring[i % RING],
            _ => f64::NAN,
        }
    }
}

/// An x's name in a message and its key in `off`.
#[derive(Clone, Copy)]
enum Key {
    Name(&'static str),
    Point(usize),
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Key::Name(n) => f.write_str(n),
            Key::Point(i) => write!(f, "points[{i}].x"),
        }
    }
}

/// `x` as the drawings JSON writes it: a whole number under 1e15 without a
/// point, null when not finite.
pub(crate) fn number(o: &mut String, x: f64) {
    if !x.is_finite() {
        o.push_str("null");
    } else if x.abs() < 1e15 && x == crate::math::floor(x) {
        let _ = write!(o, "{}", x as i64);
    } else {
        let _ = write!(o, "{x:?}");
    }
}

#[track_caller]
fn price(what: &str, name: impl fmt::Display, y: f64) {
    if y.is_infinite() {
        panic!("{what}: {name} {y} is not finite");
    }
}

#[track_caller]
fn width(what: &str, name: &str, w: u8) {
    if !(1..=4).contains(&w) {
        panic!("{what}: {name} {w} outside 1..4");
    }
}

#[track_caller]
pub(crate) fn long(what: &str, s: &str) {
    let n = s.chars().count();
    if n > TEXT {
        panic!("{what}: String is too long ({n}), max allowed length is {TEXT}.");
    }
}

/// One rendering of the drawings JSON: where an x lay off the series.
struct Json<'a> {
    o: String,
    off: String,
    before: bool,
    past: bool,
    times: &'a Times,
}

impl Json<'_> {
    fn num(&mut self, y: f64) {
        number(&mut self.o, y);
    }

    fn color(&mut self, c: Option<Color>) {
        match c {
            Some(c) => {
                let _ = write!(self.o, "\"{c}\"");
            }
            None => self.o.push_str("null"),
        }
    }

    /// An x as served: its time, its bars off the series under `key` in the
    /// drawing's `off`. A bar index is its bar's time (`at`'s), else the last
    /// (first) bar's time on by the last (first) spacing per bar; a time is
    /// as written.
    fn x(&mut self, x: f64, at: &At, xloc: XLoc, key: Key) {
        let times = self.times;
        let last = times.bar;
        let stamp = xloc == XLoc::BarTime;
        if last < 0.0 {
            return self.num(if stamp { x } else { f64::NAN });
        }
        let t0 = times.time0;
        let tl = times.of(last);
        let (first, end) = if last < 1.0 {
            (f64::NAN, f64::NAN)
        } else {
            (times.time1 - t0, tl - times.of(last - 1.0))
        };
        let bars = match (stamp, x) {
            (true, x) if x > tl => (x - tl) / end,
            (true, x) if x < t0 => (x - t0) / first,
            (false, x) if x > last => x - last,
            (false, x) if x < 0.0 => x,
            _ => f64::NAN,
        };
        if bars.is_finite() {
            self.off.push_str(if self.off.is_empty() {
                ",\"off\":{\""
            } else {
                ",\""
            });
            let _ = match key {
                Key::Name(n) => write!(self.off, "{n}\":"),
                Key::Point(i) => write!(self.off, "{i}\":"),
            };
            number(&mut self.off, bars);
            self.before |= bars < 0.0;
            self.past |= bars > 0.0;
        }
        self.num(match (stamp, x) {
            (true, x) => x,
            (false, x) if x > last => tl + bars * end,
            (false, x) if x < 0.0 => t0 + x * first,
            _ => at.t,
        });
    }

    /// The drawing's `off`, if any, and its closing brace.
    fn end(&mut self) {
        if !self.off.is_empty() {
            self.o.push_str(&self.off);
            self.o.push('}');
            self.off.clear();
        }
        self.o.push('}');
    }
}

/// One of the four drawing kinds.
trait Drawing: Clone {
    const KIND: MarkKind;
    /// Its `Out` methods' names, to make and to edit one.
    const MADE: &'static str;
    const EDIT: &'static str;
    fn list(d: &mut Drawings) -> &mut Vec<Held<Self>>;
    fn cap(c: Caps) -> u16;
    fn xloc(&self) -> XLoc;
    fn xs(&self) -> usize;
    fn x(&self, i: usize) -> (f64, Key);
    /// Every field but the xs.
    #[track_caller]
    fn check(&self, what: &str);
    fn json(&self, j: &mut Json<'_>, at: &[At]);
}

/// A drawing, its id, and each x's held time.
struct Held<T> {
    id: u64,
    it: T,
    at: Vec<At>,
}

impl<T: Clone> Clone for Held<T> {
    fn clone(&self) -> Self {
        Held {
            id: self.id,
            it: self.it.clone(),
            at: self.at.clone(),
        }
    }
    fn clone_from(&mut self, source: &Self) {
        self.id = source.id;
        self.it.clone_from(&source.it);
        self.at.clone_from(&source.at);
    }
}

impl<T: Drawing> Held<T> {
    fn hold(&mut self, times: &Times) {
        for i in 0..self.it.xs().min(self.at.len()) {
            self.at[i].hold(self.it.x(i).0, times);
        }
    }

    /// Each field, and each x in its `xloc`: a finite time, or a bar index
    /// whose time is held once it is a bar of the series.
    #[track_caller]
    fn check(&mut self, what: &str, times: &Times) {
        self.it.check(what);
        let n = self.it.xs();
        if self.at.len() < n {
            self.at.resize(n, At::default());
        }
        for i in 0..n {
            let (x, key) = self.it.x(i);
            match self.it.xloc() {
                XLoc::BarTime if !x.is_finite() => panic!("{what}: {key} {x} is not finite"),
                XLoc::BarTime => {}
                XLoc::BarIndex if !whole(x) => panic!("{what}: {key} {x} is not a bar index"),
                XLoc::BarIndex => {
                    if x >= 0.0 && x <= times.bar && self.at[i].hold(x, times).x != x {
                        panic!(
                            "{what}: {key} {x} is more than {BACK} bars before bar {}",
                            times.bar
                        );
                    }
                }
            }
        }
    }

    /// Each bar-index x's reach from the bar running, asked as it is made.
    #[track_caller]
    fn reach(&self, what: &str, times: &Times) {
        if self.it.xloc() == XLoc::BarTime {
            return;
        }
        let bar = times.bar;
        for i in 0..self.it.xs() {
            let (x, key) = self.it.x(i);
            if x > bar + AHEAD {
                panic!("{what}: {key} {x} is more than {AHEAD} bars past bar {bar}");
            }
            if x < bar - BACK as f64 {
                panic!("{what}: {key} {x} is more than {BACK} bars before bar {bar}");
            }
        }
    }
}

impl Drawing for Line {
    const KIND: MarkKind = MarkKind::Line;
    const MADE: &'static str = "out.line";
    const EDIT: &'static str = "out.edit_line";
    fn list(d: &mut Drawings) -> &mut Vec<Held<Self>> {
        &mut d.lines
    }
    fn cap(c: Caps) -> u16 {
        c.max_lines
    }
    fn xloc(&self) -> XLoc {
        self.xloc
    }
    fn xs(&self) -> usize {
        2
    }
    fn x(&self, i: usize) -> (f64, Key) {
        if i == 0 {
            (self.x1, Key::Name("x1"))
        } else {
            (self.x2, Key::Name("x2"))
        }
    }
    fn check(&self, what: &str) {
        price(what, "y1", self.y1);
        price(what, "y2", self.y2);
        width(what, "width", self.width);
    }
    fn json(&self, j: &mut Json<'_>, at: &[At]) {
        j.o.push_str("{\"x1\":");
        j.x(self.x1, &at[0], self.xloc, Key::Name("x1"));
        j.o.push_str(",\"y1\":");
        j.num(self.y1);
        j.o.push_str(",\"x2\":");
        j.x(self.x2, &at[1], self.xloc, Key::Name("x2"));
        j.o.push_str(",\"y2\":");
        j.num(self.y2);
        let _ = write!(
            j.o,
            ",\"color\":\"{}\",\"width\":{},\"style\":\"{}\",\"extend\":\"{}\"",
            self.color,
            self.width,
            self.style.word(),
            self.extend.word()
        );
        j.end();
    }
}

impl Drawing for Label {
    const KIND: MarkKind = MarkKind::Label;
    const MADE: &'static str = "out.label";
    const EDIT: &'static str = "out.edit_label";
    fn list(d: &mut Drawings) -> &mut Vec<Held<Self>> {
        &mut d.labels
    }
    fn cap(c: Caps) -> u16 {
        c.max_labels
    }
    fn xloc(&self) -> XLoc {
        self.xloc
    }
    fn xs(&self) -> usize {
        1
    }
    fn x(&self, _: usize) -> (f64, Key) {
        (self.x, Key::Name("x"))
    }
    fn check(&self, what: &str) {
        price(what, "y", self.y);
        long(what, &self.text);
        if let Some(tip) = &self.tooltip {
            long(what, tip);
        }
    }
    fn json(&self, j: &mut Json<'_>, at: &[At]) {
        j.o.push_str("{\"x\":");
        j.x(self.x, &at[0], self.xloc, Key::Name("x"));
        j.o.push_str(",\"y\":");
        j.num(self.y);
        j.o.push_str(",\"text\":");
        quote(&mut j.o, &self.text);
        let _ = write!(
            j.o,
            ",\"yloc\":\"{}\",\"color\":\"{}\",\"style\":\"{}\",\"textcolor\":\"{}\",\"size\":\"{}\",\"textalign\":\"{}\",\"tooltip\":",
            self.yloc.word(),
            self.color,
            self.style.word(),
            self.textcolor,
            self.size.word(),
            self.textalign.word()
        );
        match &self.tooltip {
            Some(t) => quote(&mut j.o, t),
            None => j.o.push_str("null"),
        }
        j.end();
    }
}

impl Drawing for Boxed {
    const KIND: MarkKind = MarkKind::Boxed;
    const MADE: &'static str = "out.boxed";
    const EDIT: &'static str = "out.edit_boxed";
    fn list(d: &mut Drawings) -> &mut Vec<Held<Self>> {
        &mut d.boxes
    }
    fn cap(c: Caps) -> u16 {
        c.max_boxes
    }
    fn xloc(&self) -> XLoc {
        self.xloc
    }
    fn xs(&self) -> usize {
        2
    }
    fn x(&self, i: usize) -> (f64, Key) {
        if i == 0 {
            (self.left, Key::Name("left"))
        } else {
            (self.right, Key::Name("right"))
        }
    }
    fn check(&self, what: &str) {
        price(what, "top", self.top);
        price(what, "bottom", self.bottom);
        width(what, "border_width", self.border_width);
        long(what, &self.text);
    }
    fn json(&self, j: &mut Json<'_>, at: &[At]) {
        j.o.push_str("{\"left\":");
        j.x(self.left, &at[0], self.xloc, Key::Name("left"));
        j.o.push_str(",\"top\":");
        j.num(self.top);
        j.o.push_str(",\"right\":");
        j.x(self.right, &at[1], self.xloc, Key::Name("right"));
        j.o.push_str(",\"bottom\":");
        j.num(self.bottom);
        j.o.push_str(",\"border_color\":");
        j.color(self.border_color);
        let _ = write!(
            j.o,
            ",\"border_width\":{},\"border_style\":\"{}\",\"extend\":\"{}\",\"bg\":",
            self.border_width,
            self.border_style.word(),
            self.extend.word()
        );
        j.color(self.bg);
        j.o.push_str(",\"text\":");
        quote(&mut j.o, &self.text);
        let _ = write!(
            j.o,
            ",\"text_color\":\"{}\",\"text_size\":\"{}\",\"text_halign\":\"{}\",\"text_valign\":\"{}\"",
            self.text_color,
            self.text_size.word(),
            self.text_halign.word(),
            self.text_valign.word()
        );
        j.end();
    }
}

impl Drawing for Polyline {
    const KIND: MarkKind = MarkKind::Polyline;
    const MADE: &'static str = "out.polyline";
    const EDIT: &'static str = "out.edit_polyline";
    fn list(d: &mut Drawings) -> &mut Vec<Held<Self>> {
        &mut d.polylines
    }
    fn cap(c: Caps) -> u16 {
        c.max_polylines
    }
    fn xloc(&self) -> XLoc {
        self.xloc
    }
    fn xs(&self) -> usize {
        self.points.len()
    }
    fn x(&self, i: usize) -> (f64, Key) {
        (self.points[i].x, Key::Point(i))
    }
    fn check(&self, what: &str) {
        if self.points.len() > 10_000 {
            panic!("{what}: more than 10000 points");
        }
        for (i, p) in self.points.iter().enumerate() {
            price(what, format_args!("points[{i}].y"), p.y);
        }
        width(what, "line_width", self.line_width);
    }
    fn json(&self, j: &mut Json<'_>, at: &[At]) {
        j.o.push_str("{\"points\":[");
        for (i, p) in self.points.iter().enumerate() {
            j.o.push_str(if i > 0 { ",[" } else { "[" });
            j.x(p.x, &at[i], self.xloc, Key::Point(i));
            j.o.push(',');
            j.num(p.y);
            j.o.push(']');
        }
        let _ = write!(
            j.o,
            "],\"curved\":{},\"closed\":{},\"line_color\":",
            self.curved, self.closed
        );
        j.color(self.line_color);
        j.o.push_str(",\"fill_color\":");
        j.color(self.fill_color);
        let _ = write!(
            j.o,
            ",\"line_style\":\"{}\",\"line_width\":{}",
            self.line_style.word(),
            self.line_width
        );
        j.end();
    }
}

/// An instance's drawings, tables, cards and bars panel, and the drawings
/// JSON it last answered: kept in the frame, so a restore rolls all back.
pub(crate) struct Drawings {
    next: u64,
    lines: Vec<Held<Line>>,
    labels: Vec<Held<Label>>,
    boxes: Vec<Held<Boxed>>,
    polylines: Vec<Held<Polyline>>,
    pub(crate) tables: Tables,
    pub(crate) panels: Panels,
    memo: String,
}

impl Default for Drawings {
    fn default() -> Self {
        Drawings {
            next: 0,
            lines: Vec::new(),
            labels: Vec::new(),
            boxes: Vec::new(),
            polylines: Vec::new(),
            tables: Tables::default(),
            panels: Panels::default(),
            memo: String::from(NONE),
        }
    }
}

impl Clone for Drawings {
    fn clone(&self) -> Self {
        Drawings {
            next: self.next,
            lines: self.lines.clone(),
            labels: self.labels.clone(),
            boxes: self.boxes.clone(),
            polylines: self.polylines.clone(),
            tables: self.tables.clone(),
            panels: self.panels.clone(),
            memo: self.memo.clone(),
        }
    }
    fn clone_from(&mut self, source: &Self) {
        self.next = source.next;
        self.lines.clone_from(&source.lines);
        self.labels.clone_from(&source.labels);
        self.boxes.clone_from(&source.boxes);
        self.polylines.clone_from(&source.polylines);
        self.tables.clone_from(&source.tables);
        self.panels.clone_from(&source.panels);
        self.memo.clone_from(&source.memo);
    }
}

#[track_caller]
fn render<T: Drawing>(list: &mut [Held<T>], j: &mut Json<'_>) {
    for (i, h) in list.iter_mut().enumerate() {
        h.check(T::EDIT, j.times);
        if i > 0 {
            j.o.push(',');
        }
        h.it.json(j, &h.at);
    }
}

impl Drawings {
    /// A new id for a drawing or table.
    pub(crate) fn id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// The drawings JSON last answered.
    pub(crate) fn memo(&self) -> &str {
        &self.memo
    }

    /// Each drawing's bar-index xs take their times while the ring holds them.
    pub(crate) fn sweep(&mut self, times: &Times) {
        self.lines.iter_mut().for_each(|h| h.hold(times));
        self.labels.iter_mut().for_each(|h| h.hold(times));
        self.boxes.iter_mut().for_each(|h| h.hold(times));
        self.polylines.iter_mut().for_each(|h| h.hold(times));
    }

    /// Renders the drawings JSON: kinds in the wire's order, each by
    /// creation, then the tables, cards and bars panel. True, and the memo
    /// it, when it differs from the last answered.
    pub(crate) fn render(&mut self, times: &Times) -> bool {
        let mut j = Json {
            o: String::from("{\"lines\":["),
            off: String::new(),
            before: false,
            past: false,
            times,
        };
        render(&mut self.lines, &mut j);
        j.o.push_str("],\"labels\":[");
        render(&mut self.labels, &mut j);
        j.o.push_str("],\"boxes\":[");
        render(&mut self.boxes, &mut j);
        j.o.push_str("],\"polylines\":[");
        render(&mut self.polylines, &mut j);
        j.o.push_str("],\"tables\":[");
        self.tables.json(&mut j.o);
        j.o.push(']');
        self.panels.json(&mut j.o);
        if j.before {
            j.o.push_str(",\"first\":");
            number(&mut j.o, times.time0);
        }
        if j.past {
            j.o.push_str(",\"last\":");
            number(&mut j.o, times.of(times.bar));
        }
        j.o.push('}');
        if j.o == self.memo {
            return false;
        }
        self.memo = j.o;
        true
    }
}

impl Out<'_> {
    #[track_caller]
    fn made<T: Drawing>(&mut self, it: T) -> Mark {
        if !self.decl.draws {
            panic!("{} draws only after d.drawings() in new", T::MADE);
        }
        let mut h = Held {
            id: 0,
            it,
            at: Vec::new(),
        };
        h.check(T::MADE, self.times);
        h.reach(T::MADE, self.times);
        h.id = self.draw.id();
        let id = h.id;
        let cap = usize::from(T::cap(self.caps));
        let list = T::list(self.draw);
        list.push(h);
        if list.len() > cap + SLACK {
            list.drain(..list.len() - cap);
        }
        Mark { kind: T::KIND, id }
    }

    #[track_caller]
    fn edit<T: Drawing>(&mut self, m: Mark) -> Option<&mut T> {
        if m.kind != T::KIND {
            let noun = match m.kind {
                MarkKind::Line => "line",
                MarkKind::Label => "label",
                MarkKind::Boxed => "box",
                MarkKind::Polyline => "polyline",
            };
            panic!("{}: that mark is a {noun}", T::EDIT);
        }
        let list = T::list(self.draw);
        let i = list.binary_search_by_key(&m.id, |h| h.id).ok()?;
        Some(&mut list[i].it)
    }

    /// Draws `line`, on this bar and every bar after until it is deleted or
    /// its kind passes [`Caps::max_lines`] by 5, when the oldest go down to
    /// the cap. Panics without `d.drawings()` in `new`, on a bad field, or on
    /// a bar index out of reach.
    #[track_caller]
    pub fn line(&mut self, line: Line) -> Mark {
        self.made(line)
    }

    /// Draws `label`, as [`Out::line`] draws a line ([`Caps::max_labels`]).
    #[track_caller]
    pub fn label(&mut self, label: Label) -> Mark {
        self.made(label)
    }

    /// Draws `b`, as [`Out::line`] draws a line ([`Caps::max_boxes`]).
    #[track_caller]
    pub fn boxed(&mut self, b: Boxed) -> Mark {
        self.made(b)
    }

    /// Draws `p`, as [`Out::line`] draws a line ([`Caps::max_polylines`]).
    #[track_caller]
    pub fn polyline(&mut self, p: Polyline) -> Mark {
        self.made(p)
    }

    /// The line `m` to change in place; `None` once it is deleted. Panics
    /// when `m` is not a line.
    #[track_caller]
    pub fn edit_line(&mut self, m: Mark) -> Option<&mut Line> {
        self.edit(m)
    }

    /// The label `m`, as [`Out::edit_line`].
    #[track_caller]
    pub fn edit_label(&mut self, m: Mark) -> Option<&mut Label> {
        self.edit(m)
    }

    /// The box `m`, as [`Out::edit_line`].
    #[track_caller]
    pub fn edit_boxed(&mut self, m: Mark) -> Option<&mut Boxed> {
        self.edit(m)
    }

    /// The polyline `m`, as [`Out::edit_line`].
    #[track_caller]
    pub fn edit_polyline(&mut self, m: Mark) -> Option<&mut Polyline> {
        self.edit(m)
    }

    /// Deletes the drawing `m`; nothing when it is already gone.
    pub fn delete(&mut self, m: Mark) {
        fn drop<T>(list: &mut Vec<Held<T>>, id: u64) {
            if let Ok(i) = list.binary_search_by_key(&id, |h| h.id) {
                list.remove(i);
            }
        }
        let d = &mut *self.draw;
        match m.kind {
            MarkKind::Line => drop(&mut d.lines, m.id),
            MarkKind::Label => drop(&mut d.labels, m.id),
            MarkKind::Boxed => drop(&mut d.boxes, m.id),
            MarkKind::Polyline => drop(&mut d.polylines, m.id),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::rt::tests::{caught, line_of};
    use crate::rt::{CLOSED, ENDS_CLOSED, GOES_ON, LIVE, Run};
    use crate::{Bar, Caps, Ctx, Declare, Indicator, Out, Pane, TableId};
    use alloc::string::ToString;
    use alloc::vec;
    use core::marker::PhantomData;

    /// One test indicator's `next`, run by [`Steps`].
    pub(crate) trait Script: 'static {
        const PANE: Pane = Pane::Price;
        const CAPS: Caps = Caps::DEFAULT;
        /// Whether `new` calls `d.drawings()`.
        const DRAWS: bool = true;
        fn declare(_: &mut Declare) {}
        fn next(s: &mut State, bar: &Bar, ctx: &Ctx<'_>, out: &mut Out<'_>);
    }

    /// The handles a script keeps.
    #[derive(Clone, Default)]
    pub(crate) struct State {
        pub(crate) marks: Vec<Mark>,
        pub(crate) tables: Vec<TableId>,
    }

    pub(crate) struct Steps<S>(State, PhantomData<S>);

    impl<S> Clone for Steps<S> {
        fn clone(&self) -> Self {
            Steps(self.0.clone(), PhantomData)
        }
    }

    impl<S: Script> Indicator for Steps<S> {
        const NAME: &'static str = "S";
        const PANE: Pane = S::PANE;
        const CAPS: Caps = S::CAPS;
        fn new(d: &mut Declare) -> Self {
            if S::DRAWS {
                d.drawings();
            }
            S::declare(d);
            Steps(State::default(), PhantomData)
        }
        fn next(&mut self, bar: &Bar, ctx: &Ctx<'_>, out: &mut Out<'_>) {
            S::next(&mut self.0, bar, ctx, out);
        }
    }

    pub(crate) fn run<S: Script>() -> Run<Steps<S>> {
        let mut run = Run::default();
        run.setup();
        run
    }

    /// A bar at `time`, its open `close`, high and low one either side.
    pub(crate) fn at(time: f64, close: f64, phase: i32) -> Bar {
        Bar {
            time: time as i64,
            open: close,
            high: close + 1.0,
            low: close - 1.0,
            close,
            volume: 0.0,
            date: 0.0,
            phase,
        }
    }

    /// Steps `bar` with `flags`; the drawings it answers.
    pub(crate) fn drawn<S: Script>(
        run: &mut Run<Steps<S>>,
        bar: &Bar,
        flags: i32,
    ) -> Option<String> {
        let changed = run.step(bar, flags) & 1 != 0;
        let d = run.drawings().map(ToString::to_string);
        assert_eq!(changed, d.is_some());
        d
    }

    // A line, a label and a box made on the first bar, then moved on every bar.
    struct Probe;
    impl Script for Probe {
        const CAPS: Caps = Caps {
            max_lines: 2,
            max_labels: 50,
            max_boxes: 50,
            max_polylines: 1,
        };
        fn next(s: &mut State, bar: &Bar, ctx: &Ctx<'_>, out: &mut Out<'_>) {
            let i = ctx.index as f64;
            if ctx.index == 0 {
                let mv = out.line(Line {
                    x1: i,
                    y1: bar.close,
                    x2: i + 10.0,
                    y2: bar.close,
                    extend: Extend::Right,
                    color: Color::hex(0xff9800),
                    width: 2,
                    ..Line::default()
                });
                out.label(Label {
                    x: i + 10.0,
                    y: bar.high,
                    text: "a\"b".into(),
                    style: LabelStyle::LabelLeft,
                    ..Label::default()
                });
                let bx = out.boxed(Boxed {
                    left: i,
                    top: bar.high,
                    right: i,
                    bottom: bar.low,
                    bg: None,
                    ..Boxed::default()
                });
                s.marks = vec![mv, bx];
            }
            if let Some(mv) = out.edit_line(s.marks[0]) {
                mv.y2 = bar.close;
            }
            if let Some(bx) = out.edit_boxed(s.marks[1]) {
                bx.right = i;
            }
            if ctx.index.is_multiple_of(2) {
                out.polyline(Polyline {
                    points: vec![
                        Point { x: i, y: bar.low },
                        Point {
                            x: i + 1.0,
                            y: bar.high,
                        },
                    ],
                    ..Polyline::default()
                });
            }
        }
    }

    const PROBE3: &str = r##"{"lines":[{"x1":1000,"y1":10,"x2":1600,"y2":12,"color":"#ff9800","width":2,"style":"solid","extend":"right","off":{"x2":8}}],"labels":[{"x":1600,"y":11,"text":"a\"b","yloc":"price","color":"#2962ff","style":"label_left","textcolor":"#ffffff","size":"normal","textalign":"center","tooltip":null,"off":{"x":8}}],"boxes":[{"left":1000,"top":11,"right":1120,"bottom":9,"border_color":"#2962ff","border_width":1,"border_style":"solid","extend":"none","bg":null,"text":"","text_color":"#000000","text_size":"auto","text_halign":"center","text_valign":"center"}],"polylines":[{"points":[[1000,9],[1060,11]],"curved":false,"closed":false,"line_color":"#2962ff","fill_color":null,"line_style":"solid","line_width":1},{"points":[[1120,11],[1180,13]],"curved":false,"closed":false,"line_color":"#2962ff","fill_color":null,"line_style":"solid","line_width":1,"off":{"1":1}}],"tables":[],"last":1120}"##;
    const PROBE20: &str = r##"{"lines":[{"x1":1000,"y1":1,"x2":1600,"y2":1,"color":"#ff9800","width":2,"style":"solid","extend":"right"}],"labels":[{"x":1600,"y":2,"text":"a\"b","yloc":"price","color":"#2962ff","style":"label_left","textcolor":"#ffffff","size":"normal","textalign":"center","tooltip":null}],"boxes":[{"left":1000,"top":2,"right":2140,"bottom":0,"border_color":"#2962ff","border_width":1,"border_style":"solid","extend":"none","bg":null,"text":"","text_color":"#000000","text_size":"auto","text_halign":"center","text_valign":"center"}],"polylines":[{"points":[[1720,0],[1780,2]],"curved":false,"closed":false,"line_color":"#2962ff","fill_color":null,"line_style":"solid","line_width":1},{"points":[[1840,0],[1900,2]],"curved":false,"closed":false,"line_color":"#2962ff","fill_color":null,"line_style":"solid","line_width":1},{"points":[[1960,0],[2020,2]],"curved":false,"closed":false,"line_color":"#2962ff","fill_color":null,"line_style":"solid","line_width":1},{"points":[[2080,0],[2140,2]],"curved":false,"closed":false,"line_color":"#2962ff","fill_color":null,"line_style":"solid","line_width":1}],"tables":[]}"##;
    const OFF: &str = r##"{"lines":[{"x1":878,"y1":1.5,"x2":1449,"y2":null,"color":"#00ff0080","width":1,"style":"arrow_both","extend":"both","off":{"x1":-2,"x2":4}}],"labels":[{"x":940,"y":2,"text":"early","yloc":"abovebar","color":"#123456","style":"diamond","textcolor":"#abcdef","size":"huge","textalign":"left","tooltip":"tip","off":{"x":-0.9836065573770492}}],"boxes":[{"left":1240,"top":3,"right":1400,"bottom":1,"border_color":null,"border_width":3,"border_style":"dotted","extend":"none","bg":"#2962ff","text":"bx","text_color":"#ffffff","text_size":"small","text_halign":"right","text_valign":"top","off":{"left":0.7846153846153846,"right":3.246153846153846}}],"polylines":[{"points":[[939,1],[1124,2.25],[1319,3]],"curved":true,"closed":true,"line_color":null,"fill_color":"#ff000033","line_style":"dashed","line_width":4,"off":{"0":-1,"2":2}}],"tables":[],"first":1000,"last":1189}"##;
    const RING: &str = r##"{"lines":[],"labels":[{"x":25001,"y":1,"text":"ahead","yloc":"price","color":"#2962ff","style":"label_down","textcolor":"#ffffff","size":"normal","textalign":"center","tooltip":null},{"x":1304,"y":1,"text":"back","yloc":"price","color":"#2962ff","style":"label_down","textcolor":"#ffffff","size":"normal","textalign":"center","tooltip":null}],"boxes":[{"left":661002,"top":2,"right":721004,"bottom":1,"border_color":"#2962ff","border_width":1,"border_style":"solid","extend":"none","bg":"#2962ff","text":"","text_color":"#000000","text_size":"auto","text_halign":"center","text_valign":"center"}],"polylines":[{"points":[[61001,1],[85000,2]],"curved":false,"closed":false,"line_color":"#2962ff","fill_color":null,"line_style":"solid","line_width":1}],"tables":[]}"##;

    #[test]
    fn bar_index_xs_are_their_bars_times_off_the_series_carried_as_off() {
        let mut r = run::<Probe>();
        drawn(&mut r, &at(1000.0, 10.0, 0), CLOSED);
        drawn(&mut r, &at(1060.0, 11.0, 0), CLOSED);
        assert_eq!(
            drawn(&mut r, &at(1120.0, 12.0, 0), CLOSED).as_deref(),
            Some(PROBE3)
        );
        assert_eq!(r.drawings(), None);
    }

    #[test]
    fn past_its_cap_by_five_a_kinds_oldest_go_down_to_the_cap() {
        let mut r = run::<Probe>();
        let mut last = None;
        for k in 0..20 {
            last = drawn(&mut r, &at(1000.0 + f64::from(k) * 60.0, 1.0, 0), CLOSED).or(last);
        }
        // max_polylines 1 holds up to 6: the seventh made trims to one, three more follow.
        assert_eq!(last.as_deref(), Some(PROBE20));
    }

    struct Off;
    impl Script for Off {
        fn next(_: &mut State, _: &Bar, ctx: &Ctx<'_>, out: &mut Out<'_>) {
            if ctx.index != 3 {
                return;
            }
            out.line(Line {
                x1: -2.0,
                y1: 1.5,
                x2: 7.0,
                y2: crate::NA,
                style: LineStyle::ArrowBoth,
                extend: Extend::Both,
                color: Color::rgba(0, 255, 0, 0x80),
                ..Line::default()
            });
            out.label(Label {
                x: 940.0,
                y: 2.0,
                xloc: XLoc::BarTime,
                yloc: YLoc::AboveBar,
                text: "early".into(),
                tooltip: Some("tip".into()),
                size: Size::Huge,
                textalign: Align::Left,
                style: LabelStyle::Diamond,
                color: Color::hex(0x123456),
                textcolor: Color::hex(0xabcdef),
            });
            out.boxed(Boxed {
                left: 1240.0,
                top: 3.0,
                right: 1400.0,
                bottom: 1.0,
                xloc: XLoc::BarTime,
                border_color: None,
                border_width: 3,
                border_style: Dash::Dotted,
                text: "bx".into(),
                text_size: Size::Small,
                text_halign: Align::Right,
                text_valign: VAlign::Top,
                text_color: Color::WHITE,
                ..Boxed::default()
            });
            out.polyline(Polyline {
                points: vec![
                    Point { x: -1.0, y: 1.0 },
                    Point { x: 2.0, y: 2.25 },
                    Point { x: 5.0, y: 3.0 },
                ],
                curved: true,
                closed: true,
                line_color: None,
                fill_color: Some(Color::rgba(255, 0, 0, 0x33)),
                line_style: Dash::Dashed,
                line_width: 4,
                ..Polyline::default()
            });
        }
    }

    #[test]
    fn every_field_and_an_x_before_the_series_or_past_it_by_index_or_time() {
        let mut r = run::<Off>();
        let mut last = None;
        for k in 0..4 {
            let t = 1000.0 + f64::from(k) * 60.0 + f64::from(k * k);
            last = drawn(&mut r, &at(t, 1.0, 0), CLOSED);
        }
        assert_eq!(last.as_deref(), Some(OFF));
    }

    // An x made ahead of its bar, one made 10,000 back and one moved then left.
    struct Ring;
    impl Script for Ring {
        fn next(s: &mut State, _: &Bar, ctx: &Ctx<'_>, out: &mut Out<'_>) {
            let i = ctx.index;
            let label = |x: f64, text: &str| Label {
                x,
                y: 1.0,
                text: text.into(),
                ..Label::default()
            };
            if i == 0 {
                out.label(label(400.0, "ahead"));
            }
            if i == 1000 {
                out.polyline(Polyline {
                    points: vec![Point { x: 1000.0, y: 1.0 }, Point { x: 1400.0, y: 2.0 }],
                    ..Polyline::default()
                });
            }
            if i == 10_005 {
                out.label(label(5.0, "back"));
            }
            if i == 11_000 {
                s.marks = vec![out.boxed(Boxed {
                    left: 11_000.0,
                    top: 2.0,
                    right: 11_000.0,
                    bottom: 1.0,
                    ..Boxed::default()
                })];
            }
            if i > 11_000
                && i <= 12_000
                && let Some(b) = out.edit_boxed(s.marks[0])
            {
                b.right = i as f64;
            }
        }
    }

    #[test]
    fn an_x_ahead_of_its_bar_one_10_000_back_and_one_moved_then_left_keep_their_bars_times() {
        let mut r = run::<Ring>();
        // Uneven spacing, so a time taken by extrapolation would differ from the bar's own.
        let time = |k: u64| (1000 + k * 60 + (k * k) % 7) as f64;
        let mut last = None;
        for k in 0..25_000 {
            last = drawn(&mut r, &at(time(k), 1.0, 0), CLOSED).or(last);
        }
        assert_eq!(last.as_deref(), Some(RING));
    }

    struct Emptied;
    impl Script for Emptied {
        fn next(s: &mut State, bar: &Bar, ctx: &Ctx<'_>, out: &mut Out<'_>) {
            if ctx.index == 0 {
                s.marks = vec![out.label(Label {
                    x: 0.0,
                    y: bar.close,
                    ..Label::default()
                })];
            }
            if ctx.index == 2 {
                out.delete(s.marks[0]);
                assert!(out.edit_label(s.marks[0]).is_none());
            }
        }
    }

    #[test]
    fn nothing_moved_answers_nothing_and_an_emptied_one_answers_none_drawn() {
        let mut r = run::<Emptied>();
        let one = drawn(&mut r, &at(1.0, 1.0, 0), CLOSED).expect("a label");
        assert!(one.contains("\"labels\":[{"), "{one}");
        assert_eq!(drawn(&mut r, &at(2.0, 1.0, 0), CLOSED), None);
        assert_eq!(
            drawn(&mut r, &at(3.0, 1.0, 0), CLOSED).as_deref(),
            Some(NONE)
        );
    }

    struct Up;
    impl Script for Up {
        fn next(_: &mut State, bar: &Bar, ctx: &Ctx<'_>, out: &mut Out<'_>) {
            if !ctx.closed && bar.close > bar.open {
                out.label(Label {
                    x: ctx.index as f64,
                    y: bar.close,
                    text: "up".into(),
                    ..Label::default()
                });
            }
        }
    }

    // The memo is the frame's, so a forming tick answers against the drawings
    // of the last commit, as wasm.rs's `kept` mirrors.
    #[test]
    fn a_forming_tick_answers_against_the_drawings_of_the_last_commit() {
        let mut r = run::<Up>();
        assert_eq!(drawn(&mut r, &at(1.0, 1.0, 0), CLOSED | LIVE), None);
        let up = Bar {
            close: 2.0,
            ..at(2.0, 1.0, 0)
        };
        let down = Bar {
            close: 0.5,
            ..at(2.0, 1.0, 0)
        };
        let d = drawn(&mut r, &up, LIVE).expect("the label");
        assert!(d.contains("\"text\":\"up\""), "{d}");
        assert_eq!(drawn(&mut r, &up, LIVE), Some(d));
        assert_eq!(drawn(&mut r, &down, LIVE), None);
        assert_eq!(drawn(&mut r, &up, CLOSED | LIVE), None);
        assert_eq!(r.drawings(), None);
    }

    struct Fifth;
    impl Script for Fifth {
        fn next(_: &mut State, bar: &Bar, ctx: &Ctx<'_>, out: &mut Out<'_>) {
            if ctx.index == 5 {
                out.label(Label {
                    x: 5.0,
                    y: bar.close,
                    ..Label::default()
                });
            }
        }
    }

    #[test]
    fn a_history_answers_its_drawings_once_it_ends_and_commits_them() {
        let mut r = run::<Fifth>();
        for (n, tail) in [(8, GOES_ON), (2, ENDS_CLOSED)] {
            let buf = r.bars(n);
            for (k, b) in buf.as_chunks_mut::<8>().0.iter_mut().enumerate() {
                b.copy_from_slice(&[k as f64, 1.0, 2.0, 0.0, 1.0, 0.0, 0.0, 0.0]);
            }
            r.history(n, tail);
            if tail == GOES_ON {
                assert_eq!(r.drawings(), None);
            }
        }
        let d = r.drawings().expect("the label").to_string();
        assert!(d.contains("\"labels\":[{\"x\":5,"), "{d}");
        assert_eq!(drawn(&mut r, &at(10.0, 1.0, 0), LIVE), None);
        assert_eq!(drawn(&mut r, &at(10.0, 1.0, 0), CLOSED), None);
    }

    struct Misuse;
    impl Script for Misuse {
        fn next(_: &mut State, bar: &Bar, _: &Ctx<'_>, out: &mut Out<'_>) {
            let l = |x1, x2, width| Line {
                x1,
                y1: 1.0,
                x2,
                y2: 1.0,
                width,
                ..Line::default()
            };
            match bar.phase {
                1 => _ = out.line(l(0.0, 1.0, 5)),       // width
                2 => _ = out.line(l(0.0, 501.0, 1)),     // past
                3 => _ = out.line(l(0.5, 1.0, 1)),       // half bar
                4 => _ = out.line(l(0.0, -10_001.0, 1)), // back
                _ => {
                    let m = out.line(l(0.0, 1.0, 1));
                    _ = out.edit_label(m); // kind
                }
            }
        }
    }

    #[test]
    fn a_bad_field_or_an_unreachable_bar_index_panics_at_the_callers_line() {
        let src = include_str!("draw.rs");
        for (phase, mark, message) in [
            (1, "// width", "out.line: width 5 outside 1..4"),
            (
                2,
                "// past",
                "out.line: x2 501 is more than 500 bars past bar 0",
            ),
            (3, "// half bar", "out.line: x1 0.5 is not a bar index"),
            (
                4,
                "// back",
                "out.line: x2 -10001 is more than 10000 bars before bar 0",
            ),
            (5, "// kind", "out.edit_label: that mark is a line"),
        ] {
            let mut r = run::<Misuse>();
            let got = caught(|| _ = r.step(&at(1.0, 1.0, phase), CLOSED));
            assert_eq!(got, (message.to_string(), line_of(src, mark)));
        }
    }

    struct Undeclared;
    impl Script for Undeclared {
        const DRAWS: bool = false;
        fn next(s: &mut State, bar: &Bar, _: &Ctx<'_>, out: &mut Out<'_>) {
            let (x, y) = (0.0, 1.0);
            let line = Line {
                x1: x,
                y1: y,
                x2: x,
                y2: y,
                ..Line::default()
            };
            let label = Label {
                x,
                y,
                ..Label::default()
            };
            let boxed = Boxed {
                left: x,
                top: y,
                right: x,
                bottom: y,
                ..Boxed::default()
            };
            let points = vec![Point { x, y }];
            let polyline = Polyline {
                points,
                ..Polyline::default()
            };
            let opts = crate::TableOpts::default();
            match bar.phase {
                1 => _ = out.line(line),         // line
                2 => _ = out.label(label),       // label
                3 => _ = out.boxed(boxed),       // box
                4 => _ = out.polyline(polyline), // polyline
                _ => s.tables = vec![out.table(crate::Position::TopRight, 1, 1, opts)],
            }
        }
    }

    #[test]
    fn a_drawing_without_d_drawings_panics_at_the_callers_line_and_a_table_needs_none() {
        let src = include_str!("draw.rs");
        for (phase, mark, made) in [
            (1, "// line", "out.line"),
            (2, "// label", "out.label"),
            (3, "// box", "out.boxed"),
            (4, "// polyline", "out.polyline"),
        ] {
            let mut r = run::<Undeclared>();
            let got = caught(|| _ = r.step(&at(1.0, 1.0, phase), CLOSED));
            let message = std::format!("{made} draws only after d.drawings() in new");
            assert_eq!(got, (message, line_of(src, mark)));
        }
        let mut r = run::<Undeclared>();
        let d = drawn(&mut r, &at(1.0, 1.0, 0), CLOSED).expect("the table");
        assert!(d.contains("\"tables\":[{"), "{d}");
    }

    struct Moved;
    impl Script for Moved {
        fn next(s: &mut State, _: &Bar, ctx: &Ctx<'_>, out: &mut Out<'_>) {
            if ctx.index == 0 {
                s.marks = vec![out.line(Line {
                    x1: 0.0,
                    y1: 1.0,
                    x2: 0.0,
                    y2: 1.0,
                    ..Line::default()
                })];
            }
            if ctx.index == 12_500
                && let Some(l) = out.edit_line(s.marks[0])
            {
                l.x1 = 100.0;
            }
        }
    }

    #[test]
    fn an_x_moved_more_than_10_000_bars_back_of_its_bar_is_refused_as_it_renders() {
        let mut r = run::<Moved>();
        for k in 0..12_500 {
            r.step(&at(1000.0 + f64::from(k) * 60.0, 1.0, 0), CLOSED);
        }
        let last = at(1000.0 + 12_500.0 * 60.0, 1.0, 0);
        assert_eq!(
            caught(|| _ = r.step(&last, CLOSED)).0,
            "out.edit_line: x1 100 is more than 10000 bars before bar 12500"
        );
    }
}
