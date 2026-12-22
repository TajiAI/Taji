use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::Color;
use crate::feeds::{Anchor, DataDecl, Placed, Source};
use crate::text::{quote, strings};

/// Where the indicator draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    /// Over the candles, on the price scale.
    Price,
    /// In a pane of its own below the chart, on its own scale.
    Own,
}

/// Each drawing kind's cap: past it, the oldest of that kind goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caps {
    /// 1 to 500.
    pub max_lines: u16,
    /// 1 to 500.
    pub max_labels: u16,
    /// 1 to 500.
    pub max_boxes: u16,
    /// 1 to 100.
    pub max_polylines: u16,
}

impl Caps {
    /// 50 of each.
    pub const DEFAULT: Caps = Caps {
        max_lines: 50,
        max_labels: 50,
        max_boxes: 50,
        max_polylines: 50,
    };
}

/// How a plot draws its per-bar values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A line joining the values (it bridges an na).
    Line,
    /// A line with a gap wherever a value is na.
    LineBreaks,
    /// A step line.
    Step,
    /// A step line with a gap wherever a value is na.
    StepBreaks,
    /// A step line with a diamond at each value.
    StepDiamonds,
    /// Thin bars from zero.
    Histogram,
    /// A cross per value.
    Cross,
    /// A line with the area under it filled.
    Area,
    /// An area with a gap wherever a value is na.
    AreaBreaks,
    /// Wide bars from zero (MACD's histogram).
    Columns,
    /// A dot per value.
    Circles,
    /// An arrow whose sign points it (up positive) and whose size scales it.
    Arrow,
    /// Colours the pane's background on each bar whose value is a number.
    Bgcolor,
    /// Colours the bar itself on the price pane where its value is a number.
    Barcolor,
    /// A shape on each bar whose value is not na, above or below the bar.
    Marker(Shape, At),
    /// One character placed by the value: above or below its bar, or on it.
    Char(char, Glyph),
}

/// A marker's shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    TriangleUp,
    TriangleDown,
    Circle,
}

/// Where a marker sits relative to its bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    Above,
    Below,
}

/// Where a `Char` plot's character sits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    Above,
    Below,
    /// Centred on the value.
    Value,
}

/// A four-column plot drawn as one series.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ohlc {
    Candle,
    Bar,
}

words! {
    /// What a plot's or a card value's numbers count; the window formats them so.
    Unit {
        Price = "price",
        Usd = "usd",
        Shares = "shares",
        Contracts = "contracts",
        Ratio = "ratio",
        Percent = "percent",
        Count = "count",
    }
}

/// A declared plot (or levels): [`Declare::plot`], [`Declare::levels`].
/// Keep it in a field and pass it to [`crate::Out::set`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Plot(pub(crate) u8);

/// A declared candle or bar: [`Declare::ohlc`]. Write it with [`crate::Out::ohlc`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OhlcPlot(pub(crate) u8);

/// A declared fill: [`Declare::fill`], [`Declare::fill_to`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Fill(pub(crate) u8);

pub(crate) mod sealed {
    #[derive(Clone, Copy)]
    pub enum Target {
        Plot(usize),
        Fill(usize),
    }
    pub trait Sealed: Copy {
        fn target(self) -> Target;
    }
}
use sealed::{Sealed, Target};

/// What takes a colour: a [`Plot`], an [`OhlcPlot`] or a [`Fill`].
pub trait Painted: Sealed {}
/// What takes a width and a unit: a [`Plot`] or an [`OhlcPlot`].
pub trait Styled: Sealed {}

impl Sealed for Plot {
    fn target(self) -> Target {
        Target::Plot(self.0.into())
    }
}
impl Sealed for OhlcPlot {
    fn target(self) -> Target {
        Target::Plot(self.0.into())
    }
}
impl Sealed for Fill {
    fn target(self) -> Target {
        Target::Fill(self.0.into())
    }
}
impl Painted for Plot {}
impl Painted for OhlcPlot {}
impl Painted for Fill {}
impl Styled for Plot {}
impl Styled for OhlcPlot {}

