//! What a script-written indicator declares: its name, pane, typed inputs,
//! `data` series and plots. The wasm lane parses the SDK's JSON into a
//! [`Manifest`]; the kernel [`check`](Manifest::check)s it and
//! [`params`](Manifest::params) resolves a caller's inputs against it.
//! [`feeds`](Manifest::feeds) is the one order of the per-bar columns the
//! kernel feeds the script.

use crate::anchor::{Event, Period};
use crate::defs::{Between, Source};
use crate::stream::Bar;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::borrow::Cow;
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub name: String,
    pub pane: ManifestPane,
    pub inputs: Vec<(String, Input)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub data: Vec<(String, Data)>,
    /// `data` is `({ inputs }) => ({ … })`: `data` holds its entries at the
    /// defaults, and a binding's are the function's over its params.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub computed: bool,
    pub plots: Vec<(String, Plot)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fills: Vec<(String, Fill)>,
    /// Each drawing kind's cap, `max_lines_count`,
    /// `max_labels_count`, `max_boxes_count` and `max_polylines_count`: a new
    /// one past it by 5 deletes the oldest of its kind down to it.
    #[serde(default = "cap")]
    pub max_lines: u16,
    #[serde(default = "cap")]
    pub max_labels: u16,
    #[serde(default = "cap")]
    pub max_boxes: u16,
    #[serde(default = "cap")]
    pub max_polylines: u16,
}

fn cap() -> u16 {
    50
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ManifestPane {
    Own,
    Price,
}

/// One input: its kind and how the dialog draws it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Input {
    #[serde(flatten)]
    pub kind: InputKind,
    #[serde(flatten)]
    pub dialog: Dialog,
}

impl From<InputKind> for Input {
    fn from(kind: InputKind) -> Self {
        Input {
            kind,
            dialog: Dialog::default(),
        }
    }
}

/// `title`, `group`, `inline`, `tooltip`, `active` (the name of a
/// bool input that enables this one) and `confirm` (a time or price input the
/// window picks on the chart when the indicator is added).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dialog {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inline: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tooltip: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub confirm: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum InputKind {
    Int {
        default: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max: Option<i64>,
    },
    Float {
        default: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max: Option<f64>,
    },
    Bool {
        default: bool,
    },
    Choice {
        default: String,
        options: Vec<String>,
    },
    /// A number per bar: a field word, or `{binding, plot}` at call time.
    Source {
        default: String,
    },
    /// A period start per bar: a [`Period`] word, or `time` with `at` naming
    /// the [`InputKind::Time`] input the one period starts at.
    Anchor {
        default: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<String>,
    },
    /// Free text.
    Text {
        default: String,
    },
    /// `#rrggbb` or `#rrggbbaa`.
    Color {
        default: String,
    },
    /// `HHMM-HHMM`.
    Session {
        default: String,
    },
    /// An interval word.
    Interval {
        default: String,
    },
    /// A symbol, as the data layer reads it.
    Symbol {
        default: String,
    },
    /// A UTC millisecond, `input.time`; none only with `confirm`.
    Time {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        default: Option<i64>,
    },
    /// A price, `input.price`; none only with `confirm`.
    Price {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        default: Option<f64>,
    },
}

/// What an anchor input restarts on under resolved params.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchoring {
    Period(Period),
    /// One period from the first bar opening at or after this UTC millisecond;
    /// `None` (its time input unset) starts none.
    Since(Option<i64>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Data {
    Bars {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        interval: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        symbol: Option<String>,
        /// The closed bars `.at(k)` reaches, 1 to 500; `None` is 1.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        depth: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        asof: Option<Asof>,
    },
    /// The chart symbol's dividends, splits or earnings reports.
    Events { event: Event },
    /// The rows of a product whose row is one instant of one item, under its
    /// query `words`, on `symbol` (by default the chart's); the kernel checks
    /// the product and its words.
    Product {
        product: String,
        #[serde(default, skip_serializing_if = "Map::is_empty")]
        words: Map<String, Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        symbol: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        asof: Option<Asof>,
    },
}

/// Which instant of the chart's bar a `data` entry's `.last` is closed by:
/// its close (`lookahead_off`), or its open (`expr[1]` with
/// `lookahead_on`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Asof {
    Close,
    Open,
}

/// One fed input or series, in feed order; a series with its depth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feed<'a> {
    Source(&'a str),
    Anchor(&'a str),
    Bars(&'a str, u16),
    Events(&'a str, Event),
    Product(&'a str),
}

impl Feed<'_> {
    /// Columns fed. Source: the value. Anchor: `starts` (1/0), `period_start`
    /// (`yyyymmdd`, NaN none). Bars: see [`bars_width`]. Events: see
    /// [`event_fields`]. Product: see [`PRODUCT_WIDTH`].
    #[must_use]
    pub fn width(&self) -> usize {
        match self {
            Feed::Source(_) => 1,
            Feed::Anchor(_) => 2,
            Feed::Bars(_, depth) => bars_width(*depth),
            Feed::Events(_, event) => event_fields(*event).len() + 2,
            Feed::Product(_) => PRODUCT_WIDTH,
        }
    }
}

/// A `data.product` entry's columns: how many rows `.rows` holds, how many
/// rows its pool holds (those, or `.last` alone where it moved with none),
/// and how many rows were knowable by the bar's cut. Its pool follows every
/// intrabar, entry by entry in feed order: each row's columns in order, a
/// number or bool one value (a bool 1/0, NaN null), a list its length (NaN
/// null) then its values.
pub const PRODUCT_WIDTH: usize = 3;

/// What a `data.events` entry's `.last` holds after its `date` (`yyyymmdd`),
/// each named as the hub's `corporate_actions` or `earnings` column it is.
/// Its columns: `date`, these, then `changed` (1/0).
#[must_use]
pub const fn event_fields(event: Event) -> &'static [&'static str] {
    match event {
        Event::Dividends => &["amount"],
        Event::Splits => &["ratio_from", "ratio_to"],
        Event::Earnings => &[
            "eps_estimate",
            "eps_actual",
            "eps_surprise",
            "eps_surprise_pct",
        ],
    }
}

/// A `data` series' columns at `depth`: `time open high low close volume` of
/// `.at(0)` (`.last`), `changed` (1/0), the six of each `.at(k)` for k in
/// 1..depth, the six of `.forming`, whether it nests (1/0), and how many
/// `.intrabars` this bar holds, NaN where the interval is not finer than the
/// one its reader computes on. A row's intrabars follow all its feed columns,
/// six each, series by series in feed order; a history's are one more column
/// after the feed columns, bar by bar.
#[must_use]
pub const fn bars_width(depth: u16) -> usize {
    15 + 6 * (depth as usize - 1)
}

/// `bar` folded into the higher bar opened at `opened`: onto `prior`
/// (`time open high low close volume`) when it continues that bar, else as its first.
#[must_use]
pub fn fold(prior: Option<&[f64]>, opened: f64, bar: &Bar) -> [f64; 6] {
    match prior {
        Some(p) => [
            opened,
            p[1],
            p[2].max(bar.high),
            p[3].min(bar.low),
            bar.close,
            p[5] + bar.volume,
        ],
        None => [opened, bar.open, bar.high, bar.low, bar.close, bar.volume],
    }
}

/// One bar's [`bars_width`] columns onto `row`: `at(k)` the k-th newest closed
/// higher bar (NaN where none), `changed`, then `forming`, `nests` and the
/// intrabar count (`None` on a series not finer).
pub fn bars_row(
    row: &mut Vec<f64>,
    depth: u16,
    at: impl Fn(usize) -> Option<[f64; 6]>,
    changed: bool,
    forming: Option<[f64; 6]>,
    nests: bool,
    intrabars: Option<usize>,
) {
    let none = [f64::NAN; 6];
    row.extend(at(0).unwrap_or(none));
    row.push(f64::from(u8::from(changed)));
    for k in 1..usize::from(depth) {
        row.extend(at(k).unwrap_or(none));
    }
    row.extend(forming.unwrap_or(none));
    row.push(f64::from(u8::from(nests)));
    row.push(intrabars.map_or(f64::NAN, |n| n as f64));
}

/// How an output plot draws. A non-empty `colors` is its palette: the plot is
/// painted, and `next` picks a slot of it per bar. `computed` paints it too,
/// `next` returning the bar's colour itself, served as RGBA.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub colors: Vec<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub computed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u8>,
    /// What its values count, one of [`UNITS`]: the window formats them so.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
}

/// A plot's `unit` words, a plugin column's and a card value's.
pub const UNITS: [&str; 7] = [
    "price",
    "usd",
    "shares",
    "contracts",
    "ratio",
    "percent",
    "count",
];

impl Look {
    /// Its rows carry a colour column: a palette slot, or RGBA when computed.
    #[must_use]
    pub fn painted(&self) -> bool {
        self.computed || !self.colors.is_empty()
    }
}

/// A plot's kind. `char`'s value places its glyph, `arrow`'s sign points it
/// (up positive) and its size scales its length; `candle` and `bar` are four
/// columns, `<name>.open` `.high` `.low` `.close`, drawn as one series;
/// `bgcolor` colours its bar's pane background and `barcolor` its bar on the
/// price where its value is a number.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Plot {
    Line(Look),
    LineBreaks(Look),
    Step(Look),
    StepBreaks(Look),
    StepDiamonds(Look),
    Histogram(Look),
    Cross(Look),
    Area(Look),
    AreaBreaks(Look),
    Columns(Look),
    Circles(Look),
    Char(Glyph),
    Arrow(Look),
    Candle(Look),
    Bar(Look),
    Bgcolor(Look),
    Barcolor(Look),
    Marker { shape: String, at: String },
    Levels { values: Vec<f64> },
}

