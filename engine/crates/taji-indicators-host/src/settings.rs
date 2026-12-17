//! The settings any indicator binding takes beside its inputs, reserved keys
//! of its params: `source`, `calc`, `calc_closes`, `offset`, `origin` and
//! `style`. [`split`] takes them off before the def's schema and `make` see
//! the rest, and [`schema`] serves them in the catalog row so an agent reads
//! one schema. `style` is the binding's look over its definition's
//! ([`Style`]), never part of what it computes.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, OnceLock};

use serde::Deserialize;
use serde_json::{Map, Value, json};
use taji_indicators::anchor::Period;
use taji_indicators::defs::{Def, Kind, Legend, Paint, Source};
use taji_indicators::manifest::{InputKind, Manifest};
use taji_types::{BaseUnit, INTERVAL_WORDS, Timeframe};

pub const RESERVED: [&str; 6] = ["source", "calc", "calc_closes", "offset", "origin", "style"];

/// The `offset` setting's bound, bars either way.
const OFFSET_MAX: i64 = 500;

const SOURCE_REFUSAL: &str =
    "source: a field word (open high low close volume hl2 hlc3 ohlc4 hlcc4) or {binding, plot}";

/// What a `source` names: a bar field, or a plot of another indicator on the
/// same pane.
#[derive(Clone, Debug, PartialEq)]
pub enum Src {
    Field(Source),
    Plot { binding: String, plot: String },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    pub source: Option<Src>,
    pub calc: Option<Timeframe>,
    /// Meaningful only with `calc`.
    pub calc_closes: Option<bool>,
    pub offset: Option<i32>,
    pub origin: Option<i64>,
    pub style: Option<Style>,
}

/// Every plot kind the wire serves: the plot styles in menu
/// order, titled by [`KIND_TITLES`], the [`STYLES`] a style may pick; then the
/// kinds a script's own constructors add (`plotchar`, `plotarrow`,
/// `plotcandle`, `plotbar`, `bgcolor`, `barcolor`), which keep their kind.
pub const KINDS: [&str; 17] = [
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
    "char",
    "arrow",
    "candle",
    "bar",
    "bgcolor",
    "barcolor",
];

/// How many of [`KINDS`] the Style menu offers.
pub const STYLES: usize = 11;

const KIND_TITLES: [&str; STYLES] = [
    "Line",
    "Line with breaks",
    "Step line",
    "Step line with breaks",
    "Step line with diamonds",
    "Histogram",
    "Cross",
    "Area",
    "Area with breaks",
    "Columns",
    "Circles",
];

/// The dashes a plot or level may take, the colour popup's Line style.
pub const LINES: [&str; 3] = ["solid", "dashed", "dotted"];

/// `params.style`, every key optional: the Style and Visibility tabs. Its
/// words are lowercase once [`split`] took it.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Style {
    #[serde(default)]
    pub plots: BTreeMap<String, PlotStyle>,
    /// Index k styles the definition's fill k.
    #[serde(default)]
    pub fills: Vec<Option<FillStyle>>,
    /// Index k styles the definition's level k.
    #[serde(default)]
    pub levels: Vec<Option<LevelStyle>>,
    #[serde(default)]
    pub show: ShowStyle,
    pub precision: Option<u8>,
    #[serde(default)]
    pub visibility: Visibility,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlotStyle {
    pub visible: Option<bool>,
    pub color: Option<String>,
    pub colors: Option<Vec<String>>,
    pub width: Option<u8>,
    pub kind: Option<String>,
    /// The header toggle: a line at the last value.
    pub price_line: Option<bool>,
    pub line: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FillStyle {
    pub visible: Option<bool>,
    pub colors: Option<Vec<String>>,
    pub alpha: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LevelStyle {
    pub visible: Option<bool>,
    pub color: Option<String>,
    pub line: Option<String>,
    /// Moves the level off the definition's value.
    pub value: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShowStyle {
    pub values: Option<bool>,
    pub inputs: Option<bool>,
    pub scale_labels: Option<bool>,
    pub lines: Option<bool>,
    pub boxes: Option<bool>,
    pub labels: Option<bool>,
    pub tables: Option<bool>,
}

/// Per unit, the interval counts the binding shows on; absent the full range.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Visibility {
    pub minutes: Option<Span>,
    pub hours: Option<Span>,
    pub days: Option<Span>,
    pub weeks: Option<Span>,
    pub months: Option<Span>,
}

/// `[lo, hi]`, or `false`: unticked.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Span {
    Range([u16; 2]),
    Off(bool),
}

impl Style {
    /// `self` against a definition: each plot `(output, kind word, palette
    /// length or 0, computed)`, each fill's served `colors` length (1
    /// unpainted, 0 computed), and its level count.
    pub fn check(
        &self,
        plots: &[(&str, &str, usize, bool)],
        fills: &[usize],
        levels: usize,
    ) -> Result<(), String> {
        for (name, given) in &self.plots {
            let Some(&(_, kind, palette, computed)) = plots.iter().find(|(n, ..)| n == name) else {
                return Err(format!("style: no output {name}"));
            };
            if computed && (given.color.is_some() || given.colors.is_some()) {
                let key = if given.color.is_some() {
                    "color"
                } else {
                    "colors"
                };
                return Err(format!(
                    "style: plots.{name}.{key}: {name} is computed, its colour comes from the script"
                ));
            }
            if let Some(colors) = &given.colors {
                if palette == 0 {
                    return Err(format!("style: plots.{name}.colors: {name} is not painted"));
                }
                if colors.len() != palette {
                    return Err(format!("style: plots.{name}.colors: {palette} colours"));
                }
            }
            if given.color.is_some() && palette > 0 {
                return Err(format!(
                    "style: plots.{name}.color: {name} is painted, set colors"
                ));
            }
            if given.kind.is_some() && !KINDS[..STYLES].contains(&kind) {
                return Err(format!("style: plots.{name}.kind: a {kind} keeps its kind"));
            }
        }
        if self.fills.len() > fills.len() {
            return Err(format!("style: fills: {} at most", fills.len()));
        }
        for (k, (given, &n)) in self.fills.iter().zip(fills).enumerate() {
            if let Some(colors) = given.as_ref().and_then(|f| f.colors.as_ref())
                && colors.len() != n
            {
                return Err(format!("style: fills[{k}].colors: {n} colours"));
            }
        }
        if self.levels.len() > levels {
            return Err(format!("style: levels: {levels} at most"));
        }
        Ok(())
    }

    /// Whether a chart on `interval` shows the binding: an interval outside
    /// the minutes..months mapping always does.
    #[must_use]
    pub fn shown_on(&self, interval: Timeframe) -> bool {
        let Some((unit, n)) = interval_unit(interval) else {
            return true;
        };
        let v = &self.visibility;
        let span = [v.minutes, v.hours, v.days, v.weeks, v.months][unit];
        match span {
            None => true,
            Some(Span::Off(_)) => false,
            Some(Span::Range([lo, hi])) => (lo..=hi).contains(&n),
        }
    }

    /// Shape and ranges, words lowered.
    fn parse(value: &Value) -> Result<Self, String> {
        // The path names the field serde's own message leaves out.
        let mut style: Self = serde_path_to_error::deserialize(value).map_err(|e| {
            match e.path().to_string().as_str() {
                "." => format!("style: {}", e.inner()),
                at => format!("style: {at}: {}", e.inner()),
            }
        })?;
        for (name, plot) in &mut style.plots {
            let at = format!("plots.{name}");
            word_opt(&mut plot.color, &format!("{at}.color"))?;
            words(plot.colors.as_mut(), &format!("{at}.colors"))?;
            if plot.width.is_some_and(|w| !(1..=4).contains(&w)) {
                return Err(format!("style: {at}.width: 1 to 4"));
            }
            if let Some(kind) = &plot.kind
                && !KINDS[..STYLES].contains(&kind.as_str())
            {
                return Err(format!("style: {at}.kind: {}", KINDS[..STYLES].join(" ")));
            }
            line_opt(&plot.line, &format!("{at}.line"))?;
        }
        for (k, fill) in style.fills.iter_mut().enumerate() {
            let Some(fill) = fill else { continue };
            words(fill.colors.as_mut(), &format!("fills[{k}].colors"))?;
            if fill.alpha.is_some_and(|a| !(0.0..=1.0).contains(&a)) {
                return Err(format!("style: fills[{k}].alpha: 0 to 1"));
            }
        }
        for (k, level) in style.levels.iter_mut().enumerate() {
            if let Some(level) = level {
                word_opt(&mut level.color, &format!("levels[{k}].color"))?;
                line_opt(&level.line, &format!("levels[{k}].line"))?;
            }
        }
        if style.precision.is_some_and(|p| p > 8) {
            return Err("style: precision: 0 to 8".into());
        }
        let v = &style.visibility;
        for (unit, span) in UNITS
            .iter()
            .zip([v.minutes, v.hours, v.days, v.weeks, v.months])
        {
            let (name, max) = *unit;
            match span {
                None | Some(Span::Off(false)) => {}
                Some(Span::Range([lo, hi])) if 1 <= lo && lo <= hi && hi <= max => {}
                _ => {
                    return Err(format!(
                        "style: visibility.{name}: [lo, hi] inside 1 to {max}, lo <= hi, or false"
                    ));
                }
            }
        }
        Ok(style)
    }
}

/// The Visibility tab's units and each one's top.
const UNITS: [(&str, u16); 5] = [
    ("minutes", 59),
    ("hours", 24),
    ("days", 366),
    ("weeks", 52),
    ("months", 12),
];

/// `interval` as an index into [`UNITS`] and a count: `N`m under an hour as
/// minutes, an hour multiple as hours, `Y` as 12 months.
fn interval_unit(interval: Timeframe) -> Option<(usize, u16)> {
    let (unit, n) = match interval {
        Timeframe::OneMinute => (BaseUnit::Minute, 1),
        Timeframe::FiveMinute => (BaseUnit::Minute, 5),
        Timeframe::FifteenMinute => (BaseUnit::Minute, 15),
        Timeframe::ThirtyMinute => (BaseUnit::Minute, 30),
        Timeframe::OneHour => (BaseUnit::Hour, 1),
        Timeframe::FourHour => (BaseUnit::Hour, 4),
        Timeframe::Daily => (BaseUnit::Day, 1),
        Timeframe::Weekly => (BaseUnit::Week, 1),
        Timeframe::Monthly => (BaseUnit::Month, 1),
        Timeframe::Yearly => (BaseUnit::Year, 1),
        Timeframe::Multi { count, unit } => (unit, count),
        _ => return None,
    };
    Some(match unit {
        BaseUnit::Minute if n < 60 => (0, n),
        BaseUnit::Minute if n % 60 == 0 => (1, n / 60),
        BaseUnit::Minute => return None,
        BaseUnit::Hour => (1, n),
        BaseUnit::Day => (2, n),
        BaseUnit::Week => (3, n),
        BaseUnit::Month => (4, n),
        BaseUnit::Year if n == 1 => (4, 12),
        _ => return None,
    })
}

/// A colour word lowered: `accent`, `up`, `down`, `#rrggbb` or `#rrggbbaa`.
fn word(given: &mut String, at: &str) -> Result<(), String> {
    let lower = given.to_ascii_lowercase();
    let hex = lower
        .strip_prefix('#')
        .is_some_and(|h| matches!(h.len(), 6 | 8) && h.bytes().all(|b| b.is_ascii_hexdigit()));
    if !(hex || matches!(lower.as_str(), "accent" | "up" | "down")) {
        return Err(format!(
            "style: {at}: {given}: accent, up, down, #rrggbb or #rrggbbaa"
        ));
    }
    *given = lower;
    Ok(())
}

fn line_opt(given: &Option<String>, at: &str) -> Result<(), String> {
    match given {
        Some(word) if !LINES.contains(&word.as_str()) => {
            Err(format!("style: {at}: {}", LINES.join(" ")))
        }
        _ => Ok(()),
    }
}

fn word_opt(given: &mut Option<String>, at: &str) -> Result<(), String> {
    given.as_mut().map_or(Ok(()), |w| word(w, at))
}

fn words(given: Option<&mut Vec<String>>, at: &str) -> Result<(), String> {
    for w in given.into_iter().flatten() {
        word(w, at)?;
    }
    Ok(())
}

/// The word the wire uses for a plot's kind.
#[must_use]
pub fn kind_word(kind: Kind) -> &'static str {
    match kind {
        Kind::Line => "line",
        Kind::LineBreaks => "line_breaks",
        Kind::Step => "step",
        Kind::StepBreaks => "step_breaks",
        Kind::StepDiamonds => "step_diamonds",
        Kind::Histogram => "histogram",
        Kind::Cross => "cross",
        Kind::Area => "area",
        Kind::AreaBreaks => "area_breaks",
        Kind::Columns => "columns",
        Kind::Circles => "circles",
    }
}