#[derive(Clone, Debug)]
pub(crate) enum Bound {
    Num(f64),
    Str(String),
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Look {
    title: Option<String>,
    color: Option<Color>,
    pub(crate) colors: Vec<Color>,
    pub(crate) computed: bool,
    width: Option<u8>,
    unit: Option<Unit>,
}

#[derive(Clone, Debug)]
pub(crate) enum PlotKind {
    Series(Kind),
    Ohlc(Ohlc),
    Levels(Vec<f64>),
}

#[derive(Clone, Debug)]
pub(crate) struct PlotDecl {
    pub(crate) name: String,
    pub(crate) kind: PlotKind,
    pub(crate) look: Look,
    /// Its first value column in the bar's outputs and its colour column, -1 none.
    pub(crate) slot: i32,
    pub(crate) colour: i32,
}

#[derive(Clone, Debug)]
enum Edge {
    Plot(usize),
    Value(f64),
}

#[derive(Clone, Debug)]
pub(crate) struct FillDecl {
    pub(crate) name: String,
    a: usize,
    b: Edge,
    pub(crate) look: Look,
    alpha: Option<f64>,
    pub(crate) colour: i32,
}

#[derive(Clone, Debug)]
enum InputKind {
    Int {
        default: i64,
        min: Option<i64>,
        max: Option<i64>,
        length: bool,
    },
    Float {
        default: f64,
        min: Option<f64>,
        max: Option<f64>,
    },
    Bool(bool),
    Choice(&'static str, &'static [&'static str]),
    Text(String),
    Color(Color),
    Session(String),
    Interval(String),
    Symbol(String),
    Time(Option<i64>),
    Price(Option<f64>),
    Source(String),
    Anchor {
        default: String,
        at: Option<String>,
    },
}

#[derive(Clone, Debug, Default)]
struct Dialog {
    title: Option<String>,
    group: Option<String>,
    inline: Option<String>,
    tooltip: Option<String>,
    active: Option<String>,
    confirm: bool,
}

/// An input's value as declared and bound, for a word, interval or symbol
/// that names it.
#[derive(Clone, Debug)]
pub(crate) enum Held {
    /// A number or a bool, as JSON.
    Json(String),
    Text(String),
    /// A fed input, or a time or price.
    Nothing,
}

#[derive(Clone, Debug)]
pub(crate) struct InputDecl {
    pub(crate) name: String,
    kind: InputKind,
    dialog: Dialog,
    held: Held,
    /// A fed input's first column in the feed row, -1 until the host places it.
    pub(crate) feed: i32,
}

impl InputDecl {
    pub(crate) fn fed(&self) -> bool {
        matches!(self.kind, InputKind::Source(_) | InputKind::Anchor { .. })
    }
}

/// What the indicator declares, filled in by [`crate::Indicator::new`].
///
/// Inputs return their value: the one the user or caller bound, else the
/// default; a fed input ([`Declare::source`], [`Declare::anchor`]) returns a
/// handle `next` reads it by. Plots, levels, fills and `data` entries return
/// a handle. Names are `[a-z_][a-z0-9_]*`, at most 64 characters, unique
/// across inputs, plots, fills and `data` entries. A bad declaration panics
/// at your line.
pub struct Declare {
    binds: Vec<(String, Bound)>,
    /// The product columns and event fields the host placed.
    pub(crate) columns: Vec<Placed>,
    pub(crate) inputs: Vec<InputDecl>,
    pub(crate) plots: Vec<PlotDecl>,
    pub(crate) fills: Vec<FillDecl>,
    pub(crate) data: Vec<DataDecl>,
    /// [`Declare::drawings`] was called.
    pub(crate) draws: bool,
}

const MAX_INPUTS: usize = 32;
const MAX_PLOTS: usize = 64;
const MAX_FILLS: usize = 16;
/// 9999-12-31T23:59:59Z, in UTC seconds.
const LAST_SECOND: u64 = 253_402_300_799;
const RESERVED: [&str; 5] = ["calc", "calc_closes", "offset", "origin", "style"];

#[track_caller]
fn chars(what: &str, s: &str, most: usize) -> String {
    if !(1..=most).contains(&s.chars().count()) {
        panic!("{what} `{s}`: use 1 to {most} characters");
    }
    s.to_string()
}

impl Declare {
    pub(crate) fn new(binds: Vec<(String, Bound)>, columns: Vec<Placed>) -> Self {
        Declare {
            binds,
            columns,
            inputs: Vec::new(),
            plots: Vec::new(),
            fills: Vec::new(),
            data: Vec::new(),
            draws: false,
        }
    }

    /// The binds and columns back, once every bind has named a declared
    /// input and every column a declared `data` entry.
    pub(crate) fn take_host(&mut self) -> (Vec<(String, Bound)>, Vec<Placed>) {
        if let Some((n, _)) = self
            .binds
            .iter()
            .find(|(n, _)| !self.inputs.iter().any(|i| i.name == *n))
        {
            panic!("unknown input {n}");
        }
        if let Some(p) =
            (self.columns.iter()).find(|p| !self.data.iter().any(|e| e.name == p.entry))
        {
            panic!("unknown data {}", p.entry);
        }
        (
            core::mem::take(&mut self.binds),
            core::mem::take(&mut self.columns),
        )
    }

    #[track_caller]
    pub(crate) fn check_name(&self, name: &str, what: &str) {
        let mut cs = name.chars();
        let ok = name.len() <= 64
            && cs
                .next()
                .is_some_and(|c| c.is_ascii_lowercase() || c == '_')
            && cs.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
        if !ok {
            panic!("{what} name `{name}`: use [a-z_][a-z0-9_]*, at most 64 characters");
        }
        let taken = self.inputs.iter().any(|i| i.name == name)
            || self.plots.iter().any(|p| p.name == name)
            || self.fills.iter().any(|f| f.name == name)
            || self.data.iter().any(|e| e.name == name);
        if taken {
            panic!(
                "{what} name `{name}` is already declared: inputs, plots, fills and data share one namespace"
            );
        }
        if what == "input" && RESERVED.contains(&name) {
            panic!("input name `{name}` is reserved");
        }
        if (what == "plot" || what == "fill") && name == "colors" {
            panic!("{what} name `colors` is reserved");
        }
    }

    /// Declares input `name`, which holds `held`; its index.
    #[track_caller]
    fn input(&mut self, name: &str, kind: InputKind, held: Held) -> u8 {
        self.check_name(name, "input");
        if self.inputs.len() == MAX_INPUTS {
            panic!("at most {MAX_INPUTS} inputs");
        }
        self.inputs.push(InputDecl {
            name: name.to_string(),
            kind,
            dialog: Dialog::default(),
            held,
            feed: -1,
        });
        (self.inputs.len() - 1) as u8
    }

    /// Input `name`'s value as declared and bound; `None` for no input.
    pub(crate) fn held(&self, name: &str) -> Option<&Held> {
        self.inputs.iter().find(|i| i.name == name).map(|i| &i.held)
    }

    /// A string input of kind `kind`: its value, bound or `default`.
    #[track_caller]
    fn text_input(&mut self, name: &str, default: &str, kind: InputKind) -> String {
        let v = self.bound_str(name).unwrap_or(default).to_string();
        self.input(name, kind, Held::Text(v.clone()));
        v
    }

    fn bound(&self, name: &str) -> Option<&Bound> {
        self.binds.iter().find(|(n, _)| n == name).map(|(_, b)| b)
    }

    #[track_caller]
    fn bound_num(&self, name: &str) -> Option<f64> {
        match self.bound(name)? {
            Bound::Num(v) => Some(*v),
            Bound::Str(_) => panic!("input {name}: not a number"),
        }
    }

    #[track_caller]
    fn bound_str(&self, name: &str) -> Option<&str> {
        match self.bound(name)? {
            Bound::Str(s) => Some(s),
            Bound::Num(_) => panic!("input {name}: not a string"),
        }
    }

    /// A whole-number input.
    #[track_caller]
    pub fn int(&mut self, name: &str, default: i64) -> i64 {
        let v = self.bound_num(name).map_or(default, |v| v as i64);
        self.input(
            name,
            InputKind::Int {
                default,
                min: None,
                max: None,
                length: false,
            },
            Held::Json(v.to_string()),
        );
        v
    }

    /// A length input: a whole number of bars, at least 1 unless [`Declare::min`]
    /// lowers it to 0. Pass it straight to a `ta` primitive's `new`.
    #[track_caller]
    pub fn length(&mut self, name: &str, default: usize) -> usize {
        if default == 0 {
            panic!("length input `{name}`: the default must be at least 1");
        }
        let Ok(d) = i64::try_from(default) else {
            panic!("length input `{name}`: default {default} is too large")
        };
        let v = self.bound_num(name).map_or(default, |v| v as usize);
        self.input(
            name,
            InputKind::Int {
                default: d,
                min: Some(1),
                max: None,
                length: true,
            },
            Held::Json(v.to_string()),
        );
        v
    }

    /// A decimal input, e.g. a band multiplier.
    #[track_caller]
    pub fn float(&mut self, name: &str, default: f64) -> f64 {
        if !default.is_finite() {
            panic!("float input `{name}`: the default must be finite");
        }
        let v = self.bound_num(name).unwrap_or(default);
        self.input(
            name,
            InputKind::Float {
                default,
                min: None,
                max: None,
            },
            Held::Json(num(v)),
        );
        v
    }

    /// An on/off input.
    #[track_caller]
    pub fn bool(&mut self, name: &str, default: bool) -> bool {
        let v = self.bound_num(name).map_or(default, |v| v != 0.0);
        self.input(name, InputKind::Bool(default), Held::Json(v.to_string()));
        v
    }

    /// One of `options`, offered as a list.
    #[track_caller]
    pub fn choice(
        &mut self,
        name: &str,
        default: &'static str,
        options: &'static [&'static str],
    ) -> &'static str {
        if !options.contains(&default) {
            panic!("choice input `{name}`: the default `{default}` is not one of its options");
        }
        let v = match self.bound_str(name) {
            None => default,
            Some(v) => match options.iter().find(|o| **o == v) {
                Some(o) => o,
                None => panic!("input {name}: `{v}` is not one of its options"),
            },
        };
        let held = Held::Text(v.to_string());
        self.input(name, InputKind::Choice(default, options), held);
        v
    }