/// A `char` plot: one character `above` or `below` its value, or centred
/// on it (`value`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Glyph {
    pub char: String,
    pub at: String,
    #[serde(flatten)]
    pub look: Look,
}

/// The parts of a `candle` or `bar`, each a column.
pub const OHLC: [&str; 4] = ["open", "high", "low", "close"];

impl Plot {
    /// The look of a styled plot; None for a marker or levels.
    #[must_use]
    pub fn look(&self) -> Option<&Look> {
        match self {
            Plot::Line(l)
            | Plot::LineBreaks(l)
            | Plot::Step(l)
            | Plot::StepBreaks(l)
            | Plot::StepDiamonds(l)
            | Plot::Histogram(l)
            | Plot::Cross(l)
            | Plot::Area(l)
            | Plot::AreaBreaks(l)
            | Plot::Columns(l)
            | Plot::Circles(l)
            | Plot::Arrow(l)
            | Plot::Candle(l)
            | Plot::Bar(l)
            | Plot::Bgcolor(l)
            | Plot::Barcolor(l) => Some(l),
            Plot::Char(g) => Some(&g.look),
            Plot::Marker { .. } | Plot::Levels { .. } => None,
        }
    }

    /// The wire's word for its kind, the manifest's `kind`.
    #[must_use]
    pub fn word(&self) -> &'static str {
        match self {
            Plot::Line(_) => "line",
            Plot::LineBreaks(_) => "line_breaks",
            Plot::Step(_) => "step",
            Plot::StepBreaks(_) => "step_breaks",
            Plot::StepDiamonds(_) => "step_diamonds",
            Plot::Histogram(_) => "histogram",
            Plot::Cross(_) => "cross",
            Plot::Area(_) => "area",
            Plot::AreaBreaks(_) => "area_breaks",
            Plot::Columns(_) => "columns",
            Plot::Circles(_) => "circles",
            Plot::Char(_) => "char",
            Plot::Arrow(_) => "arrow",
            Plot::Candle(_) => "candle",
            Plot::Bar(_) => "bar",
            Plot::Bgcolor(_) => "bgcolor",
            Plot::Barcolor(_) => "barcolor",
            Plot::Marker { .. } => "marker",
            Plot::Levels { .. } => "levels",
        }
    }

    /// The columns it computes: four for a candle or bar, none for levels.
    #[must_use]
    pub fn columns(&self) -> usize {
        match self {
            Plot::Levels { .. } => 0,
            Plot::Candle(_) | Plot::Bar(_) => 4,
            _ => 1,
        }
    }

    /// Its values are prices on its pane's scale, so a fill may reach them.
    fn priced(&self) -> bool {
        self.columns() == 1
            && !matches!(self, Plot::Arrow(_) | Plot::Bgcolor(_) | Plot::Barcolor(_))
    }

    fn check(&self) -> Result<(), String> {
        match self {
            Plot::Marker { shape, at } => {
                if !["triangle-up", "triangle-down", "circle"].contains(&shape.as_str()) {
                    return Err(format!("unknown shape {shape}"));
                }
                if !["above", "below"].contains(&at.as_str()) {
                    return Err(format!("unknown at {at}"));
                }
            }
            Plot::Levels { .. } => {}
            Plot::Char(g) if g.char.chars().count() != 1 => {
                return Err(format!("char {:?}: one character", g.char));
            }
            Plot::Char(g) if !["above", "below", "value"].contains(&g.at.as_str()) => {
                return Err(format!("unknown at {}", g.at));
            }
            _ => {}
        }
        let Some(l) = self.look() else { return Ok(()) };
        if let Some(title) = &l.title
            && !(1..=64).contains(&title.chars().count())
        {
            return Err("title must be 1 to 64 characters".into());
        }
        colours(l.color.as_ref(), &l.colors, l.computed)?;
        if l.width.is_some_and(|w| !(1..=4).contains(&w)) {
            return Err("width must be 1 to 4".into());
        }
        if let Some(unit) = &l.unit
            && !UNITS.contains(&unit.as_str())
        {
            return Err(format!("unknown unit {unit}"));
        }
        Ok(())
    }
}

/// `color` and `colors` together refused, and `colors` with `computed`; each
/// `#rrggbb` or `#rrggbbaa`, a palette of 1 to 8.
fn colours(color: Option<&String>, colors: &[String], computed: bool) -> Result<(), String> {
    if let Some(bad) = color.into_iter().chain(colors).find(|c| !hex_color(c)) {
        return Err(format!("colour {bad}: want #rrggbb or #rrggbbaa"));
    }
    if !colors.is_empty() {
        if computed {
            return Err("colors and computed together".into());
        }
        if colors.len() > 8 {
            return Err("colors: 1 to 8 entries".into());
        }
        if color.is_some() {
            return Err("colors and color together".into());
        }
    }
    Ok(())
}

/// A fill between two edges: a plot's name, or a number, which is the
/// script's level of that value where it has one, else a constant. A
/// non-empty `colors` paints it: `next` picks a slot per bar under the fill's
/// name in `colors`; `computed` too, `next` returning the colour itself.
/// `alpha` (absent 1) scales a colour without its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fill {
    pub a: Edge,
    pub b: Edge,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub colors: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub computed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alpha: Option<f64>,
}