/// `style` against a built-in's plots, paints, fills and levels.
pub fn check_def(style: &Style, def: &Def) -> Result<(), String> {
    let plots: Vec<(&str, &str, usize, bool)> = def
        .plots
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let palette = def.paints.iter().find_map(|paint| match paint {
                Paint::Plot { plot, colors, .. } if *plot == i => Some(colors.len()),
                _ => None,
            });
            (p.name, kind_word(p.kind), palette.unwrap_or(0), false)
        })
        .collect();
    let fills: Vec<usize> = (0..def.fills.len())
        .map(|k| match def.fill_paint(k) {
            Some(Paint::Fill { colors, .. }) => colors.len(),
            _ => 1,
        })
        .collect();
    style.check(&plots, &fills, def.levels.len())
}

/// Each of `def`'s plots' width and visibility before a binding's `style`.
#[must_use]
pub fn plot_defaults(def: &Def) -> Vec<(u8, bool)> {
    def.plots.iter().map(|p| (p.width, p.visible)).collect()
}

/// `style` against a custom's manifest: its outputs, fills and levels.
pub fn check_manifest(style: &Style, manifest: &Manifest) -> Result<(), String> {
    let paints = manifest.paints();
    let outputs: Vec<_> = manifest.outputs().collect();
    let plots: Vec<(&str, &str, usize, bool)> = outputs
        .iter()
        .enumerate()
        .map(|(i, (name, plot))| {
            let palette = match paints.contains(&i) {
                true => plot.look().map_or(0, |l| l.colors.len()),
                false => 0,
            };
            let computed = plot.look().is_some_and(|l| l.computed);
            (name.as_ref(), plot.word(), palette, computed)
        })
        .collect();
    let fills: Vec<usize> = manifest
        .fills
        .iter()
        .map(|(_, f)| match f.computed {
            true => 0,
            false => f.colors.len().max(1),
        })
        .collect();
    style.check(&plots, &fills, manifest.levels().len())
}

/// `params` without the settings `def` takes, and those parsed. `def` `None`: a custom, whose manifest owns
/// any input named `source`, so only the other settings split. A def's own
/// `offset` param (alma, lsma) stays its param.
pub fn split(def: Option<&'static Def>, params: &Value) -> Result<(Value, Settings), String> {
    let Value::Object(given) = params else {
        return Ok((params.clone(), Settings::default()));
    };
    let mut rest = Map::new();
    let mut settings = Settings::default();
    for (key, value) in given {
        match key.as_str() {
            "source" if def.is_some() => {
                let def = def.expect("matched Some");
                if !reads_source(def) {
                    return Err(format!("{} reads no source", def.name));
                }
                settings.source = Some(source(value)?);
            }
            "calc" => settings.calc = Some(calc(value)?),
            "calc_closes" => {
                settings.calc_closes = Some(value.as_bool().ok_or("calc_closes: true or false")?);
            }
            "offset" if def.is_none_or(|d| !takes(d, "offset")) => {
                settings.offset = Some(
                    value
                        .as_i64()
                        .filter(|n| n.abs() <= OFFSET_MAX)
                        .map(|n| n as i32)
                        .ok_or("offset: bars, an integer from -500 to 500")?,
                );
            }
            "origin" => {
                settings.origin = Some(value.as_i64().ok_or("origin: UTC seconds, an integer")?);
            }
            "style" => settings.style = Some(Style::parse(value)?),
            _ => {
                rest.insert(key.clone(), value.clone());
            }
        }
    }
    Ok((Value::Object(rest), settings))
}