    /// Free text.
    #[track_caller]
    pub fn text(&mut self, name: &str, default: &str) -> String {
        self.text_input(name, default, InputKind::Text(default.to_string()))
    }

    /// A colour the user picks.
    #[track_caller]
    pub fn color_input(&mut self, name: &str, default: Color) -> Color {
        let v = match self.bound_str(name) {
            None => default,
            Some(v) => match Color::parse(v) {
                Some(c) => c,
                None => panic!("input {name}: `{v}` is not #rrggbb or #rrggbbaa"),
            },
        };
        self.input(name, InputKind::Color(default), Held::Text(v.to_string()));
        v
    }

    /// A trading session, `HHMM-HHMM`.
    #[track_caller]
    pub fn session(&mut self, name: &str, default: &str) -> String {
        self.text_input(name, default, InputKind::Session(default.to_string()))
    }

    /// An interval word: `1h`, `D`, `15m`.
    #[track_caller]
    pub fn interval(&mut self, name: &str, default: &str) -> String {
        self.text_input(name, default, InputKind::Interval(default.to_string()))
    }

    /// A symbol, as the data layer reads it.
    #[track_caller]
    pub fn symbol(&mut self, name: &str, default: &str) -> String {
        self.text_input(name, default, InputKind::Symbol(default.to_string()))
    }

    /// A time, UTC seconds as [`crate::Bar::time`] is; `None` while unset. With
    /// no default it needs [`Declare::confirm`], so the window asks for it on
    /// the chart. A binding's params hold it in UTC milliseconds.
    #[track_caller]
    pub fn time(&mut self, name: &str, default: Option<i64>) -> Option<i64> {
        // Refused, since a default in milliseconds would be a time no bar reaches.
        if let Some(d) = default.filter(|d| d.unsigned_abs() > LAST_SECOND) {
            panic!("time input `{name}`: the default {d} is not UTC seconds");
        }
        let v = (self.bound_num(name))
            .map(|ms| (ms as i64).div_euclid(1000))
            .or(default);
        self.input(
            name,
            InputKind::Time(default.map(|d| d * 1000)),
            Held::Nothing,
        );
        v
    }

    /// A price; `None` while unset. With no default it needs
    /// [`Declare::confirm`], so the window asks for it on the chart.
    #[track_caller]
    pub fn price(&mut self, name: &str, default: Option<f64>) -> Option<f64> {
        if default.is_some_and(|d| !d.is_finite()) {
            panic!("price input `{name}`: the default must be finite");
        }
        let v = self.bound_num(name).or(default);
        self.input(name, InputKind::Price(default), Held::Nothing);
        v
    }

    /// A number per bar the user picks: a field word (`close`, `hl2`, …) by
    /// default, or another indicator's plot. Read it with [`crate::Ctx::source`].
    #[track_caller]
    pub fn source(&mut self, name: &str, default: &str) -> Source {
        Source(self.input(name, InputKind::Source(default.to_string()), Held::Nothing))
    }

    /// Where a period starts: a period word (`session`, `week`, …), or `time`
    /// with [`Declare::at`]. Read it with [`crate::Ctx::starts`] and
    /// [`crate::Ctx::period_start`].
    #[track_caller]
    pub fn anchor(&mut self, name: &str, default: &str) -> Anchor {
        let kind = InputKind::Anchor {
            default: default.to_string(),
            at: None,
        };
        Anchor(self.input(name, kind, Held::Nothing))
    }

    /// The anchor input declared last starts its one period at time input
    /// `time`'s instant, when the anchor is `time`.
    #[track_caller]
    pub fn at(&mut self, time: &str) -> &mut Self {
        let input = self.last("at");
        match &mut input.kind {
            InputKind::Anchor { at, .. } => *at = Some(time.to_string()),
            _ => panic!("at is for anchor inputs; `{}` is not one", input.name),
        }
        self
    }

    #[track_caller]
    fn last(&mut self, setter: &str) -> &mut InputDecl {
        match self.inputs.last_mut() {
            Some(i) => i,
            None => panic!("{setter} sets the input declared last: declare one first"),
        }
    }

    #[track_caller]
    fn bound_at(&mut self, setter: &str, v: f64, upper: bool) -> &mut Self {
        let input = self.last(setter);
        let name = &input.name;
        match &mut input.kind {
            InputKind::Int {
                min, max, length, ..
            } => {
                if !v.is_finite() || libm::trunc(v) != v || v.abs() >= 9.0e15 {
                    panic!("{setter} of int input `{name}`: {v} is not a whole number");
                }
                if *length && !upper && v < 0.0 {
                    panic!("min of length input `{name}`: {v} is below 0");
                }
                *(if upper { max } else { min }) = Some(v as i64);
            }
            InputKind::Float { min, max, .. } => {
                if !v.is_finite() {
                    panic!("{setter} of float input `{name}`: {v} is not finite");
                }
                *(if upper { max } else { min }) = Some(v);
            }
            _ => panic!("{setter} is for int, length and float inputs; `{name}` is not one"),
        }
        self
    }