impl Fill {
    /// As [`Look::painted`].
    #[must_use]
    pub fn painted(&self) -> bool {
        self.computed || !self.colors.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Edge {
    Plot(String),
    Value(f64),
}

/// `#rrggbb` or `#rrggbbaa`, hex in any case.
fn hex_color(s: &str) -> bool {
    s.strip_prefix('#')
        .is_some_and(|h| matches!(h.len(), 6 | 8) && h.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn ident(s: &str) -> bool {
    let mut cs = s.chars();
    s.len() <= 64
        && cs
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c == '_')
        && cs.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn within<T: PartialOrd>(x: &T, min: &Option<T>, max: &Option<T>) -> bool {
    min.as_ref().is_none_or(|m| x >= m) && max.as_ref().is_none_or(|m| x <= m)
}

/// Whether `taji_types::Timeframe::from_word` reads `word`, spelling included
/// (`60m` and `1D` are not words, `1h` and `D` are). This crate cannot depend on
/// `taji-types`: its wasm build locks few crates. `taji-indicators-host` tests the
/// two agree over every count.
fn interval_word(word: &str) -> bool {
    if word == "Y" {
        return true;
    }
    let split = word
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(word.len());
    let (digits, suffix) = word.split_at(split);
    let count = match digits {
        "" => None,
        d => match d.parse::<u32>() {
            Ok(n) if n.to_string() == d => Some(n),
            _ => return false,
        },
    };
    match (suffix, count) {
        ("s", Some(n)) => (1..=59).contains(&n),
        ("m", Some(n)) => (1..=1440).contains(&n) && n % 60 != 0,
        ("h", Some(n)) => (1..=24).contains(&n),
        ("D" | "W" | "M", None) => true,
        ("D", Some(n)) => (2..=365).contains(&n),
        ("W", Some(n)) => (2..=52).contains(&n),
        ("M", Some(n)) => (2..=12).contains(&n),
        _ => false,
    }
}

/// `HHMM-HHMM`, each end a time of day.
fn session(s: &str) -> bool {
    let time = |t: &str| {
        t.len() == 4
            && t.bytes().all(|b| b.is_ascii_digit())
            && t[..2].parse::<u8>().is_ok_and(|h| h < 24)
            && t[2..].parse::<u8>().is_ok_and(|m| m < 60)
    };
    s.split_once('-').is_some_and(|(a, b)| time(a) && time(b))
}

impl InputKind {
    fn check(&self) -> Result<(), String> {
        let ok = match self {
            InputKind::Int { default, min, max } => within(default, min, max),
            InputKind::Float { default, min, max } => {
                default.is_finite()
                    && min.is_none_or(f64::is_finite)
                    && max.is_none_or(f64::is_finite)
                    && within(default, min, max)
            }
            InputKind::Bool { .. } | InputKind::Text { .. } => true,
            InputKind::Choice { default, options } => options.contains(default),
            InputKind::Source { default } => {
                return match Source::from_word(default) {
                    Some(_) => Ok(()),
                    None => Err(format!("default {default} is not a field word")),
                };
            }
            InputKind::Anchor { default, at } => {
                return match (Period::from_word(default), at) {
                    (Some(_), _) => Ok(()),
                    (None, Some(_)) if default == "time" => Ok(()),
                    (None, None) if default == "time" => Err("default time takes at".into()),
                    (None, _) => Err(format!("default {default} is not a period word")),
                };
            }
            InputKind::Time { .. } => true,
            InputKind::Price { default } => default.is_none_or(f64::is_finite),
            InputKind::Color { default }
            | InputKind::Session { default }
            | InputKind::Interval { default }
            | InputKind::Symbol { default } => return self.given_check(default),
        };
        if ok {
            Ok(())
        } else {
            Err("default is out of range or not an option".into())
        }
    }

    /// The refusal of a string for the string kinds with a grammar.
    fn given_check(&self, s: &str) -> Result<(), String> {
        match self {
            InputKind::Color { .. } if !hex_color(s) => {
                Err(format!("{s}: want #rrggbb or #rrggbbaa"))
            }
            InputKind::Session { .. } if !session(s) => Err(format!("{s}: want HHMM-HHMM")),
            InputKind::Interval { .. } if !interval_word(s) => {
                Err(format!("{s} is not an interval word"))
            }
            InputKind::Symbol { .. } if s.is_empty() => Err("empty symbol".into()),
            _ => Ok(()),
        }
    }

    /// Null for a time or price input with no default: a binding must set it.
    fn default_value(&self) -> Value {
        match self {
            InputKind::Time { default } => default.map_or(Value::Null, Value::from),
            InputKind::Price { default } => default.map_or(Value::Null, Value::from),
            InputKind::Int { default, .. } => Value::from(*default),
            InputKind::Float { default, .. } => Value::from(*default),
            InputKind::Bool { default } => Value::from(*default),
            InputKind::Choice { default, .. }
            | InputKind::Source { default }
            | InputKind::Anchor { default, .. }
            | InputKind::Text { default }
            | InputKind::Color { default }
            | InputKind::Session { default }
            | InputKind::Interval { default }
            | InputKind::Symbol { default } => Value::from(default.as_str()),
        }
    }

    fn given(&self, v: &Value) -> Result<Value, String> {
        match self {
            InputKind::Int { min, max, .. } => {
                let n = v
                    .as_i64()
                    .or_else(|| {
                        v.as_f64()
                            .filter(|f| f.fract() == 0.0 && f.abs() < 9.0e15)
                            .map(|f| f as i64)
                    })
                    .ok_or("not an integer")?;
                if !within(&n, min, max) {
                    return Err("out of bounds".into());
                }
                Ok(Value::from(n))
            }
            InputKind::Float { min, max, .. } => {
                let f = v
                    .as_f64()
                    .filter(|f| f.is_finite())
                    .ok_or("not a finite number")?;
                if !within(&f, min, max) {
                    return Err("out of bounds".into());
                }
                Ok(Value::from(f))
            }
            InputKind::Bool { .. } => v.as_bool().map(Value::from).ok_or("not a boolean".into()),
            InputKind::Choice { options, .. } => match v.as_str() {
                Some(s) if options.iter().any(|o| o == s) => Ok(v.clone()),
                _ => Err("not one of the options".into()),
            },
            InputKind::Source { .. } => {
                let ok = match v {
                    Value::String(s) => Source::from_word(s).is_some(),
                    Value::Object(m) => {
                        m.len() == 2
                            && m.get("binding").is_some_and(Value::is_string)
                            && m.get("plot").is_some_and(Value::is_string)
                    }
                    _ => false,
                };
                if ok {
                    Ok(v.clone())
                } else {
                    Err(format!(
                        "a field word ({}) or {{binding, plot}}",
                        Source::WORDS.join(" ")
                    ))
                }
            }
            InputKind::Anchor { at, .. } => match v.as_str() {
                Some(s) if Period::from_word(s).is_some() => Ok(v.clone()),
                Some("time") if at.is_some() => Ok(v.clone()),
                _ => Err(format!(
                    "a period word ({}{})",
                    Period::WORDS.join(" "),
                    if at.is_some() { " time" } else { "" }
                )),
            },
            InputKind::Time { .. } => v
                .as_i64()
                .or_else(|| {
                    v.as_f64()
                        .filter(|f| f.fract() == 0.0 && f.abs() < 9.0e15)
                        .map(|f| f as i64)
                })
                .map(Value::from)
                .ok_or_else(|| "not a UTC millisecond".into()),
            InputKind::Price { .. } => v
                .as_f64()
                .filter(|f| f.is_finite())
                .map(Value::from)
                .ok_or_else(|| "not a finite number".into()),
            InputKind::Text { .. }
            | InputKind::Color { .. }
            | InputKind::Session { .. }
            | InputKind::Interval { .. }
            | InputKind::Symbol { .. } => {
                let s = v.as_str().ok_or("not a string")?;
                self.given_check(s)?;
                Ok(v.clone())
            }
        }
    }
}

impl Dialog {
    fn check(&self) -> Result<(), String> {
        for (what, text, max) in [
            ("title", &self.title, 64),
            ("group", &self.group, 64),
            ("inline", &self.inline, 64),
            ("tooltip", &self.tooltip, 1024),
        ] {
            if let Some(t) = text
                && !(1..=max).contains(&t.chars().count())
            {
                return Err(format!("{what} must be 1 to {max} characters"));
            }
        }
        Ok(())
    }
}

impl Manifest {
    /// The kernel's refusal of a manifest the lane parsed.
    pub fn check(&self) -> Result<(), String> {
        if !(1..=64).contains(&self.name.chars().count()) {
            return Err("name must be 1 to 64 characters".into());
        }
        if self.inputs.len() > 32 {
            return Err("at most 32 inputs".into());
        }
        if self.data.len() > 8 {
            return Err("at most 8 data entries".into());
        }
        // Every kind at once is 23 columns: a candle and a bar take four each.
        if self.outputs().count() > 32 {
            return Err("at most 32 outputs".into());
        }
        for (name, cap, most) in [
            ("max_lines", self.max_lines, 500),
            ("max_labels", self.max_labels, 500),
            ("max_boxes", self.max_boxes, 500),
            ("max_polylines", self.max_polylines, 100),
        ] {
            if !(1..=most).contains(&cap) {
                return Err(format!("{name} must be 1 to {most}"));
            }
        }
        let mut seen = HashSet::new();
        let names = self
            .inputs
            .iter()
            .map(|(n, _)| n)
            .chain(self.data.iter().map(|(n, _)| n))
            .chain(self.plots.iter().map(|(n, _)| n))
            .chain(self.fills.iter().map(|(n, _)| n));
        for n in names {
            if !ident(n) {
                return Err(format!("bad name {n}: want [a-z_][a-z0-9_]{{0,63}}"));
            }
            if !seen.insert(n.as_str()) {
                return Err(format!("duplicate name {n}"));
            }
        }
        let kind_of = |name: &str| {
            self.inputs
                .iter()
                .find(|(m, _)| m == name)
                .map(|(_, i)| &i.kind)
        };
        for (n, input) in &self.inputs {
            if ["calc", "calc_closes", "offset", "origin", "style"].contains(&n.as_str()) {
                return Err(format!("input name {n} is reserved"));
            }
            input.kind.check().map_err(|e| format!("input {n}: {e}"))?;
            input
                .dialog
                .check()
                .map_err(|e| format!("input {n}: {e}"))?;
            if let Some(by) = &input.dialog.active
                && !matches!(kind_of(by), Some(InputKind::Bool { .. }))
            {
                return Err(format!("input {n}: active {by} is not a bool input"));
            }
            let picked = matches!(input.kind, InputKind::Time { .. } | InputKind::Price { .. });
            if input.dialog.confirm && !picked {
                return Err(format!("input {n}: confirm is for time and price inputs"));
            }
            if !input.dialog.confirm
                && matches!(
                    input.kind,
                    InputKind::Time { default: None } | InputKind::Price { default: None }
                )
            {
                return Err(format!("input {n}: no default takes confirm"));
            }
            if let InputKind::Anchor { at: Some(at), .. } = &input.kind
                && !matches!(kind_of(at), Some(InputKind::Time { .. }))
            {
                return Err(format!("input {n}: at {at} is not a time input"));
            }
        }
        // The dialog draws an inline id's inputs as one row, so they sit together.
        let mut closed: Vec<&str> = Vec::new();
        let mut open: Option<&str> = None;
        for (n, input) in &self.inputs {
            let id = input.dialog.inline.as_deref();
            if id != open {
                closed.extend(open);
                if id.is_some_and(|id| closed.contains(&id)) {
                    return Err(format!("input {n}: inline row split by another input"));
                }
                open = id;
            }
        }
        for (n, data) in &self.data {
            if let Data::Product {
                product,
                words,
                symbol,
                ..
            } = data
            {
                if product.is_empty() {
                    return Err(format!("data {n}: empty product"));
                }
                if symbol.as_deref() == Some("") {
                    return Err(format!("data {n}: empty symbol"));
                }
                if let Some((w, _)) = (words.iter())
                    .find(|(_, v)| !(v.is_number() || v.is_boolean() || v.is_string()))
                {
                    return Err(format!("data {n}: word {w}: a number, a bool or a string"));
                }
                continue;
            }
            let Data::Bars {
                interval,
                symbol,
                depth,
                ..
            } = data
            else {
                continue;
            };
            if interval.as_deref() == Some("") {
                return Err(format!("data {n}: empty interval"));
            }
            if symbol.as_deref() == Some("") {
                return Err(format!("data {n}: empty symbol"));
            }
            if let Some(d) = depth.filter(|d| !(1..=500).contains(d)) {
                return Err(format!("data {n}: depth {d} outside 1..500"));
            }
        }
        for (n, plot) in &self.plots {
            if n == "colors" {
                return Err("plot name colors is reserved".into());
            }
            plot.check().map_err(|e| format!("plot {n}: {e}"))?;
        }
        if self.fills.len() > 16 {
            return Err("at most 16 fills".into());
        }
        let levels = self.levels();
        for (n, fill) in &self.fills {
            if n == "colors" {
                return Err("fill name colors is reserved".into());
            }
            self.fill_check(fill, &levels)
                .map_err(|e| format!("fill {n}: {e}"))?;
        }
        Ok(())
    }

    fn fill_check(&self, fill: &Fill, levels: &[f64]) -> Result<(), String> {
        let mut constants = 0;
        for edge in [&fill.a, &fill.b] {
            match edge {
                Edge::Plot(p) => match self.plots.iter().find(|(n, _)| n == p) {
                    Some((_, plot)) if plot.priced() => {}
                    Some((_, plot)) => {
                        return Err(format!(
                            "{p}: a {} plot has no line to fill to",
                            plot.word()
                        ));
                    }
                    None => return Err(format!("no plot {p}")),
                },
                Edge::Value(v) if !v.is_finite() => return Err(format!("{v} is not finite")),
                Edge::Value(v) => constants += usize::from(!levels.contains(v)),
            }
        }
        if constants == 2 {
            return Err("a plot or a level on one side".into());
        }
        if let Some(title) = &fill.title
            && !(1..=64).contains(&title.chars().count())
        {
            return Err("title must be 1 to 64 characters".into());
        }
        colours(fill.color.as_ref(), &fill.colors, fill.computed)?;
        if fill.alpha.is_some_and(|a| !(0.0..=1.0).contains(&a)) {
            return Err("alpha must be 0 to 1".into());
        }
        Ok(())
    }

    /// `fill`'s edges as the wire's [`Between`], indices into
    /// [`outputs`](Self::outputs) and [`levels`](Self::levels); `None` for
    /// two constants, which `check` refuses.
    #[must_use]
    pub fn between(&self, fill: &Fill) -> Option<Between> {
        enum End {
            Plot(usize),
            Level(usize, f64),
            Value(f64),
        }
        let levels = self.levels();
        let end = |edge: &Edge| match edge {
            Edge::Plot(p) => End::Plot(
                self.outputs()
                    .position(|(n, _)| n == p.as_str())
                    .unwrap_or_default(),
            ),
            Edge::Value(v) => match levels.iter().position(|l| l == v) {
                Some(k) => End::Level(k, *v),
                None => End::Value(*v),
            },
        };
        Some(match (end(&fill.a), end(&fill.b)) {
            (End::Plot(a), End::Plot(b)) => Between::Plots(a, b),
            (End::Plot(a), End::Level(_, v) | End::Value(v))
            | (End::Level(_, v) | End::Value(v), End::Plot(a)) => Between::PlotAt(a, v),
            (End::Level(a, _), End::Level(b, _)) => Between::Levels(a, b),
            (End::Level(a, _), End::Value(v)) | (End::Value(v), End::Level(a, _)) => {
                Between::LevelAt(a, v)
            }
            (End::Value(_), End::Value(_)) => return None,
        })
    }

    /// `given` resolved against the inputs: every input present, defaults
    /// filled, each value typed and in bounds. The map is sorted, so its string
    /// is the canonical key.
    pub fn params(&self, given: &Value) -> Result<Value, String> {
        let empty = Map::new();
        let given = match given {
            Value::Null => &empty,
            Value::Object(m) => m,
            _ => return Err("params must be an object".into()),
        };
        if let Some(k) = given
            .keys()
            .find(|k| !self.inputs.iter().any(|(n, _)| n == *k))
        {
            return Err(format!("unknown input {k}"));
        }
        let mut out = Map::new();
        for (n, input) in &self.inputs {
            // A time or price given null is unset, as its resolved params hold it.
            let unset = matches!(input.kind, InputKind::Time { .. } | InputKind::Price { .. });
            let v = match given.get(n).filter(|v| !(unset && v.is_null())) {
                Some(v) => input.kind.given(v).map_err(|e| format!("input {n}: {e}"))?,
                None => input.kind.default_value(),
            };
            out.insert(n.clone(), v);
        }
        Ok(Value::Object(out))
    }

    /// [`params`](Self::params) as a binding takes them: refused while a
    /// `confirm` input is unset, naming each.
    pub fn bindable(&self, given: &Value) -> Result<Value, String> {
        let params = self.params(given)?;
        let unset: Vec<&str> = self
            .inputs
            .iter()
            .filter(|(n, i)| i.dialog.confirm && params[n].is_null())
            .map(|(n, _)| n.as_str())
            .collect();
        if unset.is_empty() {
            Ok(params)
        } else {
            Err(format!(
                "set {}: no default; the window picks confirm inputs on the chart",
                unset.join(", ")
            ))
        }
    }

    /// Anchor input `name`'s [`Anchoring`] under resolved `params`.
    #[must_use]
    pub fn anchoring(&self, name: &str, params: &Value) -> Option<Anchoring> {
        let word = params[name].as_str()?;
        if let Some(period) = Period::from_word(word) {
            return Some(Anchoring::Period(period));
        }
        let (_, input) = self.inputs.iter().find(|(n, _)| n == name)?;
        let InputKind::Anchor { at: Some(at), .. } = &input.kind else {
            return None;
        };
        Some(Anchoring::Since(params[at].as_i64()))
    }

    /// Source and Anchor inputs in input order, then every `data` entry in order.
    #[must_use]
    pub fn feeds(&self) -> Vec<Feed<'_>> {
        let inputs = self.inputs.iter().filter_map(|(n, i)| match &i.kind {
            InputKind::Source { .. } => Some(Feed::Source(n.as_str())),
            InputKind::Anchor { .. } => Some(Feed::Anchor(n.as_str())),
            _ => None,
        });
        inputs
            .chain(self.data.iter().map(|(n, d)| match d {
                Data::Bars { depth, .. } => Feed::Bars(n.as_str(), depth.unwrap_or(1)),
                Data::Events { event } => Feed::Events(n.as_str(), *event),
                Data::Product { .. } => Feed::Product(n.as_str()),
            }))
            .collect()
    }

    /// The columns: every plot but [`Plot::Levels`], in order, a candle's or
    /// bar's four as `<name>.open` `.high` `.low` `.close`.
    pub fn outputs(&self) -> impl Iterator<Item = (Cow<'_, str>, &Plot)> {
        self.plots.iter().flat_map(|(n, p)| {
            let parts: &[&str] = match p.columns() {
                0 => &[],
                1 => &[""],
                _ => &OHLC,
            };
            parts.iter().map(move |part| {
                let name = match *part {
                    "" => Cow::Borrowed(n.as_str()),
                    part => Cow::Owned(format!("{n}.{part}")),
                };
                (name, p)
            })
        })
    }

    /// Indices into `outputs()` whose plot is painted, in output order: a
    /// candle's or bar's colour rides its first column.
    #[must_use]
    pub fn paints(&self) -> Vec<usize> {
        let mut at = 0;
        let mut out = Vec::new();
        for (_, p) in &self.plots {
            if p.look().is_some_and(Look::painted) {
                out.push(at);
            }
            at += p.columns();
        }
        out
    }

    /// The names `next` keys `colors` by, one per colour column: each painted
    /// plot's, then each painted fill's, and whether its colour is computed.
    #[must_use]
    pub fn slot_keys(&self) -> Vec<(&str, bool)> {
        let plots = self
            .plots
            .iter()
            .filter_map(|(n, p)| Some((n, p.look().filter(|l| l.painted())?.computed)));
        let fills = self.fills.iter().filter(|(_, f)| f.painted());
        plots
            .map(|(n, computed)| (n.as_str(), computed))
            .chain(fills.map(|(n, f)| (n.as_str(), f.computed)))
            .collect()
    }

    /// Every [`Plot::Levels`] plot's values, in order.
    pub fn levels(&self) -> Vec<f64> {
        self.plots
            .iter()
            .filter_map(|(_, p)| match p {
                Plot::Levels { values } => Some(values.iter().copied()),
                _ => None,
            })
            .flatten()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SDK: &str = r#"{"name":"RSI","pane":"own","inputs":[["length",{"kind":"int","default":14,"min":2}]],"plots":[["rsi",{"kind":"line"}],["levels",{"kind":"levels","values":[30,70]}]]}"#;

    fn good() -> Manifest {
        serde_json::from_str(SDK).unwrap()
    }

    fn refused(m: &Manifest, want: &str) {
        let e = m.check().unwrap_err();
        assert!(e.contains(want), "{e} lacks {want}");
    }

    #[test]
    fn the_sdk_json_round_trips() {
        let m = good();
        assert_eq!(m.name, "RSI");
        assert_eq!(m.pane, ManifestPane::Own);
        assert_eq!(
            m.inputs,
            [(
                "length".into(),
                InputKind::Int {
                    default: 14,
                    min: Some(2),
                    max: None
                }
                .into()
            )]
        );
        assert_eq!(
            m.plots[1].1,
            Plot::Levels {
                values: vec![30.0, 70.0]
            }
        );
        let again: Manifest = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        assert_eq!(again, m);
        let wire = serde_json::to_value(&m).unwrap();
        assert_eq!(
            wire["inputs"][0][1],
            json!({"kind": "int", "default": 14, "min": 2})
        );
        assert_eq!(wire["pane"], "own");
        m.check().unwrap();
    }

    #[test]
    fn each_cap_defaults_to_50_and_takes_1_to_500_polylines_100() {
        let m = good();
        assert_eq!(
            (m.max_lines, m.max_labels, m.max_boxes, m.max_polylines),
            (50, 50, 50, 50)
        );
        type Cap = fn(&mut Manifest) -> &mut u16;
        let caps: [(&str, Cap, u16); 4] = [
            ("max_lines", |m| &mut m.max_lines, 500),
            ("max_labels", |m| &mut m.max_labels, 500),
            ("max_boxes", |m| &mut m.max_boxes, 500),
            ("max_polylines", |m| &mut m.max_polylines, 100),
        ];
        for (name, cap, most) in caps {
            for (n, ok) in [(0, false), (1, true), (most, true), (most + 1, false)] {
                let mut m = good();
                *cap(&mut m) = n;
                match ok {
                    true => m.check().unwrap(),
                    false => assert_eq!(
                        m.check().unwrap_err(),
                        format!("{name} must be 1 to {most}")
                    ),
                }
            }
        }
    }

    #[test]
    fn outputs_and_levels() {
        let m = good();
        assert_eq!(m.outputs().map(|(n, _)| n).collect::<Vec<_>>(), ["rsi"]);
        assert_eq!(m.levels(), [30.0, 70.0]);
    }

    #[test]
    fn check_refuses() {
        let mut m = good();
        m.name = String::new();
        refused(&m, "name");
        m.name = "x".repeat(65);
        refused(&m, "name");

        let mut m = good();
        m.inputs[0].0 = "Length".into();
        refused(&m, "bad name");
        m.inputs[0].0 = "1x".into();
        refused(&m, "bad name");
        m.inputs[0].0 = "a".repeat(65);
        refused(&m, "bad name");

        let mut m = good();
        m.plots[0].0 = "length".into();
        refused(&m, "duplicate");
        let mut m = good();
        m.plots[1].0 = "rsi".into();
        refused(&m, "duplicate");

        let mut m = good();
        m.inputs = (0..33)
            .map(|i| (format!("i{i}"), InputKind::Bool { default: true }.into()))
            .collect();
        refused(&m, "32 inputs");

        let mut m = good();
        m.plots = vec![("levels".into(), Plot::Levels { values: vec![1.0] })];
        m.check().unwrap();
        m.plots = vec![];
        m.check().unwrap();
        m.plots = (0..33)
            .map(|i| (format!("p{i}"), Plot::Line(Look::default())))
            .collect();
        refused(&m, "outputs");

        let mut m = good();
        m.inputs[0].1.kind = InputKind::Int {
            default: 1,
            min: Some(2),
            max: None,
        };
        refused(&m, "default");
        m.inputs[0].1.kind = InputKind::Int {
            default: 9,
            min: None,
            max: Some(8),
        };
        refused(&m, "default");
        m.inputs[0].1.kind = InputKind::Float {
            default: 0.5,
            min: Some(1.0),
            max: None,
        };
        refused(&m, "default");
        m.inputs[0].1.kind = InputKind::Choice {
            default: "c".into(),
            options: vec!["a".into(), "b".into()],
        };
        refused(&m, "default");

        let mut m = good();
        m.plots[0].1 = Plot::Marker {
            shape: "star".into(),
            at: "above".into(),
        };
        refused(&m, "shape");
        m.plots[0].1 = Plot::Marker {
            shape: "circle".into(),
            at: "left".into(),
        };
        refused(&m, "at");
        m.plots[0].1 = Plot::Marker {
            shape: "triangle-down".into(),
            at: "below".into(),
        };
        m.check().unwrap();
    }

    fn painted() -> Manifest {
        serde_json::from_value(json!({
            "name": "MACD", "pane": "own", "inputs": [],
            "plots": [
                ["macd", {"kind": "line", "title": "MACD", "color": "#2962FF", "width": 2}],
                ["hist", {"kind": "columns", "title": "Histogram", "colors": ["#26a69a", "#B2DFDB", "#ffcdd2", "#ff5252"]}],
                ["zero", {"kind": "levels", "values": [0]}],
                ["dots", {"kind": "cross", "colors": ["#ff000080"]}],
            ],
        }))
        .unwrap()
    }

    #[test]
    fn looks_round_trip_and_paints_index_outputs() {
        let m = painted();
        m.check().unwrap();
        assert_eq!(m.paints(), [1, 2]);
        assert!(good().paints().is_empty());
        assert_eq!(
            m.plots[0].1.look(),
            Some(&Look {
                title: Some("MACD".into()),
                color: Some("#2962FF".into()),
                colors: vec![],
                computed: false,
                width: Some(2),
                unit: None,
            })
        );
        let wire = serde_json::to_value(&m).unwrap();
        assert_eq!(
            wire["plots"][3][1],
            json!({"kind": "cross", "colors": ["#ff000080"]})
        );
        assert_eq!(
            serde_json::to_value(good()).unwrap()["plots"][0][1],
            json!({"kind": "line"})
        );
        let again: Manifest = serde_json::from_value(wire).unwrap();
        assert_eq!(again, m);
    }

    fn look_of(m: &mut Manifest, i: usize) -> &mut Look {
        match &mut m.plots[i].1 {
            Plot::Line(l) | Plot::Columns(l) => l,
            _ => unreachable!(),
        }
    }

    #[test]
    fn check_refuses_a_malformed_colour() {
        for bad in ["2962ff", "#2962f", "#2962ffa", "#2962fg", "red"] {
            let mut m = painted();
            look_of(&mut m, 0).color = Some(bad.into());
            assert_eq!(
                m.check().unwrap_err(),
                format!("plot macd: colour {bad}: want #rrggbb or #rrggbbaa")
            );
            let mut m = painted();
            look_of(&mut m, 1).colors[2] = bad.into();
            refused(&m, &format!("plot hist: colour {bad}"));
        }
    }

    #[test]
    fn every_kind_takes_a_palette_a_line_too() {
        let kinds = [
            "line",
            "line_breaks",
            "step",
            "step_breaks",
            "step_diamonds",
            "histogram",
            "cross",
            "area",
            "area_breaks",
            "columns",
            "circles",
            "arrow",
            "candle",
            "bar",
            "bgcolor",
            "barcolor",
        ];
        for kind in kinds {
            let mut m = painted();
            m.plots[1].1 =
                serde_json::from_value(json!({"kind": kind, "colors": ["#ffffff"]})).unwrap();
            m.check().unwrap();
            assert_eq!(m.plots[1].1.word(), kind);
            assert_eq!(
                serde_json::to_value(&m.plots[1].1).unwrap(),
                json!({"kind": kind, "colors": ["#ffffff"]})
            );
        }
    }

    #[test]
    fn a_char_is_one_glyph_above_below_or_at_its_value() {
        let mut m = painted();
        m.plots[1].1 = serde_json::from_value(
            json!({"kind": "char", "char": "★", "at": "above", "colors": ["#ffffff", "#000000"]}),
        )
        .unwrap();
        m.check().unwrap();
        assert_eq!(m.paints(), [1, 2]);
        assert_eq!(
            serde_json::to_value(&m.plots[1].1).unwrap(),
            json!({"kind": "char", "char": "★", "at": "above", "colors": ["#ffffff", "#000000"]})
        );
        for (glyph, at, want) in [
            ("ab", "above", "plot hist: char \"ab\": one character"),
            ("", "above", "plot hist: char \"\": one character"),
            ("x", "top", "plot hist: unknown at top"),
        ] {
            m.plots[1].1 = Plot::Char(Glyph {
                char: glyph.into(),
                at: at.into(),
                look: Look::default(),
            });
            assert_eq!(m.check().unwrap_err(), want);
        }
    }

    #[test]
    fn a_candle_is_four_columns_its_slot_on_the_first() {
        let m: Manifest = serde_json::from_value(json!({
            "name": "HA", "pane": "price", "inputs": [],
            "plots": [
                ["ha", {"kind": "candle", "colors": ["#26a69a", "#ef5350"]}],
                ["bg", {"kind": "bgcolor", "colors": ["#2962ff33"]}],
                ["ohlc", {"kind": "bar"}],
            ],
        }))
        .unwrap();
        m.check().unwrap();
        let names: Vec<_> = m
            .outputs()
            .map(|(n, p)| (n.into_owned(), p.word()))
            .collect();
        assert_eq!(
            names,
            [
                ("ha.open", "candle"),
                ("ha.high", "candle"),
                ("ha.low", "candle"),
                ("ha.close", "candle"),
                ("bg", "bgcolor"),
                ("ohlc.open", "bar"),
                ("ohlc.high", "bar"),
                ("ohlc.low", "bar"),
                ("ohlc.close", "bar"),
            ]
            .map(|(n, k)| (n.to_string(), k))
        );
        assert_eq!(m.paints(), [0, 4]);
        assert_eq!(m.slot_keys(), [("ha", false), ("bg", false)]);
        let mut m = m;
        m.plots = (0..9)
            .map(|i| (format!("c{i}"), Plot::Candle(Look::default())))
            .collect();
        refused(&m, "32 outputs");
    }

    fn filled(fills: Value) -> Manifest {
        serde_json::from_value(json!({
            "name": "F", "pane": "own", "inputs": [],
            "plots": [
                ["a", {"kind": "line"}],
                ["ha", {"kind": "candle"}],
                ["b", {"kind": "area"}],
                ["bands", {"kind": "levels", "values": [30, 70]}],
                ["bg", {"kind": "bgcolor"}],
            ],
            "fills": fills,
        }))
        .unwrap()
    }

    #[test]
    fn fills_map_onto_between() {
        let m = filled(json!([
            ["ab", {"a": "a", "b": "b", "colors": ["#00ff0040", "#ff000040"], "alpha": 0.5}],
            ["a50", {"a": "a", "b": 50}],
            ["band", {"a": 30, "b": 70, "color": "#7e57c2"}],
            ["l0", {"a": 0, "b": 70}],
            ["la", {"a": 70, "b": "b"}],
        ]));
        m.check().unwrap();
        let between: Vec<_> = m.fills.iter().map(|(_, f)| m.between(f).unwrap()).collect();
        assert_eq!(
            between,
            [
                Between::Plots(0, 5),
                Between::PlotAt(0, 50.0),
                Between::Levels(0, 1),
                Between::LevelAt(1, 0.0),
                Between::PlotAt(5, 70.0),
            ]
        );
        assert_eq!(m.slot_keys(), [("ab", false)]);
        let again: Manifest = serde_json::from_value(serde_json::to_value(&m).unwrap()).unwrap();
        assert_eq!(again, m);
    }

    #[test]
    fn a_computed_plot_or_fill_takes_a_colour_column_and_no_palette() {
        let m = filled(json!([["grad", {"a": "a", "b": 0, "computed": true}]]));
        let mut m = m;
        m.plots[0].1 = serde_json::from_value(json!({"kind": "line", "computed": true})).unwrap();
        m.check().unwrap();
        assert_eq!(m.paints(), [0]);
        assert_eq!(m.slot_keys(), [("a", true), ("grad", true)]);
        assert_eq!(
            serde_json::to_value(&m.plots[0].1).unwrap(),
            json!({"kind": "line", "computed": true})
        );
        m.plots[0].1 = serde_json::from_value(
            json!({"kind": "line", "computed": true, "colors": ["#ffffff"]}),
        )
        .unwrap();
        assert_eq!(
            m.check().unwrap_err(),
            "plot a: colors and computed together"
        );
        let m = filled(json!([["f", {"a": "a", "b": 0, "computed": true, "colors": ["#ffffff"]}]]));
        assert_eq!(
            m.check().unwrap_err(),
            "fill f: colors and computed together"
        );
    }

    #[test]
    fn check_refuses_a_bad_fill_naming_it() {
        for (fill, want) in [
            (json!({"a": "a", "b": "nope"}), "fill f: no plot nope"),
            (
                json!({"a": "ha", "b": 0}),
                "fill f: ha: a candle plot has no line to fill to",
            ),
            (
                json!({"a": "bg", "b": 0}),
                "fill f: bg: a bgcolor plot has no line to fill to",
            ),
            (
                json!({"a": 1, "b": 2}),
                "fill f: a plot or a level on one side",
            ),
            (
                json!({"a": "a", "b": 0, "color": "red"}),
                "fill f: colour red: want #rrggbb or #rrggbbaa",
            ),
            (
                json!({"a": "a", "b": 0, "color": "#ffffff", "colors": ["#000000"]}),
                "fill f: colors and color together",
            ),
            (
                json!({"a": "a", "b": 0, "alpha": 2}),
                "fill f: alpha must be 0 to 1",
            ),
            (
                json!({"a": "a", "b": 0, "title": ""}),
                "fill f: title must be 1 to 64 characters",
            ),
        ] {
            assert_eq!(filled(json!([["f", fill]])).check().unwrap_err(), want);
        }
        assert_eq!(
            filled(json!([["a", {"a": "a", "b": 0}]]))
                .check()
                .unwrap_err(),
            "duplicate name a"
        );
        assert_eq!(
            filled(json!([["colors", {"a": "a", "b": 0}]]))
                .check()
                .unwrap_err(),
            "fill name colors is reserved"
        );
        let many: Vec<_> = (0..17)
            .map(|i| json!([format!("f{i}"), {"a": "a", "b": 0}]))
            .collect();
        assert_eq!(filled(json!(many)).check().unwrap_err(), "at most 16 fills");
    }

    #[test]
    fn check_refuses_more_than_eight_colors() {
        let mut m = painted();
        look_of(&mut m, 1).colors = vec!["#ffffff".into(); 9];
        assert_eq!(m.check().unwrap_err(), "plot hist: colors: 1 to 8 entries");
        look_of(&mut m, 1).colors.pop();
        m.check().unwrap();
    }

    #[test]
    fn check_refuses_colors_with_color() {
        let mut m = painted();
        look_of(&mut m, 1).color = Some("#ffffff".into());
        assert_eq!(
            m.check().unwrap_err(),
            "plot hist: colors and color together"
        );
    }

    #[test]
    fn check_refuses_a_width_outside_1_to_4() {
        for (w, ok) in [(0, false), (1, true), (4, true), (5, false)] {
            let mut m = painted();
            look_of(&mut m, 0).width = Some(w);
            match ok {
                true => m.check().unwrap(),
                false => assert_eq!(m.check().unwrap_err(), "plot macd: width must be 1 to 4"),
            }
        }
    }

    #[test]
    fn check_refuses_a_unit_outside_units() {
        for (unit, ok) in [("usd", true), ("count", true), ("dollars", false)] {
            let mut m = painted();
            look_of(&mut m, 0).unit = Some(unit.into());
            match ok {
                true => m.check().unwrap(),
                false => assert_eq!(m.check().unwrap_err(), "plot macd: unknown unit dollars"),
            }
        }
    }

    #[test]
    fn check_refuses_a_title_outside_1_to_64() {
        for (title, ok) in [
            (String::new(), false),
            ("é".repeat(64), true),
            ("x".repeat(65), false),
        ] {
            let mut m = painted();
            look_of(&mut m, 0).title = Some(title);
            match ok {
                true => m.check().unwrap(),
                false => assert_eq!(
                    m.check().unwrap_err(),
                    "plot macd: title must be 1 to 64 characters"
                ),
            }
        }
    }

    #[test]
    fn check_refuses_a_plot_named_colors() {
        let mut m = painted();
        m.plots[0].0 = "colors".into();
        assert_eq!(m.check().unwrap_err(), "plot name colors is reserved");
    }

    fn with_data() -> Manifest {
        serde_json::from_value(json!({
            "name": "m", "pane": "price",
            "inputs": [
                ["src", {"kind": "source", "default": "close"}],
                ["len", {"kind": "int", "default": 5}],
                ["anchor", {"kind": "anchor", "default": "week"}],
            ],
            "data": [
                ["weekly", {"kind": "bars", "interval": "1w"}],
                ["spy", {"kind": "bars", "symbol": "SPY", "depth": 3, "asof": "open"}],
                ["divs", {"kind": "events", "event": "dividends"}],
            ],
            "plots": [["a", {"kind": "line"}]],
        }))
        .unwrap()
    }

    #[test]
    fn source_anchor_and_data_round_trip() {
        let m = with_data();
        assert_eq!(
            m.inputs[0].1.kind,
            InputKind::Source {
                default: "close".into()
            }
        );
        assert_eq!(
            m.inputs[2].1.kind,
            InputKind::Anchor {
                default: "week".into(),
                at: None
            }
        );
        assert_eq!(
            m.data[1].1,
            Data::Bars {
                interval: None,
                symbol: Some("SPY".into()),
                depth: Some(3),
                asof: Some(Asof::Open),
            }
        );
        assert_eq!(
            m.data[2].1,
            Data::Events {
                event: Event::Dividends
            }
        );
        m.check().unwrap();
        let wire = serde_json::to_value(&m).unwrap();
        assert_eq!(
            wire["data"][0][1],
            json!({"kind": "bars", "interval": "1w"})
        );
        assert_eq!(
            wire["data"][2][1],
            json!({"kind": "events", "event": "dividends"})
        );
        assert!(
            serde_json::from_value::<Data>(json!({"kind": "events", "event": "news"})).is_err()
        );
        let again: Manifest = serde_json::from_value(wire).unwrap();
        assert_eq!(again, m);
        assert!(serde_json::to_value(good()).unwrap().get("data").is_none());
        let mut wire = serde_json::to_value(&m).unwrap();
        assert!(wire.get("computed").is_none());
        wire["computed"] = json!(true);
        let computed: Manifest = serde_json::from_value(wire.clone()).unwrap();
        assert!(computed.computed);
        assert_eq!(serde_json::to_value(&computed).unwrap(), wire);
    }

    #[test]
    fn check_refuses_source_anchor_and_data() {
        for reserved in ["calc", "calc_closes", "offset", "origin", "style"] {
            let mut m = good();
            m.inputs[0].0 = reserved.into();
            assert_eq!(
                m.check().unwrap_err(),
                format!("input name {reserved} is reserved")
            );
        }

        let mut m = with_data();
        m.inputs[0].1.kind = InputKind::Source {
            default: "hlc".into(),
        };
        assert_eq!(
            m.check().unwrap_err(),
            "input src: default hlc is not a field word"
        );
        let mut m = with_data();
        m.inputs[2].1.kind = InputKind::Anchor {
            default: "day".into(),
            at: None,
        };
        assert_eq!(
            m.check().unwrap_err(),
            "input anchor: default day is not a period word"
        );

        let mut m = with_data();
        m.data[0].0 = "Weekly".into();
        refused(&m, "bad name Weekly");
        let mut m = with_data();
        m.data[0].0 = "len".into();
        assert_eq!(m.check().unwrap_err(), "duplicate name len");
        let mut m = with_data();
        m.data[0].0 = "a".into();
        assert_eq!(m.check().unwrap_err(), "duplicate name a");

        let mut m = with_data();
        m.data = (0..9)
            .map(|i| {
                (
                    format!("d{i}"),
                    Data::Bars {
                        interval: None,
                        symbol: None,
                        depth: None,
                        asof: None,
                    },
                )
            })
            .collect();
        assert_eq!(m.check().unwrap_err(), "at most 8 data entries");
        m.data.pop();
        m.check().unwrap();

        let mut m = with_data();
        m.data[0].1 = Data::Bars {
            interval: Some(String::new()),
            symbol: None,
            depth: None,
            asof: None,
        };
        assert_eq!(m.check().unwrap_err(), "data weekly: empty interval");
        m.data[0].1 = Data::Bars {
            interval: None,
            symbol: Some(String::new()),
            depth: None,
            asof: None,
        };
        assert_eq!(m.check().unwrap_err(), "data weekly: empty symbol");
        for (depth, ok) in [(0, false), (1, true), (500, true), (501, false)] {
            m.data[0].1 = Data::Bars {
                interval: None,
                symbol: None,
                depth: Some(depth),
                asof: None,
            };
            let want = format!("data weekly: depth {depth} outside 1..500");
            assert_eq!(m.check().err(), (!ok).then_some(want), "{depth}");
        }
    }

    #[test]
    fn params_source_and_anchor() {
        let m = with_data();
        assert_eq!(
            m.params(&Value::Null).unwrap(),
            json!({"src": "close", "len": 5, "anchor": "week"})
        );
        let p = m.params(&json!({"src": "hl2", "anchor": "month"})).unwrap();
        assert_eq!(p, json!({"src": "hl2", "len": 5, "anchor": "month"}));
        let b = json!({"binding": "b", "plot": "obv"});
        assert_eq!(m.params(&json!({"src": b})).unwrap()["src"], b);

        let field = "input src: a field word (open high low close volume hl2 hlc3 ohlc4 hlcc4) or {binding, plot}";
        for bad in [
            json!({"src": "hl5"}),
            json!({"src": {"binding": "b"}}),
            json!({"src": {"binding": "b", "plot": "p", "x": 1}}),
            json!({"src": {"binding": 1, "plot": "p"}}),
            json!({"src": 3}),
        ] {
            assert_eq!(m.params(&bad).unwrap_err(), field, "{bad}");
        }
        for bad in [json!({"anchor": "day"}), json!({"anchor": 1})] {
            assert!(
                m.params(&bad)
                    .unwrap_err()
                    .starts_with("input anchor: a period word")
            );
        }
    }

    #[test]
    fn feeds_in_input_then_data_order() {
        let m = with_data();
        let feeds = m.feeds();
        assert_eq!(
            feeds,
            [
                Feed::Source("src"),
                Feed::Anchor("anchor"),
                Feed::Bars("weekly", 1),
                Feed::Bars("spy", 3),
                Feed::Events("divs", Event::Dividends),
            ]
        );
        assert_eq!(
            feeds.iter().map(Feed::width).collect::<Vec<_>>(),
            [1, 2, 15, 27, 3]
        );
        let widths = [Event::Dividends, Event::Splits, Event::Earnings]
            .map(|e| Feed::Events("e", e).width());
        assert_eq!(widths, [3, 4, 6]);
        assert!(good().feeds().is_empty());
    }

    #[test]
    fn a_product_entry_round_trips_and_feeds_three_columns() {
        let mut m = good();
        let entry = json!({"kind": "product", "product": "toy.levels", "words": {"dte": 30}, "asof": "open"});
        m.data = vec![("p".into(), serde_json::from_value(entry.clone()).unwrap())];
        m.check().unwrap();
        assert_eq!(serde_json::to_value(&m.data[0].1).unwrap(), entry);
        assert_eq!(m.feeds(), [Feed::Product("p")]);
        assert_eq!(Feed::Product("p").width(), PRODUCT_WIDTH);
        m.data[0].1 = serde_json::from_value(
            json!({"kind": "product", "product": "toy.levels", "words": {"dte": [30]}}),
        )
        .unwrap();
        assert_eq!(
            m.check().unwrap_err(),
            "data p: word dte: a number, a bool or a string"
        );
    }

    fn all_inputs() -> Manifest {
        Manifest {
            name: "m".into(),
            pane: ManifestPane::Price,
            inputs: vec![
                (
                    "len".into(),
                    InputKind::Int {
                        default: 14,
                        min: Some(2),
                        max: Some(50),
                    }
                    .into(),
                ),
                (
                    "k".into(),
                    InputKind::Float {
                        default: 2.0,
                        min: Some(0.0),
                        max: None,
                    }
                    .into(),
                ),
                ("on".into(), InputKind::Bool { default: true }.into()),
                (
                    "src".into(),
                    InputKind::Choice {
                        default: "close".into(),
                        options: vec!["close".into(), "hl2".into()],
                    }
                    .into(),
                ),
            ],
            data: vec![],
            plots: vec![("a".into(), Plot::Line(Look::default()))],
            fills: vec![],
            computed: false,
            max_lines: 50,
            max_labels: 50,
            max_boxes: 50,
            max_polylines: 50,
        }
    }

    #[test]
    fn params_fill_defaults_and_canonicalize() {
        let m = all_inputs();
        let want = json!({"len": 14, "k": 2.0, "on": true, "src": "close"});
        assert_eq!(m.params(&Value::Null).unwrap(), want);
        assert_eq!(m.params(&json!({})).unwrap(), want);
        let p = m
            .params(&json!({"len": 20.0, "k": 3, "src": "hl2"}))
            .unwrap();
        assert_eq!(p, json!({"len": 20, "k": 3.0, "on": true, "src": "hl2"}));
        assert_eq!(p.to_string(), r#"{"k":3.0,"len":20,"on":true,"src":"hl2"}"#);
    }

    #[test]
    fn params_refuse() {
        let m = all_inputs();
        assert_eq!(m.params(&json!(3)).unwrap_err(), "params must be an object");
        assert_eq!(
            m.params(&json!([])).unwrap_err(),
            "params must be an object"
        );
        assert_eq!(
            m.params(&json!({"nope": 1})).unwrap_err(),
            "unknown input nope"
        );
        for bad in [
            json!({"len": 1}),
            json!({"len": 51}),
            json!({"len": 2.5}),
            json!({"len": "9"}),
            json!({"k": -0.1}),
            json!({"k": "1"}),
            json!({"on": 1}),
            json!({"src": "open"}),
            json!({"src": 1}),
        ] {
            assert!(m.params(&bad).is_err(), "{bad} was accepted");
        }
    }

    /// One input of each new kind, every dialog option on the first.
    fn dialog() -> Manifest {
        serde_json::from_value(json!({
            "name": "D",
            "pane": "own",
            "inputs": [
                ["on", {"kind": "bool", "default": true}],
                ["label", {"kind": "text", "default": "x", "title": "Label", "group": "G", "inline": "r", "tooltip": "T.", "active": "on"}],
                ["hue", {"kind": "color", "default": "#ff0000", "inline": "r"}],
                ["hours", {"kind": "session", "default": "0930-1600"}],
                ["tf", {"kind": "interval", "default": "1h"}],
                ["sym", {"kind": "symbol", "default": "SPY"}],
            ],
            "plots": [["v", {"kind": "line"}]],
        }))
        .unwrap()
    }

    #[test]
    fn the_dialog_options_and_new_kinds_round_trip() {
        let m = dialog();
        m.check().unwrap();
        let d = &m.inputs[1].1.dialog;
        assert_eq!(d.title.as_deref(), Some("Label"));
        assert_eq!(d.group.as_deref(), Some("G"));
        assert_eq!(d.inline.as_deref(), Some("r"));
        assert_eq!(d.tooltip.as_deref(), Some("T."));
        assert_eq!(d.active.as_deref(), Some("on"));
        assert_eq!(
            m.inputs[2].1.kind,
            InputKind::Color {
                default: "#ff0000".into()
            }
        );
        let again: Manifest = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        assert_eq!(again, m);
        assert_eq!(
            serde_json::to_value(&m).unwrap()["inputs"][3][1],
            json!({"kind": "session", "default": "0930-1600"})
        );
    }

    #[test]
    fn check_refuses_a_bad_dialog_option_or_default_naming_the_input() {
        let mut m = dialog();
        m.inputs[1].1.dialog.active = Some("nope".into());
        refused(&m, "input label: active nope is not a bool input");
        m.inputs[1].1.dialog.active = Some("hours".into());
        refused(&m, "input label: active hours is not a bool input");
        for (i, kind, want) in [
            (
                2,
                InputKind::Color {
                    default: "red".into(),
                },
                "input hue: red: want #rrggbb",
            ),
            (
                3,
                InputKind::Session {
                    default: "0930-2460".into(),
                },
                "input hours: 0930-2460: want HHMM-HHMM",
            ),
            (
                3,
                InputKind::Session {
                    default: "930-1600".into(),
                },
                "input hours: 930-1600: want HHMM-HHMM",
            ),
            (
                4,
                InputKind::Interval {
                    default: "7".into(),
                },
                "input tf: 7 is not an interval word",
            ),
            (
                5,
                InputKind::Symbol {
                    default: String::new(),
                },
                "input sym: empty symbol",
            ),
        ] {
            let mut m = dialog();
            m.inputs[i].1.kind = kind;
            refused(&m, want);
        }
        let mut m = dialog();
        m.inputs[1].1.dialog.title = Some(String::new());
        refused(&m, "input label: title must be 1 to 64 characters");
        let mut m = dialog();
        m.inputs[1].1.dialog.inline = None;
        m.inputs[4].1.dialog.inline = Some("r".into());
        refused(&m, "input tf: inline row split by another input");
    }

    #[test]
    fn params_take_the_new_kinds_and_refuse_a_bad_value_naming_the_input() {
        let m = dialog();
        let p = m.params(&Value::Null).unwrap();
        assert_eq!(p["label"], "x");
        assert_eq!(p["hours"], "0930-1600");
        let p = m
            .params(&json!({"label": "", "hue": "#00ff0080", "tf": "D", "sym": "QQQ"}))
            .unwrap();
        assert_eq!(
            (&p["label"], &p["hue"], &p["tf"]),
            (&json!(""), &json!("#00ff0080"), &json!("D"))
        );
        for (bad, want) in [
            (
                json!({"hue": "red"}),
                "input hue: red: want #rrggbb or #rrggbbaa",
            ),
            (json!({"hue": 1}), "input hue: not a string"),
            (
                json!({"hours": "1600"}),
                "input hours: 1600: want HHMM-HHMM",
            ),
            (json!({"tf": "7"}), "input tf: 7 is not an interval word"),
            (json!({"sym": ""}), "input sym: empty symbol"),
            (json!({"label": 3}), "input label: not a string"),
        ] {
            assert_eq!(m.params(&bad).unwrap_err(), want, "{bad}");
        }
    }

    /// An `input.time` and an `input.price` with `confirm`, and an anchor at the time input.
    fn picked() -> Manifest {
        serde_json::from_value(json!({
            "name": "P",
            "pane": "price",
            "inputs": [
                ["start", {"kind": "time", "confirm": true, "title": "Start", "inline": "p"}],
                ["level", {"kind": "price", "confirm": true, "inline": "p"}],
                ["since", {"kind": "time", "default": 1_700_000_000_000_i64}],
                ["anchor", {"kind": "anchor", "default": "time", "at": "start"}],
            ],
            "plots": [["v", {"kind": "line"}]],
        }))
        .unwrap()
    }

    #[test]
    fn time_price_and_confirm_round_trip() {
        let m = picked();
        m.check().unwrap();
        assert_eq!(m.inputs[0].1.kind, InputKind::Time { default: None });
        assert!(m.inputs[0].1.dialog.confirm);
        assert_eq!(m.inputs[1].1.kind, InputKind::Price { default: None });
        assert_eq!(
            m.inputs[3].1.kind,
            InputKind::Anchor {
                default: "time".into(),
                at: Some("start".into())
            }
        );
        let again: Manifest = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        assert_eq!(again, m);
        let wire = serde_json::to_value(&m).unwrap();
        assert_eq!(
            wire["inputs"][0][1],
            json!({"kind": "time", "confirm": true, "title": "Start", "inline": "p"})
        );
        assert_eq!(
            wire["inputs"][2][1],
            json!({"kind": "time", "default": 1_700_000_000_000_i64})
        );
        assert_eq!(m.feeds(), [Feed::Anchor("anchor")]);
    }

    #[test]
    fn check_refuses_no_default_without_confirm_confirm_elsewhere_and_a_bad_at() {
        let mut m = picked();
        m.inputs[0].1.dialog.confirm = false;
        refused(&m, "input start: no default takes confirm");
        let mut m = picked();
        m.inputs[1].1.dialog.confirm = false;
        refused(&m, "input level: no default takes confirm");
        let mut m = picked();
        m.inputs[1].1.kind = InputKind::Price {
            default: Some(f64::INFINITY),
        };
        refused(&m, "input level: default");
        let mut m = picked();
        m.inputs.push((
            "n".into(),
            Input {
                kind: InputKind::Int {
                    default: 1,
                    min: None,
                    max: None,
                },
                dialog: Dialog {
                    confirm: true,
                    ..Dialog::default()
                },
            },
        ));
        refused(&m, "input n: confirm is for time and price inputs");
        for (at, want) in [
            ("level", "input anchor: at level is not a time input"),
            ("nope", "input anchor: at nope is not a time input"),
        ] {
            let mut m = picked();
            m.inputs[3].1.kind = InputKind::Anchor {
                default: "time".into(),
                at: Some(at.into()),
            };
            refused(&m, want);
        }
        let mut m = picked();
        m.inputs[3].1.kind = InputKind::Anchor {
            default: "time".into(),
            at: None,
        };
        refused(&m, "input anchor: default time takes at");
    }

    #[test]
    fn an_unset_confirm_input_resolves_null_and_is_refused_at_bind() {
        let m = picked();
        let p = m.params(&Value::Null).unwrap();
        assert_eq!((&p["start"], &p["level"]), (&Value::Null, &Value::Null));
        assert_eq!(p["since"], 1_700_000_000_000_i64);
        assert_eq!(
            m.params(&p).unwrap(),
            p,
            "resolved params resolve to themselves"
        );
        assert_eq!(m.anchoring("anchor", &p), Some(Anchoring::Since(None)));
        assert_eq!(
            m.bindable(&Value::Null).unwrap_err(),
            "set start, level: no default; the window picks confirm inputs on the chart"
        );
        assert_eq!(
            m.bindable(&json!({"start": 1_700_000_900_000_i64}))
                .unwrap_err(),
            "set level: no default; the window picks confirm inputs on the chart"
        );
        let p = m
            .bindable(&json!({"start": 1_700_000_900_000_i64, "level": 101.25}))
            .unwrap();
        assert_eq!(
            m.anchoring("anchor", &p),
            Some(Anchoring::Since(Some(1_700_000_900_000)))
        );
        let p = m
            .params(&json!({"start": 1.0e12, "anchor": "week"}))
            .unwrap();
        assert_eq!(p["start"], 1_000_000_000_000_i64);
        assert_eq!(
            m.anchoring("anchor", &p),
            Some(Anchoring::Period(Period::Week))
        );
        for (bad, want) in [
            (json!({"start": "x"}), "input start: not a UTC millisecond"),
            (json!({"start": 1.5}), "input start: not a UTC millisecond"),
            (json!({"level": "x"}), "input level: not a finite number"),
            (
                json!({"anchor": "day"}),
                "input anchor: a period word (session week month quarter year decade century time)",
            ),
        ] {
            assert_eq!(m.params(&bad).unwrap_err(), want, "{bad}");
        }
    }
}