/// The def has its own param `key`.
fn takes(def: &Def, key: &str) -> bool {
    (def.defaults)().get(key).is_some()
}

fn source(value: &Value) -> Result<Src, String> {
    match value {
        Value::String(word) => Source::from_word(word)
            .map(Src::Field)
            .ok_or_else(|| SOURCE_REFUSAL.to_string()),
        Value::Object(o) if o.len() == 2 => match (
            o.get("binding").and_then(Value::as_str),
            o.get("plot").and_then(Value::as_str),
        ) {
            (Some(binding), Some(plot)) => Ok(Src::Plot {
                binding: binding.to_string(),
                plot: plot.to_string(),
            }),
            _ => Err(SOURCE_REFUSAL.to_string()),
        },
        _ => Err(SOURCE_REFUSAL.to_string()),
    }
}

fn calc(value: &Value) -> Result<Timeframe, String> {
    let word = value.as_str();
    word.and_then(Timeframe::from_word).ok_or_else(|| {
        format!(
            "calc {}: {INTERVAL_WORDS}",
            word.map_or_else(|| value.to_string(), str::to_string)
        )
    })
}

/// The def's legend prints a source word (`Legend::Text` that `Source::from_word` takes).
#[must_use]
pub fn reads_source(def: &Def) -> bool {
    def.legend
        .iter()
        .any(|l| matches!(l, Legend::Text(word) if Source::from_word(word).is_some()))
}

/// The `source` property: a bar field word or `{binding, plot}`. `format` is
/// the marker the window finds Source rows by; `x-titles` labels the words.
fn source_property(default: &str) -> Value {
    json!({
        "oneOf": [
            {"type": "string", "enum": Source::WORDS},
            {
                "type": "object",
                "properties": {"binding": {"type": "string"}, "plot": {"type": "string"}},
                "required": ["binding", "plot"],
                "additionalProperties": false,
            },
        ],
        "format": "source",
        "x-titles": Source::TITLES,
        "default": default,
        "description": "What the indicator reads: a bar field word, or {binding, plot}, a plot of another indicator on the same pane.",
    })
}

/// `calc`, `calc_closes`, `offset`, `origin` and `style` into `properties`; `style`'s `plots` keys are
/// `outputs`, and its `fills` and `levels` take `fills` and `levels` rows.
fn reserved_properties(
    properties: &mut Map<String, Value>,
    outputs: &[&str],
    fills: usize,
    levels: usize,
) {
    properties.insert(
        "calc".into(),
        json!({
            "type": "string",
            "title": "Timeframe",
            "x-group": "Calculation",
            "x-tooltip": "Click here to learn more",
            "description": format!("The calculation interval, computed on that series and shown on the chart's: {INTERVAL_WORDS}. Absent: the chart's."),
        }),
    );
    properties.insert(
        "calc_closes".into(),
        json!({
            "type": "boolean",
            "default": true,
            "title": "Wait for timeframe closes",
            "x-group": "Calculation",
            "description": "With calc: true shows the calculation series' closed values only, false its forming value too. Accepted without calc, then ignored.",
        }),
    );
    properties.entry("offset").or_insert_with(|| {
        json!({
            "type": "integer",
            "default": 0,
            "minimum": -OFFSET_MAX,
            "maximum": OFFSET_MAX,
            "title": "Offset",
            "description": "Bars to draw every plot later (positive) or earlier (negative).",
        })
    });
    properties.insert(
        "origin".into(),
        json!({
            "type": "integer",
            "description": "UTC seconds: compute from the first bar at or after it.",
        }),
    );
    properties.insert("style".into(), style_schema(outputs, fills, levels));
}

/// [`Style`] as a JSON Schema.
fn style_schema(outputs: &[&str], fills: usize, levels: usize) -> Value {
    let word = json!({"type": "string", "description": "accent, up, down, #rrggbb or #rrggbbaa, any case"});
    let flag = json!({"type": "boolean"});
    let plot = json!({
        "type": "object",
        "additionalProperties": false,
        "properties": {
            "visible": flag,
            "color": word,
            "colors": {"type": "array", "items": word, "description": "A painted output's palette, its length."},
            "width": {"type": "integer", "minimum": 1, "maximum": 4},
            "kind": {"type": "string", "enum": KINDS[..STYLES], "x-titles": KIND_TITLES, "description": "Only on a plot of one of these kinds."},
            "price_line": {"type": "boolean", "default": false, "description": "A line across the pane at the last value."},
            "line": {"type": "string", "enum": LINES, "default": "solid"},
        },
    });
    let rows = |row: Value, n: usize| json!({"type": "array", "maxItems": n, "items": {"oneOf": [row, {"type": "null"}]}});
    let span = |max: u16| {
        json!({"oneOf": [
            {"type": "array", "minItems": 2, "maxItems": 2, "items": {"type": "integer", "minimum": 1, "maximum": max}},
            {"const": false},
        ]})
    };
    json!({
        "type": "object",
        "additionalProperties": false,
        "description": "The binding's look: Style and Visibility. Never recomputes. Every key optional.",
        "properties": {
            "plots": {
                "type": "object",
                "additionalProperties": false,
                "properties": outputs.iter().map(|name| ((*name).to_string(), plot.clone())).collect::<Map<_, _>>(),
            },
            "fills": rows(json!({
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "visible": flag,
                    "colors": {"type": "array", "items": word},
                    "alpha": {"type": "number", "minimum": 0, "maximum": 1},
                },
            }), fills),
            "levels": rows(json!({
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "visible": flag,
                    "color": word,
                    "line": {"type": "string", "enum": LINES},
                    "value": {"type": "number", "description": "Moves the level off the definition's value."},
                },
            }), levels),
            "show": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "values": flag,
                    "inputs": flag,
                    "scale_labels": flag,
                    "lines": flag,
                    "boxes": flag,
                    "labels": flag,
                    "tables": flag,
                },
            },
            "precision": {"type": "integer", "minimum": 0, "maximum": 8},
            "visibility": {
                "type": "object",
                "additionalProperties": false,
                "description": "Per unit the interval counts shown on, [lo, hi], or false for none. Absent: all.",
                "properties": UNITS.iter().map(|&(name, max)| (name.to_string(), span(max))).collect::<Map<_, _>>(),
            },
        },
    })
}

/// The def's schema plus the settings it takes. The def's `x-settings`, per
/// setting the def-specific dialect keys (`x-group`, `x-tooltip`, `title`), are laid
/// over the served settings and not served themselves.
#[must_use]
pub fn schema(def: &'static Def) -> Value {
    let mut schema = (def.schema)();
    let Some(object) = schema.as_object_mut() else {
        return schema;
    };
    let own_order = object.get("x-order").is_some();
    let overlay = object.remove("x-settings");
    let Some(properties) = object
        .entry("properties")
        .or_insert_with(|| json!({}))
        .as_object_mut()
    else {
        return schema;
    };
    let mut order: Vec<String> = properties.keys().cloned().collect();
    if reads_source(def) {
        let mut source = source_property(def.source.word());
        source["title"] = json!("Source");
        properties.insert("source".into(), source);
        order.push("source".into());
    }
    let outputs: Vec<&str> = def.plots.iter().map(|p| p.name).collect();
    reserved_properties(properties, &outputs, def.fills.len(), def.levels.len());
    for (key, keys) in overlay.iter().filter_map(Value::as_object).flatten() {
        if let (Some(property), Some(keys)) = (
            properties.get_mut(key).and_then(Value::as_object_mut),
            keys.as_object(),
        ) {
            property.extend(keys.clone());
        }
    }
    if !own_order {
        for key in ["offset", "calc", "calc_closes"] {
            if !order.iter().any(|k| k == key) {
                order.push(key.into());
            }
        }
        schema["x-order"] = json!(order);
    }
    schema
}