    /// The smallest value the input declared last takes.
    #[track_caller]
    pub fn min(&mut self, v: impl Into<f64>) -> &mut Self {
        self.bound_at("min", v.into(), false)
    }

    /// The largest value the input declared last takes.
    #[track_caller]
    pub fn max(&mut self, v: impl Into<f64>) -> &mut Self {
        self.bound_at("max", v.into(), true)
    }

    /// The input declared last's label in the dialog, 1 to 64 characters.
    #[track_caller]
    pub fn input_title(&mut self, title: &str) -> &mut Self {
        self.last("input_title").dialog.title = Some(chars("input_title", title, 64));
        self
    }

    /// The dialog group the input declared last sits under, 1 to 64 characters.
    #[track_caller]
    pub fn group(&mut self, group: &str) -> &mut Self {
        self.last("group").dialog.group = Some(chars("group", group, 64));
        self
    }

    /// Draws the input declared last on one dialog row with the others of
    /// the same `id`, declared next to each other.
    #[track_caller]
    pub fn inline(&mut self, id: &str) -> &mut Self {
        self.last("inline").dialog.inline = Some(chars("inline", id, 64));
        self
    }

    /// The input declared last's hover text, 1 to 1,024 characters.
    #[track_caller]
    pub fn tooltip(&mut self, tooltip: &str) -> &mut Self {
        self.last("tooltip").dialog.tooltip = Some(chars("tooltip", tooltip, 1024));
        self
    }

    /// Enables the input declared last only while bool input `by` is on.
    #[track_caller]
    pub fn active(&mut self, by: &str) -> &mut Self {
        self.last("active").dialog.active = Some(by.to_string());
        self
    }

    /// The window picks the input declared last on the chart when the
    /// indicator is added: for time and price inputs.
    #[track_caller]
    pub fn confirm(&mut self) -> &mut Self {
        self.last("confirm").dialog.confirm = true;
        self
    }

    #[track_caller]
    fn push_plot(&mut self, name: &str, kind: PlotKind) -> u8 {
        self.check_name(name, "plot");
        if self.plots.len() == MAX_PLOTS {
            panic!("at most {MAX_PLOTS} plots and levels");
        }
        self.plots.push(PlotDecl {
            name: name.to_string(),
            kind,
            look: Look::default(),
            slot: -1,
            colour: -1,
        });
        (self.plots.len() - 1) as u8
    }

    /// A plot drawn as `kind`. Write it on each bar with [`crate::Out::set`].
    #[track_caller]
    pub fn plot(&mut self, name: &str, kind: Kind) -> Plot {
        Plot(self.push_plot(name, PlotKind::Series(kind)))
    }

    /// A candle or bar: four values a bar, written with [`crate::Out::ohlc`].
    #[track_caller]
    pub fn ohlc(&mut self, name: &str, kind: Ohlc) -> OhlcPlot {
        OhlcPlot(self.push_plot(name, PlotKind::Ohlc(kind)))
    }

    /// Fixed horizontal lines at `values` (an RSI's 30 and 70). They take no
    /// per-bar value and no look.
    #[track_caller]
    pub fn levels(&mut self, name: &str, values: &[f64]) -> Plot {
        if values.is_empty() || values.iter().any(|v| !v.is_finite()) {
            panic!("levels `{name}`: give one or more finite values");
        }
        Plot(self.push_plot(name, PlotKind::Levels(values.to_vec())))
    }

    #[track_caller]
    fn push_fill(&mut self, name: &str, a: Plot, b: Edge) -> Fill {
        self.check_name(name, "fill");
        if self.fills.len() == MAX_FILLS {
            panic!("at most {MAX_FILLS} fills");
        }
        for edge in [Edge::Plot(a.0.into()), b.clone()] {
            let Edge::Plot(p) = edge else { continue };
            let Some(plot) = self.plots.get(p) else {
                panic!("not a plot of this indicator")
            };
            let priced = matches!(&plot.kind, PlotKind::Series(k) if !matches!(k, Kind::Arrow | Kind::Bgcolor | Kind::Barcolor));
            if !priced {
                panic!("fill `{name}`: plot `{}` has no line to fill to", plot.name);
            }
        }
        self.fills.push(FillDecl {
            name: name.to_string(),
            a: a.0.into(),
            b,
            look: Look::default(),
            alpha: None,
            colour: -1,
        });
        Fill((self.fills.len() - 1) as u8)
    }

    /// Fills between plots `a` and `b`.
    #[track_caller]
    pub fn fill(&mut self, name: &str, a: Plot, b: Plot) -> Fill {
        self.push_fill(name, a, Edge::Plot(b.0.into()))
    }

    /// Fills between plot `a` and the value `level`: one of a levels plot's
    /// values, or a constant.
    #[track_caller]
    pub fn fill_to(&mut self, name: &str, a: Plot, level: f64) -> Fill {
        if !level.is_finite() {
            panic!("fill `{name}`: level {level} is not finite");
        }
        self.push_fill(name, a, Edge::Value(level))
    }

    #[track_caller]
    fn look(&mut self, target: Target, what: &str) -> &mut Look {
        match target {
            Target::Plot(i) => {
                let Some(p) = self.plots.get_mut(i) else {
                    panic!("not a plot of this indicator")
                };
                match p.kind {
                    PlotKind::Levels(_) => panic!("`{}` is levels, which take no {what}", p.name),
                    PlotKind::Series(Kind::Marker(..)) => {
                        panic!("`{}` is a marker, which takes no {what}", p.name)
                    }
                    _ => &mut p.look,
                }
            }
            Target::Fill(i) => match self.fills.get_mut(i) {
                Some(f) => &mut f.look,
                None => panic!("not a fill of this indicator"),
            },
        }
    }

    /// The legend's and style dialog's title, 1 to 64 characters; the
    /// default is the name.
    #[track_caller]
    pub fn title(&mut self, p: impl Painted, title: &str) {
        self.look(p.target(), "title").title = Some(chars("title", title, 64));
    }

    /// The base colour.
    #[track_caller]
    pub fn color(&mut self, p: impl Painted, color: Color) {
        let look = self.look(p.target(), "colour");
        if !look.colors.is_empty() {
            panic!("a colour with a palette: use one or the other");
        }
        look.color = Some(color);
    }