/// A custom's schema off its manifest: one property per input, then the
/// settings every indicator takes; `x-order` is the inputs' order, then the
/// settings every indicator shows.
#[must_use]
pub fn custom_schema(manifest: &Manifest) -> Value {
    let mut properties = Map::new();
    for (name, input) in &manifest.inputs {
        let mut property = match &input.kind {
            InputKind::Int { default, min, max } => bounded(
                "integer",
                json!(default),
                min.map(Value::from),
                max.map(Value::from),
            ),
            InputKind::Float { default, min, max } => bounded(
                "number",
                json!(default),
                min.map(Value::from),
                max.map(Value::from),
            ),
            InputKind::Bool { default } => json!({"type": "boolean", "default": default}),
            InputKind::Choice { default, options } => {
                json!({"type": "string", "enum": options, "default": default})
            }
            InputKind::Source { default } => source_property(default),
            InputKind::Anchor { default, at: None } => {
                json!({"type": "string", "enum": Period::WORDS, "default": default})
            }
            InputKind::Anchor {
                default,
                at: Some(at),
            } => {
                let words: Vec<&str> = Period::WORDS.iter().copied().chain(["time"]).collect();
                json!({"type": "string", "enum": words, "default": default, "description": format!("time: one period from the bar at input {at}")})
            }
            InputKind::Text { default } => json!({"type": "string", "default": default}),
            InputKind::Color { default } => text_property("color", default),
            InputKind::Session { default } => text_property("session", default),
            InputKind::Interval { default } => text_property("interval", default),
            InputKind::Symbol { default } => text_property("symbol", default),
            InputKind::Time { default } => optional(
                "integer",
                "timestamp",
                default.map(Value::from),
                "UTC milliseconds",
            ),
            InputKind::Price { default } => {
                optional("number", "price", default.map(Value::from), "A price")
            }
        };
        let d = &input.dialog;
        for (key, text) in [
            ("title", &d.title),
            ("x-tooltip", &d.tooltip),
            ("x-group", &d.group),
            ("x-inline", &d.inline),
            ("x-active", &d.active),
        ] {
            if let Some(text) = text {
                property[key] = json!(text);
            }
        }
        if d.confirm {
            property["x-confirm"] = json!(true);
        }
        properties.insert(name.clone(), property);
    }
    let outputs: Vec<_> = manifest.outputs().map(|(name, _)| name).collect();
    let outputs: Vec<&str> = outputs.iter().map(AsRef::as_ref).collect();
    reserved_properties(
        &mut properties,
        &outputs,
        manifest.fills.len(),
        manifest.levels().len(),
    );
    let order: Vec<&str> = manifest
        .inputs
        .iter()
        .map(|(name, _)| name.as_str())
        .chain(["offset", "calc", "calc_closes"])
        .collect();
    json!({"type": "object", "properties": properties, "x-order": order})
}

/// A string input whose `format` names the control that draws it.
fn text_property(format: &str, default: &str) -> Value {
    json!({"type": "string", "format": format, "default": default})
}

/// A time or price input: `format` names its control (a timestamp's date and
/// time, a price's field stepping by the instrument's tick); no `default` where
/// a `confirm` input has none.
fn optional(kind: &str, format: &str, default: Option<Value>, words: &str) -> Value {
    let mut property = json!({"type": kind, "format": format, "description": words});
    if let Some(default) = default {
        property["default"] = default;
    }
    property
}

pub(crate) fn bounded(kind: &str, default: Value, min: Option<Value>, max: Option<Value>) -> Value {
    let mut property = json!({"type": kind, "default": default});
    if let Some(min) = min {
        property["minimum"] = min;
    }
    if let Some(max) = max {
        property["maximum"] = max;
    }
    property
}

/// `given` over the def's defaults, as `make` reads it: a binding that names
/// a default and one that leaves it out key alike, and `{}` or `null` bind.
#[must_use]
pub fn filled(def: &Def, given: Value) -> Value {
    match ((def.defaults)(), given) {
        (Value::Object(mut out), Value::Object(given)) => {
            out.extend(given);
            Value::Object(out)
        }
        (defaults @ Value::Object(_), Value::Null) => defaults,
        (_, given) => given,
    }
}