    /// A palette of 1 to 8 colours, one picked per bar with [`crate::Out::paint`].
    #[track_caller]
    pub fn palette(&mut self, p: impl Painted, colors: &[Color]) {
        let look = self.look(p.target(), "palette");
        if !(1..=8).contains(&colors.len()) {
            panic!("a palette of {} colours: give 1 to 8", colors.len());
        }
        if look.computed || look.color.is_some() {
            panic!("a palette with bar_colors or a colour: use one");
        }
        look.colors = colors.to_vec();
    }

    /// Lets [`crate::Out::color`] colour it bar by bar.
    #[track_caller]
    pub fn bar_colors(&mut self, p: impl Painted) {
        let look = self.look(p.target(), "bar colours");
        if !look.colors.is_empty() {
            panic!("bar_colors with a palette: use one or the other");
        }
        look.computed = true;
    }

    /// Lets `next` draw lines, labels, boxes and polylines ([`crate::Out::line`]
    /// and its siblings). The instance then keeps the last 11,001 bars' times
    /// (88 KB), so a bar-index x reaches 10,000 bars back.
    pub fn drawings(&mut self) {
        self.draws = true;
    }

    /// The line width, 1 to 4.
    #[track_caller]
    pub fn width(&mut self, p: impl Styled, width: u8) {
        if !(1..=4).contains(&width) {
            panic!("width {width}: use 1 to 4");
        }
        self.look(p.target(), "width").width = Some(width);
    }

    /// What its values count.
    #[track_caller]
    pub fn unit(&mut self, p: impl Styled, unit: Unit) {
        self.look(p.target(), "unit").unit = Some(unit);
    }

    /// How opaque a fill's colours are, 0 to 1 (1 by default).
    #[track_caller]
    pub fn alpha(&mut self, f: Fill, alpha: f64) {
        if !(0.0..=1.0).contains(&alpha) {
            panic!("alpha {alpha}: use 0 to 1");
        }
        match self.fills.get_mut(usize::from(f.0)) {
            Some(fill) => fill.alpha = Some(alpha),
            None => panic!("not a fill of this indicator"),
        }
    }

    /// The manifest JSON `taji_indicators::manifest::Manifest` parses.
    pub(crate) fn json(&self, name: &str, pane: Pane, caps: Caps) -> String {
        let mut o = String::from("{\"name\":");
        quote(&mut o, name);
        o.push_str(match pane {
            Pane::Own => ",\"pane\":\"own\",\"inputs\":[",
            Pane::Price => ",\"pane\":\"price\",\"inputs\":[",
        });
        for (k, i) in self.inputs.iter().enumerate() {
            if k > 0 {
                o.push(',');
            }
            entry(&mut o, &i.name);
            i.json(&mut o);
            o.push_str("}]");
        }
        o.push(']');
        if !self.data.is_empty() {
            o.push_str(",\"data\":[");
            for (k, e) in self.data.iter().enumerate() {
                if k > 0 {
                    o.push(',');
                }
                e.json(&mut o);
            }
            o.push(']');
        }
        if self.data.iter().any(|e| e.computed) {
            o.push_str(",\"computed\":true");
        }
        o.push_str(",\"plots\":[");
        for (k, p) in self.plots.iter().enumerate() {
            if k > 0 {
                o.push(',');
            }
            entry(&mut o, &p.name);
            p.json(&mut o);
            o.push_str("}]");
        }
        o.push(']');
        if !self.fills.is_empty() {
            o.push_str(",\"fills\":[");
            for (k, f) in self.fills.iter().enumerate() {
                if k > 0 {
                    o.push(',');
                }
                entry(&mut o, &f.name);
                o.push_str("\"a\":");
                quote(&mut o, &self.plots[f.a].name);
                o.push_str(",\"b\":");
                match f.b {
                    Edge::Plot(b) => quote(&mut o, &self.plots[b].name),
                    Edge::Value(v) => o.push_str(&num(v)),
                }
                f.look.json(&mut o);
                if let Some(a) = f.alpha {
                    o.push_str(&format!(",\"alpha\":{}", num(a)));
                }
                o.push_str("}]");
            }
            o.push(']');
        }
        o.push_str(&format!(
            ",\"max_lines\":{},\"max_labels\":{},\"max_boxes\":{},\"max_polylines\":{}}}",
            caps.max_lines, caps.max_labels, caps.max_boxes, caps.max_polylines
        ));
        o
    }
}

/// `["name",{` of a manifest entry.
pub(crate) fn entry(o: &mut String, name: &str) {
    o.push('[');
    quote(o, name);
    o.push_str(",{");
}

/// A finite number as JSON; every number the SDK writes is checked finite.
pub(crate) fn num(x: f64) -> String {
    format!("{x:?}")
}

pub(crate) fn opt(o: &mut String, key: &str, v: Option<&str>) {
    if let Some(v) = v {
        o.push_str(&format!(",\"{key}\":"));
        quote(o, v);
    }
}

impl InputDecl {
    fn json(&self, o: &mut String) {
        match &self.kind {
            InputKind::Int {
                default, min, max, ..
            } => {
                o.push_str(&format!("\"kind\":\"int\",\"default\":{default}"));
                for (k, v) in [("min", min), ("max", max)] {
                    if let Some(v) = v {
                        o.push_str(&format!(",\"{k}\":{v}"));
                    }
                }
            }
            InputKind::Float { default, min, max } => {
                o.push_str(&format!("\"kind\":\"float\",\"default\":{}", num(*default)));
                for (k, v) in [("min", min), ("max", max)] {
                    if let Some(v) = v {
                        o.push_str(&format!(",\"{k}\":{}", num(*v)));
                    }
                }
            }
            InputKind::Bool(d) => o.push_str(&format!("\"kind\":\"bool\",\"default\":{d}")),
            InputKind::Choice(d, options) => {
                o.push_str("\"kind\":\"choice\",\"default\":");
                quote(o, d);
                o.push_str(",\"options\":");
                strings(o, options.iter().copied());
            }
            InputKind::Text(d) => {
                o.push_str("\"kind\":\"text\",\"default\":");
                quote(o, d);
            }
            InputKind::Color(d) => o.push_str(&format!("\"kind\":\"color\",\"default\":\"{d}\"")),
            InputKind::Session(d) | InputKind::Interval(d) | InputKind::Symbol(d) => {
                let word = match self.kind {
                    InputKind::Session(_) => "session",
                    InputKind::Interval(_) => "interval",
                    _ => "symbol",
                };
                o.push_str(&format!("\"kind\":\"{word}\",\"default\":"));
                quote(o, d);
            }
            InputKind::Time(d) => {
                o.push_str("\"kind\":\"time\"");
                if let Some(d) = d {
                    o.push_str(&format!(",\"default\":{d}"));
                }
            }
            InputKind::Price(d) => {
                o.push_str("\"kind\":\"price\"");
                if let Some(d) = d {
                    o.push_str(&format!(",\"default\":{}", num(*d)));
                }
            }
            InputKind::Source(d) => {
                o.push_str("\"kind\":\"source\",\"default\":");
                quote(o, d);
            }
            InputKind::Anchor { default, at } => {
                o.push_str("\"kind\":\"anchor\",\"default\":");
                quote(o, default);
                opt(o, "at", at.as_deref());
            }
        }
        let d = &self.dialog;
        opt(o, "title", d.title.as_deref());
        opt(o, "group", d.group.as_deref());
        opt(o, "inline", d.inline.as_deref());
        opt(o, "tooltip", d.tooltip.as_deref());
        opt(o, "active", d.active.as_deref());
        if d.confirm {
            o.push_str(",\"confirm\":true");
        }
    }
}

impl Look {
    fn json(&self, o: &mut String) {
        opt(o, "title", self.title.as_deref());
        if let Some(c) = self.color {
            o.push_str(&format!(",\"color\":\"{c}\""));
        }
        if !self.colors.is_empty() {
            let colors: Vec<String> = self.colors.iter().map(ToString::to_string).collect();
            o.push_str(",\"colors\":");
            strings(o, colors.iter().map(String::as_str));
        }
        if self.computed {
            o.push_str(",\"computed\":true");
        }
        if let Some(w) = self.width {
            o.push_str(&format!(",\"width\":{w}"));
        }
        opt(o, "unit", self.unit.map(Unit::word));
    }
}

impl PlotDecl {
    /// Its value columns: four for a candle or bar, none for levels.
    pub(crate) fn columns(&self) -> usize {
        match self.kind {
            PlotKind::Levels(_) => 0,
            PlotKind::Ohlc(_) => 4,
            PlotKind::Series(_) => 1,
        }
    }