/// `split` and the style's [`check_def`], then the def's schema and `make` over
/// the rest filled with the def's defaults: against its JSON schema first, then
/// by a dry run of `make`. The error is the schema or serde message.
pub fn validate(def: &'static Def, params: &Value) -> Result<(), String> {
    static VALIDATORS: OnceLock<Mutex<HashMap<&'static str, Arc<jsonschema::Validator>>>> =
        OnceLock::new();
    let (rest, settings) = split(Some(def), params)?;
    if let Some(style) = &settings.style {
        check_def(style, def)?;
    }
    let validator = {
        let mut cache = VALIDATORS
            .get_or_init(Mutex::default)
            .lock()
            .expect("validator cache lock");
        if let Some(v) = cache.get(def.name) {
            Arc::clone(v)
        } else {
            let v = Arc::new(
                jsonschema::validator_for(&(def.schema)())
                    .map_err(|e| format!("`{}` schema is invalid: {e}", def.name))?,
            );
            cache.insert(def.name, Arc::clone(&v));
            v
        }
    };
    let rest = filled(def, rest);
    if let Some(err) = validator.iter_errors(&rest).next() {
        return Err(format!("{err} (at `{}`)", err.instance_path()));
    }
    (def.make)(&rest).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use taji_indicators::defs::by_name;

    fn def(name: &str) -> &'static Def {
        by_name(name).unwrap()
    }

    #[test]
    fn a_source_word_splits_off_the_rest() {
        let (rest, s) = split(Some(def("ema")), &json!({"period": 9, "source": "hl2"})).unwrap();
        assert_eq!(rest, json!({"period": 9}));
        assert_eq!(s.source, Some(Src::Field(Source::Hl2)));
        assert_eq!((s.calc, s.origin), (None, None));
    }

    #[test]
    fn a_plot_source_splits() {
        let (rest, s) = split(
            Some(def("ema")),
            &json!({"source": {"binding": "x", "plot": "obv"}}),
        )
        .unwrap();
        assert_eq!(rest, json!({}));
        assert_eq!(
            s.source,
            Some(Src::Plot {
                binding: "x".into(),
                plot: "obv".into()
            })
        );
    }

    #[test]
    fn calc_and_origin_split() {
        let (rest, s) = split(
            Some(def("ema")),
            &json!({"calc": "1h", "origin": 1_700_000_000}),
        )
        .unwrap();
        assert_eq!(rest, json!({}));
        assert_eq!(s.calc, Timeframe::from_word("1h"));
        assert_eq!(s.origin, Some(1_700_000_000));
    }

    #[test]
    fn split_refuses_with_the_message() {
        let err = |d, v| split(d, &v).unwrap_err();
        assert_eq!(
            err(Some(def("ichimoku")), json!({"source": "close"})),
            "ichimoku reads no source"
        );
        assert_eq!(
            err(Some(def("ema")), json!({"source": "hlc"})),
            SOURCE_REFUSAL
        );
        assert_eq!(
            err(Some(def("ema")), json!({"source": {"binding": "x"}})),
            SOURCE_REFUSAL
        );
        assert_eq!(
            err(Some(def("ema")), json!({"calc": "7x"})),
            format!("calc 7x: {INTERVAL_WORDS}")
        );
        assert_eq!(
            err(Some(def("ema")), json!({"origin": "a"})),
            "origin: UTC seconds, an integer"
        );
    }

    #[test]
    fn bars_is_no_setting_and_validate_refuses_it() {
        let params = json!({"period": 20, "bars": "chart"});
        let (rest, _) = split(Some(def("ema")), &params).unwrap();
        assert_eq!(rest, params);
        let err = validate(def("ema"), &params).unwrap_err();
        assert!(err.contains("bars"), "{err}");
    }

    #[test]
    fn a_custom_keeps_its_own_source() {
        let (rest, s) = split(None, &json!({"source": "close", "calc": "1h"})).unwrap();
        assert_eq!(rest, json!({"source": "close"}));
        assert_eq!(s.source, None);
        assert!(s.calc.is_some());
    }

    #[test]
    fn exactly_the_defs_that_print_a_source_read_one() {
        assert!(reads_source(def("ema")));
        assert!(reads_source(def("vwap")));
        assert!(!reads_source(def("ichimoku")));
    }

    #[test]
    fn the_schema_carries_the_settings_the_def_takes() {
        let ema = schema(def("ema"));
        for key in RESERVED {
            assert!(ema["properties"][key].is_object(), "{key}");
        }
        assert_eq!(ema["properties"]["source"]["default"], json!("close"));
        assert!(
            ema["required"]
                .as_array()
                .unwrap()
                .iter()
                .all(|k| !RESERVED.contains(&k.as_str().unwrap()))
        );
        let ichimoku = schema(def("ichimoku"));
        assert!(ichimoku["properties"]["source"].is_null());
        assert!(ichimoku["properties"]["calc"].is_object());
    }

    #[test]
    fn a_style_schema_lists_the_outputs_and_checks_a_style() {
        let macd = schema(def("macd"));
        let style = &macd["properties"]["style"];
        let plots: Vec<_> = style["properties"]["plots"]["properties"]
            .as_object()
            .unwrap()
            .keys()
            .collect();
        assert_eq!(plots, ["hist", "macd", "signal"]);
        let validator = jsonschema::validator_for(style).unwrap();
        let fine = json!({
            "plots": {"hist": {"colors": ["up", "down", "#ABCDEF", "#abcdef80"], "width": 3}, "macd": {"kind": "step_breaks", "price_line": true, "line": "dotted"}},
            "fills": [],
            "levels": [{"visible": false, "line": "dashed", "value": -1.5}],
            "show": {"values": false},
            "precision": 2,
            "visibility": {"days": [2, 366], "minutes": false},
        });
        assert!(validator.is_valid(&fine), "{fine}");
        for bad in [
            json!({"plots": {"nope": {}}}),
            json!({"plots": {"macd": {"width": 5}}}),
            json!({"plots": {"macd": {"kind": "bars"}}}),
            json!({"plots": {"macd": {"line": "wavy"}}}),
            json!({"plots": {"macd": {"price_line": 1}}}),
            json!({"levels": [{"value": "high"}]}),
            json!({"precision": 9}),
            json!({"visibility": {"hours": [1, 25]}}),
            json!({"visibility": {"days": true}}),
            json!({"fills": [null, null]}),
        ] {
            assert!(!validator.is_valid(&bad), "{bad}");
        }
    }

    #[test]
    fn a_custom_schema_is_built_from_its_manifest() {
        let manifest: Manifest = serde_json::from_value(json!({
            "name": "X",
            "pane": "own",
            "inputs": [
                ["n", {"kind": "int", "default": 5, "min": 1, "max": 50}],
                ["k", {"kind": "float", "default": 2.0}],
                ["on", {"kind": "bool", "default": true}],
                ["mode", {"kind": "choice", "default": "a", "options": ["a", "b"]}],
                ["src", {"kind": "source", "default": "hl2"}],
                ["per", {"kind": "anchor", "default": "session"}],
            ],
            "plots": [["v", {"kind": "line"}], ["levels", {"kind": "levels", "values": [0.0]}]],
        }))
        .unwrap();
        let custom = custom_schema(&manifest);
        let p = &custom["properties"];
        assert_eq!(
            p["n"],
            json!({"type": "integer", "default": 5, "minimum": 1, "maximum": 50})
        );
        assert_eq!(p["k"], json!({"type": "number", "default": 2.0}));
        assert_eq!(p["on"], json!({"type": "boolean", "default": true}));
        assert_eq!(
            p["mode"],
            json!({"type": "string", "enum": ["a", "b"], "default": "a"})
        );
        assert_eq!(p["src"]["format"], "source");
        assert_eq!(p["src"]["default"], "hl2");
        assert_eq!(
            p["per"]["enum"].as_array().map(Vec::len),
            Some(Period::WORDS.len())
        );
        for key in ["calc", "calc_closes", "offset", "origin", "style"] {
            assert!(p[key].is_object(), "{key}");
        }
        assert_eq!(
            custom["x-order"],
            json!([
                "n",
                "k",
                "on",
                "mode",
                "src",
                "per",
                "offset",
                "calc",
                "calc_closes"
            ])
        );
        let plots = p["style"]["properties"]["plots"]["properties"]
            .as_object()
            .unwrap();
        assert_eq!(plots.keys().collect::<Vec<_>>(), ["v"]);
        assert_eq!(
            schema(def("ema"))["properties"]["source"]["format"],
            "source"
        );
    }

    #[test]
    fn a_custom_serves_the_dialect_from_its_options_and_new_kinds() {
        let manifest: Manifest = serde_json::from_value(json!({
            "name": "X",
            "pane": "own",
            "inputs": [
                ["on", {"kind": "bool", "default": true, "title": "Show", "group": "Look", "tooltip": "Draws it."}],
                ["label", {"kind": "text", "default": "hi", "title": "Label", "group": "Look", "inline": "row", "active": "on"}],
                ["hue", {"kind": "color", "default": "#ff0000", "group": "Look", "inline": "row"}],
                ["hours", {"kind": "session", "default": "0930-1600"}],
                ["tf", {"kind": "interval", "default": "1h", "title": "Timeframe"}],
                ["sym", {"kind": "symbol", "default": "SPY"}],
            ],
            "plots": [["v", {"kind": "line"}]],
        }))
        .unwrap();
        let custom = custom_schema(&manifest);
        let p = &custom["properties"];
        assert_eq!(
            p["on"],
            json!({"type": "boolean", "default": true, "title": "Show", "x-group": "Look", "x-tooltip": "Draws it."})
        );
        assert_eq!(
            p["label"],
            json!({"type": "string", "default": "hi", "title": "Label", "x-group": "Look", "x-inline": "row", "x-active": "on"})
        );
        assert_eq!(
            p["hue"],
            json!({"type": "string", "format": "color", "default": "#ff0000", "x-group": "Look", "x-inline": "row"})
        );
        assert_eq!(
            p["hours"],
            json!({"type": "string", "format": "session", "default": "0930-1600"})
        );
        assert_eq!(
            p["tf"],
            json!({"type": "string", "format": "interval", "default": "1h", "title": "Timeframe"})
        );
        assert_eq!(
            p["sym"],
            json!({"type": "string", "format": "symbol", "default": "SPY"})
        );
        assert_eq!(
            custom["x-order"],
            json!([
                "on",
                "label",
                "hue",
                "hours",
                "tf",
                "sym",
                "offset",
                "calc",
                "calc_closes"
            ])
        );
        assert_dialect("X", &custom);
    }

    /// An `input.time` (UNIX ms) and an `input.price` with `confirm`:
    /// a confirm input with no default serves none.
    #[test]
    fn a_custom_serves_time_price_and_confirm() {
        let manifest: Manifest = serde_json::from_value(json!({
            "name": "X", "pane": "price", "plots": [["v", {"kind": "line"}]],
            "inputs": [
                ["start", {"kind": "time", "confirm": true, "title": "Start", "inline": "p"}],
                ["level", {"kind": "price", "confirm": true, "inline": "p"}],
                ["since", {"kind": "time", "default": 1_700_000_000_000_i64}],
                ["stop", {"kind": "price", "default": 99.5}],
                ["anchor", {"kind": "anchor", "default": "time", "at": "start"}],
            ],
        }))
        .unwrap();
        let custom = custom_schema(&manifest);
        let p = &custom["properties"];
        assert_eq!(
            p["start"],
            json!({"type": "integer", "format": "timestamp", "description": "UTC milliseconds", "title": "Start", "x-inline": "p", "x-confirm": true})
        );
        assert_eq!(
            p["level"],
            json!({"type": "number", "format": "price", "description": "A price", "x-inline": "p", "x-confirm": true})
        );
        assert_eq!(p["since"]["default"], 1_700_000_000_000_i64);
        assert_eq!(p["stop"]["default"], 99.5);
        assert_eq!(p["anchor"]["enum"][7], "time");
        assert_dialect("X", &custom);
    }

    /// `manifest.rs` keeps its own interval grammar (its wasm build cannot take `taji-types`): it must read what `Timeframe` reads.
    #[test]
    fn a_manifests_interval_words_are_timeframes() {
        let mut manifest: Manifest = serde_json::from_value(json!({
            "name": "X", "pane": "own", "plots": [],
            "inputs": [["tf", {"kind": "interval", "default": "1h"}]],
        }))
        .unwrap();
        let mut ok = |word: &str| {
            manifest.inputs[0].1.kind = InputKind::Interval {
                default: word.into(),
            };
            manifest.check().is_ok()
        };
        let mut words: Vec<String> = [
            "", "7", "01m", "+5m", "5 m", "m", "h", "1", "S", "T", "R", "5s", "5T", "5R",
        ]
        .map(String::from)
        .into();
        for suffix in ["", "s", "m", "h", "D", "W", "M", "Y", "d", "H"] {
            words.push(suffix.into());
            words.extend((0..1500).map(|n| format!("{n}{suffix}")));
        }
        for word in words {
            assert_eq!(
                ok(&word),
                taji_types::Timeframe::from_word(&word).is_some(),
                "{word:?}"
            );
        }
    }

    #[test]
    fn a_zero_plot_custom_style_has_no_plots_keys() {
        let manifest = Manifest {
            name: "X".into(),
            pane: taji_indicators::manifest::ManifestPane::Own,
            inputs: vec![],
            data: vec![],
            computed: false,
            plots: vec![],
            fills: vec![],
            max_lines: 50,
            max_labels: 50,
            max_boxes: 50,
            max_polylines: 50,
        };
        let style = &custom_schema(&manifest)["properties"]["style"];
        assert_eq!(style["properties"]["plots"]["properties"], json!({}));
    }

    #[test]
    fn validate_accepts_the_defaults() {
        let ema = def("ema");
        assert_eq!(validate(ema, &(ema.defaults)()), Ok(()));
    }

    #[test]
    fn validate_accepts_each_setting() {
        let ema = def("ema");
        let mut params = (ema.defaults)();
        params["source"] = json!("hl2");
        params["calc"] = json!("1h");
        params["origin"] = json!(1_700_000_000);
        assert_eq!(validate(ema, &params), Ok(()));
    }

    #[test]
    fn validate_refuses_an_unknown_key() {
        let err = validate(def("ema"), &json!({"period": 20, "nope": 1})).unwrap_err();
        assert!(err.contains("nope"), "{err}");
    }

    #[test]
    fn validate_refuses_a_schema_violation() {
        let err = validate(def("ema"), &json!({"period": 0})).unwrap_err();
        assert!(err.contains("period"), "{err}");
    }

    #[test]
    fn offset_and_calc_closes_split_and_refuse() {
        let (rest, s) = split(
            Some(def("ema")),
            &json!({"period": 9, "offset": -3, "calc_closes": false}),
        )
        .unwrap();
        assert_eq!(rest, json!({"period": 9}));
        assert_eq!((s.offset, s.calc_closes), (Some(-3), Some(false)));
        let (rest, s) = split(None, &json!({"offset": 500, "calc_closes": true})).unwrap();
        assert_eq!(rest, json!({}));
        assert_eq!((s.offset, s.calc_closes), (Some(500), Some(true)));
        let err = |v| split(Some(def("ema")), &v).unwrap_err();
        assert_eq!(
            err(json!({"offset": 501})),
            "offset: bars, an integer from -500 to 500"
        );
        assert_eq!(
            err(json!({"offset": 1.5})),
            "offset: bars, an integer from -500 to 500"
        );
        assert_eq!(err(json!({"calc_closes": 1})), "calc_closes: true or false");
    }

    #[test]
    fn a_defs_own_offset_param_stays_its_param() {
        for name in ["alma", "lsma"] {
            let params = json!({"offset": 0.5});
            let (rest, s) = split(Some(def(name)), &params).unwrap();
            assert_eq!(rest, params, "{name}");
            assert_eq!(s.offset, None, "{name}");
            let schema = schema(def(name));
            let offset = &schema["properties"]["offset"];
            assert_eq!(offset["title"], "Offset", "{name}");
            assert!(
                offset["description"].is_null(),
                "{name}: not the reserved one"
            );
            let order = schema["x-order"].as_array().unwrap();
            assert_eq!(order.iter().filter(|k| *k == "offset").count(), 1, "{name}");
        }
    }

    #[test]
    fn the_dialect_titles_the_reserved_properties_and_orders_them() {
        let ema = schema(def("ema"));
        let title = |key: &str| {
            ema["properties"][key]["title"]
                .as_str()
                .unwrap()
                .to_string()
        };
        assert_eq!(title("source"), "Source");
        assert_eq!(title("calc"), "Timeframe");
        assert_eq!(title("calc_closes"), "Wait for timeframe closes");
        assert_eq!(title("offset"), "Offset");
        assert_eq!(
            ema["x-order"],
            json!([
                "period",
                "source",
                "offset",
                "ma_type",
                "ma_length",
                "bb_mult",
                "calc",
                "calc_closes"
            ])
        );
        assert_eq!(ema["properties"]["calc_closes"]["default"], json!(true));
        assert_eq!(
            schema(def("ichimoku"))["x-order"]
                .as_array()
                .unwrap()
                .first(),
            Some(&json!("conversion_length"))
        );
    }

    #[test]
    fn a_compiled_validator_accepts_the_x_keys() {
        let schema = json!({
            "type": "object",
            "x-order": ["mode", "length"],
            "properties": {
                "mode": {
                    "type": "string",
                    "enum": ["a", "b"],
                    "x-titles": ["Alpha", "Beta"],
                    "title": "Mode",
                    "x-tooltip": "Which.",
                    "x-group": "Inputs",
                    "x-inline": "row",
                },
                "length": {"type": "integer", "x-inline": "row"},
            },
        });
        let validator = jsonschema::validator_for(&schema).expect("x- keys compile");
        assert!(validator.is_valid(&json!({"mode": "a", "length": 3})));
        assert!(!validator.is_valid(&json!({"mode": "c"})));
    }

    /// The dialect's well-formedness over one served schema.
    fn assert_dialect(name: &str, schema: &Value) {
        let properties = schema["properties"].as_object().unwrap();
        let order: Vec<&str> = schema["x-order"]
            .as_array()
            .unwrap_or_else(|| panic!("{} has no x-order", name))
            .iter()
            .map(|k| k.as_str().unwrap())
            .collect();
        for key in &order {
            assert!(properties.contains_key(*key), "{}: {key}", name);
            assert!(!["origin", "style"].contains(key), "{}: {key}", name);
        }
        let mut seen = std::collections::HashSet::new();
        assert!(order.iter().all(|k| seen.insert(*k)), "{}: repeat", name);
        assert!(schema.get("x-settings").is_none(), "{}", name);
        let mut inline: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (key, property) in properties {
            // A source's words are its `oneOf`'s string branch.
            let options = if property["format"] == "source" {
                &property["oneOf"][0]["enum"]
            } else {
                &property["enum"]
            };
            if let (Some(titles), Some(options)) = (
                property.get("x-titles").and_then(Value::as_array),
                options.as_array(),
            ) {
                assert_eq!(titles.len(), options.len(), "{}: {key}", name);
            } else {
                assert!(property.get("x-titles").is_none(), "{}: {key}", name);
            }
            match property.get("x-active") {
                None => {}
                Some(Value::String(by)) => assert_eq!(
                    properties.get(by).map(|p| &p["type"]),
                    Some(&json!("boolean")),
                    "{}: {key} x-active",
                    name
                ),
                Some(Value::Object(on)) => {
                    assert_eq!(on.len(), 1, "{}: {key} x-active", name);
                    for (by, words) in on {
                        let options = properties.get(by).and_then(|p| p["enum"].as_array());
                        let words = words.as_array().filter(|w| !w.is_empty());
                        assert!(
                            matches!((options, words), (Some(o), Some(w)) if w.iter().all(|x| o.contains(x))),
                            "{}: {key} x-active",
                            name
                        );
                    }
                }
                Some(_) => panic!("{}: {key} x-active", name),
            }
            if let Some(id) = property.get("x-inline").and_then(Value::as_str) {
                let at = order.iter().position(|k| k == key);
                inline.entry(id).or_default().push(at.unwrap_or(usize::MAX));
            }
        }
        for (id, mut at) in inline {
            at.sort_unstable();
            assert!(
                at.iter().all(|&i| i != usize::MAX),
                "{}: {id} unordered",
                name
            );
            assert!(
                at.windows(2).all(|w| w[1] == w[0] + 1),
                "{}: {id} split",
                name
            );
        }
    }

    #[test]
    fn every_served_schema_is_a_well_formed_dialect() {
        for def in taji_indicators::defs::DEFS {
            assert_dialect(def.name, &schema(def));
        }
    }

    #[test]
    fn plot_defaults_serve_the_defs_widths() {
        let widths =
            |name: &str| -> Vec<u8> { plot_defaults(def(name)).iter().map(|d| d.0).collect() };
        assert_eq!(widths("median"), [3, 1, 1, 1]);
        assert_eq!(widths("ma_cross"), [1, 1, 4]);
    }

    #[test]
    fn every_x_settings_key_is_a_served_setting_holding_group_tooltip_or_title() {
        for def in taji_indicators::defs::DEFS {
            let own = (def.schema)();
            let Some(overlay) = own.get("x-settings") else {
                continue;
            };
            let served = schema(def);
            for (key, keys) in overlay.as_object().expect("an object") {
                assert!(RESERVED.contains(&key.as_str()), "{}: {key}", def.name);
                assert!(served["properties"][key].is_object(), "{}: {key}", def.name);
                for k in keys.as_object().expect("an object").keys() {
                    assert!(
                        ["x-group", "x-tooltip", "title"].contains(&k.as_str()),
                        "{}: {key}.{k}",
                        def.name
                    );
                }
            }
        }
    }

    #[test]
    fn empty_and_null_params_validate_for_every_built_in() {
        for def in taji_indicators::defs::DEFS {
            for params in [json!({}), Value::Null] {
                assert_eq!(validate(def, &params), Ok(()), "{} {params}", def.name);
            }
        }
        let err = validate(def("ema"), &json!({"period": "x"})).unwrap_err();
        assert!(err.contains("period"), "{err}");
    }

    #[test]
    fn empty_and_null_params_key_alike() {
        for def in taji_indicators::defs::DEFS {
            let key = |params: Value| {
                let (rest, settings) = split(Some(def), &params).unwrap();
                (filled(def, rest), settings)
            };
            assert_eq!(key(json!({})), key(Value::Null), "{}", def.name);
        }
    }

    fn style_err(params: Value) -> String {
        split(Some(def("macd")), &json!({ "style": params })).unwrap_err()
    }

    #[test]
    fn style_splits_off_lowered_for_built_ins_and_customs() {
        let given =
            json!({"period": 9, "style": {"plots": {"ema": {"color": "#AABBCC", "width": 2}}}});
        let (rest, s) = split(Some(def("ema")), &given).unwrap();
        assert_eq!(rest, json!({"period": 9}));
        let plot = &s.style.unwrap().plots["ema"];
        assert_eq!(
            (plot.color.as_deref(), plot.width),
            (Some("#aabbcc"), Some(2))
        );
        let (rest, s) = split(None, &json!({"length": 3, "style": {"precision": 2}})).unwrap();
        assert_eq!(rest, json!({"length": 3}));
        assert_eq!(s.style.unwrap().precision, Some(2));
    }

    #[test]
    fn style_takes_every_plot_style_word_and_alpha_colours() {
        for kind in &KINDS[..STYLES] {
            let style =
                json!({"plots": {"macd": {"kind": kind, "price_line": true, "line": "dashed"}}});
            let (_, s) = split(Some(def("macd")), &json!({"style": style})).unwrap();
            let plot = &s.style.unwrap().plots["macd"];
            assert_eq!(
                (plot.kind.as_deref(), plot.price_line, plot.line.as_deref()),
                (Some(*kind), Some(true), Some("dashed"))
            );
        }
        let style = json!({
            "plots": {"macd": {"color": "#AABBCC80"}},
            "fills": [{"colors": ["#00E676E6", "#E040FBE6"]}],
            "levels": [{"color": "#787B8680", "value": 55.5, "line": "dotted"}],
        });
        let (_, s) = split(Some(def("macd")), &json!({"style": style})).unwrap();
        let s = s.style.unwrap();
        assert_eq!(s.plots["macd"].color.as_deref(), Some("#aabbcc80"));
        assert_eq!(
            s.fills[0].as_ref().unwrap().colors,
            Some(vec!["#00e676e6".into(), "#e040fbe6".into()])
        );
        let level = s.levels[0].as_ref().unwrap();
        assert_eq!(
            (level.color.as_deref(), level.value, level.line.as_deref()),
            (Some("#787b8680"), Some(55.5), Some("dotted"))
        );
    }

    #[test]
    fn the_style_schema_titles_each_plot_style() {
        let style = &schema(def("macd"))["properties"]["style"];
        let kind = &style["properties"]["plots"]["properties"]["macd"]["properties"]["kind"];
        let (words, titles) = (
            kind["enum"].as_array().unwrap(),
            kind["x-titles"].as_array().unwrap(),
        );
        assert_eq!(words.len(), 11);
        assert_eq!(
            (&words[1], &titles[1]),
            (&json!("line_breaks"), &json!("Line with breaks"))
        );
        assert_eq!(
            (&words[4], &titles[4]),
            (&json!("step_diamonds"), &json!("Step line with diamonds"))
        );
        assert_eq!(titles.len(), words.len());
    }

    #[test]
    fn split_refuses_each_style_range() {
        let cases = [
            (
                json!({"plots": {"macd": {"color": "teal"}}}),
                "plots.macd.color",
            ),
            (
                json!({"plots": {"macd": {"width": 5}}}),
                "plots.macd.width: 1 to 4",
            ),
            (
                json!({"plots": {"macd": {"width": 0}}}),
                "plots.macd.width: 1 to 4",
            ),
            (
                json!({"plots": {"macd": {"kind": "bars"}}}),
                "plots.macd.kind",
            ),
            (
                json!({"plots": {"macd": {"line": "wavy"}}}),
                "plots.macd.line: solid dashed dotted",
            ),
            (
                json!({"plots": {"macd": {"price_line": "yes"}}}),
                "plots.macd.price_line",
            ),
            (
                json!({"levels": [{"line": "wavy"}]}),
                "levels[0].line: solid dashed dotted",
            ),
            (json!({"levels": [{"value": "high"}]}), "levels[0].value"),
            (json!({"levels": [{"color": "#12345"}]}), "levels[0].color"),
            (
                json!({"fills": [{"colors": ["#00E676E"]}]}),
                "fills[0].colors",
            ),
            (json!({"precision": 9}), "precision: 0 to 8"),
            (json!({"fills": [{"alpha": 1.5}]}), "fills[0].alpha: 0 to 1"),
            (
                json!({"visibility": {"minutes": [1, 60]}}),
                "visibility.minutes",
            ),
            (
                json!({"visibility": {"hours": [0, 24]}}),
                "visibility.hours",
            ),
            (json!({"visibility": {"days": [1, 367]}}), "visibility.days"),
            (
                json!({"visibility": {"weeks": [1, 53]}}),
                "visibility.weeks",
            ),
            (
                json!({"visibility": {"months": [1, 13]}}),
                "visibility.months",
            ),
            (json!({"visibility": {"days": [5, 2]}}), "visibility.days"),
            (json!({"visibility": {"days": true}}), "visibility.days"),
            (json!({"nope": 1}), "nope"),
        ];
        for (style, want) in cases {
            let err = style_err(style.clone());
            assert!(
                err.starts_with("style: ") && err.contains(want),
                "{style}: {err}"
            );
        }
    }

    #[test]
    fn a_customs_own_kinds_keep_their_kind_and_its_fills_take_style_rows() {
        let manifest: Manifest = serde_json::from_value(json!({
            "name": "K", "pane": "price", "inputs": [],
            "plots": [
                ["v", {"kind": "line", "colors": ["#ffffff", "#000000"]}],
                ["ha", {"kind": "candle", "colors": ["#26a69a", "#ef5350"]}],
                ["c", {"kind": "char", "char": "x", "at": "above"}],
            ],
            "fills": [["f", {"a": "v", "b": 0, "colors": ["#ffffff", "#000000"]}], ["g", {"a": "v", "b": 1}]],
        }))
        .unwrap();
        let check =
            |style: Value| check_manifest(&serde_json::from_value(style).unwrap(), &manifest);
        check(json!({"plots": {"v": {"colors": ["up", "down"], "kind": "step"}, "ha.open": {"colors": ["up", "down"]}}})).unwrap();
        check(json!({"fills": [{"colors": ["up", "down"], "alpha": 0.5}, {"colors": ["up"]}]}))
            .unwrap();
        for (style, want) in [
            (
                json!({"plots": {"c": {"kind": "line"}}}),
                "style: plots.c.kind: a char keeps its kind",
            ),
            (
                json!({"plots": {"ha.close": {"kind": "line"}}}),
                "style: plots.ha.close.kind: a candle keeps its kind",
            ),
            (
                json!({"plots": {"ha.close": {"colors": ["up"]}}}),
                "style: plots.ha.close.colors: ha.close is not painted",
            ),
            (
                json!({"fills": [{"colors": ["up"]}]}),
                "style: fills[0].colors: 2 colours",
            ),
        ] {
            assert_eq!(check(style).unwrap_err(), want);
        }
        let style = json!({"style": {"plots": {"v": {"kind": "candle"}}}});
        assert!(
            split(None, &style)
                .unwrap_err()
                .starts_with("style: plots.v.kind: line ")
        );
        let schema = custom_schema(&manifest);
        assert_eq!(
            schema["properties"]["style"]["properties"]["fills"]["maxItems"],
            2
        );
        assert!(
            schema["properties"]["style"]["properties"]["plots"]["properties"]["ha.low"]
                .is_object()
        );
    }

    #[test]
    fn style_check_refuses_each_case() {
        let plots = [
            ("macd", "line", 0, false),
            ("hist", "columns", 4, false),
            ("dot", "marker", 0, false),
            ("grad", "line", 0, true),
        ];
        let check = |style: Value, fills: &[usize], levels| {
            let s: Style = serde_json::from_value(style).unwrap();
            s.check(&plots, fills, levels).unwrap_err()
        };
        let cases = [
            (json!({"plots": {"nope": {"width": 1}}}), "no output nope"),
            (
                json!({"plots": {"hist": {"colors": ["up"]}}}),
                "plots.hist.colors: 4 colours",
            ),
            (
                json!({"plots": {"macd": {"colors": ["up"]}}}),
                "macd is not painted",
            ),
            (
                json!({"plots": {"hist": {"color": "up"}}}),
                "hist is painted",
            ),
            (
                json!({"plots": {"dot": {"kind": "line"}}}),
                "a marker keeps its kind",
            ),
            (
                json!({"plots": {"grad": {"color": "up"}}}),
                "plots.grad.color: grad is computed",
            ),
            (
                json!({"plots": {"grad": {"colors": ["up"]}}}),
                "plots.grad.colors: grad is computed",
            ),
            (
                json!({"fills": [{"colors": ["up"]}]}),
                "fills[0].colors: 2 colours",
            ),
            (json!({"fills": [null, null]}), "fills: 1 at most"),
            (json!({"levels": [null, null]}), "levels: 1 at most"),
        ];
        for (style, want) in cases {
            let err = check(style.clone(), &[2], 1);
            assert!(
                err.starts_with("style: ") && err.contains(want),
                "{style}: {err}"
            );
        }
        let fine: Style = serde_json::from_value(json!({
            "plots": {"hist": {"colors": ["up", "down", "#000000", "#ffffff"], "width": 3}, "macd": {"color": "up"}, "grad": {"width": 2, "line": "dashed"}},
            "fills": [{"colors": ["up", "down"], "alpha": 0.5}],
            "levels": [{"visible": false}],
        }))
        .unwrap();
        assert_eq!(fine.check(&plots, &[2], 1), Ok(()));
    }

    #[test]
    fn show_takes_the_graphic_objects_switches() {
        let s: Style =
            serde_json::from_value(json!({"show": {"boxes": false, "labels": false}})).unwrap();
        assert_eq!(
            (s.show.boxes, s.show.labels, s.show.tables),
            (Some(false), Some(false), None)
        );
        let props = &style_schema(&[], 0, 0)["properties"]["show"]["properties"];
        for key in ["lines", "boxes", "labels", "tables"] {
            assert!(props.get(key).is_some(), "{key}");
        }
    }

    #[test]
    fn a_zero_output_custom_takes_show_and_visibility_alone() {
        let s: Style = serde_json::from_value(json!({"show": {"values": false}, "visibility": {"days": false}, "fills": [], "levels": []})).unwrap();
        assert_eq!(s.check(&[], &[], 0), Ok(()));
        let s: Style = serde_json::from_value(json!({"plots": {"v": {}}})).unwrap();
        assert_eq!(s.check(&[], &[], 0), Err("style: no output v".into()));
    }

    #[test]
    fn validate_checks_a_built_ins_style() {
        let macd = def("macd");
        let mut params = (macd.defaults)();
        params["style"] = json!({"plots": {"hist": {"colors": ["up"]}}});
        assert_eq!(
            validate(macd, &params),
            Err("style: plots.hist.colors: 4 colours".into())
        );
        params["style"] = json!({"plots": {"hist": {"colors": ["up", "down", "up", "down"]}}, "levels": [{"color": "#ABCDEF"}]});
        assert_eq!(validate(macd, &params), Ok(()));
        let ichimoku = def("ichimoku");
        let mut params = (ichimoku.defaults)();
        params["style"] = json!({"fills": [{"colors": ["up"]}]});
        assert_eq!(
            validate(ichimoku, &params),
            Err("style: fills[0].colors: 2 colours".into())
        );
    }

    #[test]
    fn visibility_maps_the_charts_interval() {
        let days: Style =
            serde_json::from_value(json!({"visibility": {"days": [2, 366]}})).unwrap();
        let tf = |w| Timeframe::from_word(w).unwrap();
        assert!(!days.shown_on(Timeframe::Daily));
        assert!(days.shown_on(tf("5m")));
        assert!(days.shown_on(tf("3D")));
        let off: Style = serde_json::from_value(
            json!({"visibility": {"minutes": false, "hours": [2, 3], "months": [1, 6]}}),
        )
        .unwrap();
        assert!(!off.shown_on(tf("5m")));
        assert!(!off.shown_on(tf("1h")));
        assert!(off.shown_on(tf("2h")));
        assert!(off.shown_on(Timeframe::multi(120, BaseUnit::Minute)));
        assert!(!off.shown_on(Timeframe::Yearly));
        assert!(off.shown_on(Timeframe::Monthly));
    }
}