    fn json(&self, o: &mut String) {
        let word = match &self.kind {
            PlotKind::Levels(values) => {
                let vs: Vec<String> = values.iter().map(|v| num(*v)).collect();
                o.push_str(&format!(
                    "\"kind\":\"levels\",\"values\":[{}]",
                    vs.join(",")
                ));
                return;
            }
            PlotKind::Series(Kind::Marker(shape, at)) => {
                let shape = match shape {
                    Shape::TriangleUp => "triangle-up",
                    Shape::TriangleDown => "triangle-down",
                    Shape::Circle => "circle",
                };
                let at = match at {
                    At::Above => "above",
                    At::Below => "below",
                };
                o.push_str(&format!(
                    "\"kind\":\"marker\",\"shape\":\"{shape}\",\"at\":\"{at}\""
                ));
                return;
            }
            PlotKind::Series(Kind::Char(c, glyph)) => {
                o.push_str("\"kind\":\"char\",\"char\":");
                quote(o, c.encode_utf8(&mut [0; 4]));
                let at = match glyph {
                    Glyph::Above => "above",
                    Glyph::Below => "below",
                    Glyph::Value => "value",
                };
                o.push_str(&format!(",\"at\":\"{at}\""));
                self.look.json(o);
                return;
            }
            PlotKind::Ohlc(Ohlc::Candle) => "candle",
            PlotKind::Ohlc(Ohlc::Bar) => "bar",
            PlotKind::Series(Kind::Line) => "line",
            PlotKind::Series(Kind::LineBreaks) => "line_breaks",
            PlotKind::Series(Kind::Step) => "step",
            PlotKind::Series(Kind::StepBreaks) => "step_breaks",
            PlotKind::Series(Kind::StepDiamonds) => "step_diamonds",
            PlotKind::Series(Kind::Histogram) => "histogram",
            PlotKind::Series(Kind::Cross) => "cross",
            PlotKind::Series(Kind::Area) => "area",
            PlotKind::Series(Kind::AreaBreaks) => "area_breaks",
            PlotKind::Series(Kind::Columns) => "columns",
            PlotKind::Series(Kind::Circles) => "circles",
            PlotKind::Series(Kind::Arrow) => "arrow",
            PlotKind::Series(Kind::Bgcolor) => "bgcolor",
            PlotKind::Series(Kind::Barcolor) => "barcolor",
        };
        o.push_str(&format!("\"kind\":\"{word}\""));
        self.look.json(o);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rt::Run;
    use crate::rt::tests::{caught, golden, line_of};
    use crate::{Bar, Ctx, Indicator, NA, Out};
    use taji_indicators::manifest::Manifest;

    #[derive(Clone)]
    struct EveryKind;

    // every_kind.rs's declaration.
    impl Indicator for EveryKind {
        const NAME: &'static str = "Every kind";
        const PANE: Pane = Pane::Price;
        fn new(d: &mut Declare) -> Self {
            let up_down = [Color::hex(0x26a69a), Color::hex(0xef5350)];
            let close = d.plot("close", Kind::Line);
            d.palette(close, &up_down);
            d.plot("high_br", Kind::LineBreaks);
            let open_step = d.plot("open_step", Kind::Step);
            d.plot("low_step", Kind::StepBreaks);
            d.plot("mid_step", Kind::StepDiamonds);
            d.plot("range", Kind::Histogram);
            d.plot("high_x", Kind::Cross);
            let low_area = d.plot("low_area", Kind::Area);
            d.plot("low_area_br", Kind::AreaBreaks);
            d.plot("body", Kind::Columns);
            d.plot("mid", Kind::Circles);
            let mark = d.plot("mark", Kind::Char('▲', Glyph::Below));
            d.palette(mark, &up_down);
            let mv = d.plot("move", Kind::Arrow);
            d.palette(mv, &up_down);
            let candle = d.ohlc("candle", Ohlc::Candle);
            d.palette(candle, &up_down);
            d.ohlc("ohlc", Ohlc::Bar);
            let bg = d.plot("bg", Kind::Bgcolor);
            d.palette(
                bg,
                &[
                    Color::rgba(0x26, 0xa6, 0x9a, 0x1a),
                    Color::rgba(0xef, 0x53, 0x50, 0x1a),
                ],
            );
            let tint = d.plot("tint", Kind::Barcolor);
            d.palette(tint, &[Color::hex(0x2962ff), Color::hex(0xff9800)]);
            let spread = d.fill("spread", close, open_step);
            d.palette(spread, &up_down);
            d.alpha(spread, 0.2);
            let floor = d.fill_to("floor", low_area, 0.0);
            d.color(floor, Color::hex(0x2962ff));
            d.alpha(floor, 0.1);
            EveryKind
        }
        fn next(&mut self, _: &Bar, _: &Ctx, _: &mut Out<'_>) {}
    }

    #[test]
    fn every_kind_two_fills_and_a_candle_parse_into_the_goldens_manifest_and_pass_its_check() {
        let json = Run::<EveryKind>::default().manifest().to_string();
        let m: Manifest = serde_json::from_str(&json).expect("a Manifest");
        assert_eq!(m.check(), Ok(()));
        let want: Manifest =
            serde_json::from_value(golden("example.every_kind")["manifest"].clone())
                .expect("the golden's manifest");
        assert_eq!(m, want);
    }

    #[derive(Clone)]
    struct Every;

    // Every input kind, each dialog setter, every marker and glyph, width, unit and title.
    impl Indicator for Every {
        const NAME: &'static str = "Every \"input\"";
        const PANE: Pane = Pane::Own;
        const CAPS: Caps = Caps {
            max_lines: 10,
            max_labels: 20,
            max_boxes: 30,
            max_polylines: 40,
        };
        fn new(d: &mut Declare) -> Self {
            d.int("n", -3);
            d.min(-5)
                .max(5)
                .input_title("N")
                .group("g")
                .inline("row")
                .tooltip("t");
            d.length("len", 14);
            d.max(100).inline("row");
            d.float("k", 0.5);
            d.min(0).max(2.5);
            d.bool("on", true);
            d.choice("mode", "a", &["a", "b"]);
            d.active("on");
            d.text("label", "x\ny");
            d.color_input("c", Color::RED.with_transp(50.0));
            for (i, shape) in [Shape::TriangleUp, Shape::TriangleDown, Shape::Circle]
                .into_iter()
                .enumerate()
            {
                d.plot(
                    &std::format!("m{i}"),
                    Kind::Marker(shape, if i == 0 { At::Above } else { At::Below }),
                );
            }
            for (i, glyph) in [Glyph::Above, Glyph::Below, Glyph::Value]
                .into_iter()
                .enumerate()
            {
                let p = d.plot(&std::format!("c{i}"), Kind::Char('"', glyph));
                d.bar_colors(p);
            }
            let p = d.plot("p", Kind::Line);
            d.title(p, "P");
            d.width(p, 3);
            d.unit(p, Unit::Percent);
            d.color(p, Color::BLUE);
            let lv = d.levels("lv", &[30.0, 70.5]);
            let f = d.fill_to("f", p, 70.5);
            d.title(f, "F");
            d.bar_colors(f);
            let _ = lv;
            Every
        }
        fn next(&mut self, _: &Bar, _: &Ctx, _: &mut Out<'_>) {}
    }

    #[test]
    fn every_input_and_plot_setter_reaches_the_manifest() {
        let json = Run::<Every>::default().manifest().to_string();
        let m: Manifest = serde_json::from_str(&json).expect("a Manifest");
        assert_eq!(m.check(), Ok(()));
        let v: serde_json::Value = serde_json::from_str(&json).expect("JSON");
        let want = serde_json::json!({
            "name": "Every \"input\"", "pane": "own",
            "inputs": [
                ["n", {"kind": "int", "default": -3, "min": -5, "max": 5, "title": "N", "group": "g", "inline": "row", "tooltip": "t"}],
                ["len", {"kind": "int", "default": 14, "min": 1, "max": 100, "inline": "row"}],
                ["k", {"kind": "float", "default": 0.5, "min": 0.0, "max": 2.5}],
                ["on", {"kind": "bool", "default": true}],
                ["mode", {"kind": "choice", "default": "a", "options": ["a", "b"], "active": "on"}],
                ["label", {"kind": "text", "default": "x\ny"}],
                ["c", {"kind": "color", "default": "#f2364580"}],
            ],
            "plots": [
                ["m0", {"kind": "marker", "shape": "triangle-up", "at": "above"}],
                ["m1", {"kind": "marker", "shape": "triangle-down", "at": "below"}],
                ["m2", {"kind": "marker", "shape": "circle", "at": "below"}],
                ["c0", {"kind": "char", "char": "\"", "at": "above", "computed": true}],
                ["c1", {"kind": "char", "char": "\"", "at": "below", "computed": true}],
                ["c2", {"kind": "char", "char": "\"", "at": "value", "computed": true}],
                ["p", {"kind": "line", "title": "P", "color": "#2962ff", "width": 3, "unit": "percent"}],
                ["lv", {"kind": "levels", "values": [30.0, 70.5]}],
            ],
            "fills": [["f", {"a": "p", "b": 70.5, "title": "F", "computed": true}]],
            "max_lines": 10, "max_labels": 20, "max_boxes": 30, "max_polylines": 40,
        });
        assert_eq!(v, want);
    }

    #[derive(Clone)]
    struct Confirmed;

    impl Indicator for Confirmed {
        const NAME: &'static str = "Confirmed";
        const PANE: Pane = Pane::Own;
        fn new(d: &mut Declare) -> Self {
            d.int("n", 1);
            d.confirm();
            Confirmed
        }
        fn next(&mut self, _: &Bar, _: &Ctx, _: &mut Out<'_>) {}
    }

    #[test]
    fn confirm_reaches_the_manifest_whose_check_keeps_it_to_time_and_price_inputs() {
        let json = Run::<Confirmed>::default().manifest().to_string();
        let m: Manifest = serde_json::from_str(&json).expect("a Manifest");
        assert_eq!(
            m.check(),
            Err("input n: confirm is for time and price inputs".to_string())
        );
    }

    #[derive(Clone)]
    struct Bad;

    impl Indicator for Bad {
        const NAME: &'static str = "Bad";
        const PANE: Pane = Pane::Own;
        fn new(d: &mut Declare) -> Self {
            let p = d.plot("p", Kind::Line);
            let lv = d.levels("lv", &[1.0]);
            let arrow = d.plot("arrow", Kind::Arrow);
            let mark = d.plot("mark", Kind::Marker(Shape::Circle, At::Above));
            let f = d.fill_to("f0", p, 0.0);
            let red = Color::RED;
            match MISTAKE.with(core::cell::Cell::get) {
                0 => _ = d.plot("Bad Name", Kind::Line),  // mistake 0
                1 => _ = d.int("p", 1),                   // mistake 1
                2 => _ = d.plot("colors", Kind::Line),    // mistake 2
                3 => _ = d.int("style", 1),               // mistake 3
                4 => d.color(lv, Color::GRAY),            // mistake 4
                5 => _ = d.fill("f", p, arrow),           // mistake 5
                6 => _ = d.min(1),                        // mistake 6
                7 => d.width(p, 5),                       // mistake 7
                8 => d.palette(p, &[]),                   // mistake 8
                9 => _ = d.choice("m", "c", &["a", "b"]), // mistake 9
                10 => {
                    d.bool("b", true);
                    d.max(1); // mistake 10
                }
                11 => _ = d.length("len", 0),          // mistake 11
                12 => _ = d.length("len", usize::MAX), // mistake 12
                13 => _ = d.float("k", f64::INFINITY), // mistake 13
                14 => _ = d.levels("lv2", &[]),        // mistake 14
                15 => _ = d.levels("lv2", &[1.0, NA]), // mistake 15
                16 => _ = d.fill_to("f", p, NA),       // mistake 16
                17 => d.alpha(f, 1.5),                 // mistake 17
                18 => d.title(p, ""),                  // mistake 18
                19 => d.palette(p, &[red; 9]),         // mistake 19
                20 => d.color(mark, red),              // mistake 20
                21 => _ = d.fill("f", Plot(99), p),    // mistake 21
                22 => d.title(Plot(99), "t"),          // mistake 22
                23 => d.title(Fill(99), "t"),          // mistake 23
                24 => d.alpha(Fill(99), 0.5),          // mistake 24
                25 => {
                    d.palette(p, &[red]);
                    d.color(p, red); // mistake 25
                }
                26 => {
                    d.bar_colors(p);
                    d.palette(p, &[red]); // mistake 26
                }
                27 => {
                    d.color(p, red);
                    d.palette(p, &[red]); // mistake 27
                }
                28 => {
                    d.palette(p, &[red]);
                    d.bar_colors(p); // mistake 28
                }
                29 => {
                    d.int("n", 1);
                    d.tooltip(&"t".repeat(1025)); // mistake 29
                }
                30 => {
                    d.int("n", 1);
                    d.min(0.5); // mistake 30
                }
                31 => {
                    d.int("n", 1);
                    d.max(1.0e16); // mistake 31
                }
                32 => {
                    d.length("len", 3);
                    d.min(-1); // mistake 32
                }
                33 => {
                    d.float("k", 1.0);
                    d.max(f64::INFINITY); // mistake 33
                }
                34 => {
                    for i in 0..MAX_INPUTS {
                        d.bool(&std::format!("b{i}"), true);
                    }
                    d.bool("over", true); // mistake 34
                }
                35 => {
                    while d.plots.len() < MAX_PLOTS {
                        d.plot(&std::format!("p{}", d.plots.len()), Kind::Line);
                    }
                    d.plot("over", Kind::Line); // mistake 35
                }
                36 => _ = d.time("t", Some(1_700_000_000_000)), // mistake 36
                _ => {
                    while d.fills.len() < MAX_FILLS {
                        d.fill_to(&std::format!("f{}", d.fills.len()), p, 0.0);
                    }
                    d.fill_to("over", p, 0.0); // mistake 37
                }
            }
            Bad
        }
        fn next(&mut self, _: &Bar, _: &Ctx, _: &mut Out<'_>) {}
    }

    std::thread_local! {
        static MISTAKE: core::cell::Cell<u8> = const { core::cell::Cell::new(0) };
    }

    #[test]
    fn a_name_or_kind_error_panics_at_the_callers_line() {
        let tooltip = std::format!("tooltip `{}`: use 1 to 1024 characters", "t".repeat(1025));
        let messages = [
            "plot name `Bad Name`: use [a-z_][a-z0-9_]*, at most 64 characters",
            "input name `p` is already declared: inputs, plots, fills and data share one namespace",
            "plot name `colors` is reserved",
            "input name `style` is reserved",
            "`lv` is levels, which take no colour",
            "fill `f`: plot `arrow` has no line to fill to",
            "min sets the input declared last: declare one first",
            "width 5: use 1 to 4",
            "a palette of 0 colours: give 1 to 8",
            "choice input `m`: the default `c` is not one of its options",
            "max is for int, length and float inputs; `b` is not one",
            "length input `len`: the default must be at least 1",
            "length input `len`: default 18446744073709551615 is too large",
            "float input `k`: the default must be finite",
            "levels `lv2`: give one or more finite values",
            "levels `lv2`: give one or more finite values",
            "fill `f`: level NaN is not finite",
            "alpha 1.5: use 0 to 1",
            "title ``: use 1 to 64 characters",
            "a palette of 9 colours: give 1 to 8",
            "`mark` is a marker, which takes no colour",
            "not a plot of this indicator",
            "not a plot of this indicator",
            "not a fill of this indicator",
            "not a fill of this indicator",
            "a colour with a palette: use one or the other",
            "a palette with bar_colors or a colour: use one",
            "a palette with bar_colors or a colour: use one",
            "bar_colors with a palette: use one or the other",
            &tooltip,
            "min of int input `n`: 0.5 is not a whole number",
            "max of int input `n`: 10000000000000000 is not a whole number",
            "min of length input `len`: -1 is below 0",
            "max of float input `k`: inf is not finite",
            "at most 32 inputs",
            "at most 64 plots and levels",
            "time input `t`: the default 1700000000000 is not UTC seconds",
            "at most 16 fills",
        ];
        for (k, message) in messages.into_iter().enumerate() {
            MISTAKE.with(|m| m.set(k as u8));
            let line = line_of(include_str!("declare.rs"), &std::format!("// mistake {k}"));
            let got = caught(|| _ = Run::<Bad>::default().manifest().len());
            assert_eq!(got, (message.to_string(), line), "mistake {k}");
        }
    }
}
