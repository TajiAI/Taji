//! Every built-in as one row of [`DEFS`]: what the chart, alerts and the SDK
//! read beside its module's math. Colours, and a [`Paint`]'s palette entries,
//! are `"accent"`, `"up"`, `"down"`, `""` (the window's palette slot) or
//! `#rrggbb`; the defaults are the ones the window read.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::anchor;
use crate::smoothing::MaType;
use crate::statistics::{iv, iv_percentile, iv_rank, put_call};
use crate::stream::{self, Bar, Make};
use crate::{
    Compute, accdist, adr, adx, adx_dmi, alligator, alma, aroon, aroon_osc, atr, awesome,
    bb_percent_b, bbtrend, bbw, bollinger, bop, bull_bear_power, cci, chaikin_osc,
    chande_kroll_stop, chandelier_exit, chop, cmf, cmo, cog, connors_rsi, coppock, dema, demarker,
    donchian, dpo, efi, ema, envelope, eom, fisher, highest, hma, hv, ichimoku, kama, kcw, keltner,
    klinger, kst, lowest, lsma, ma_cross, ma_ribbon, macd, mass_index, mcginley, median, mfi,
    momentum, nvi, obv, opening_range, parabolic_sar, pivot_point_levels, pmo, ppo,
    premarket_range, prior_day_levels, pullback_ma, pvi, pvo, pvt, pzo, rci, rci_ribbon,
    relative_volume, rma, roc, rsi, rvgi, rvi, rwi, sma, smi, smi_ergodic, smi_ergodic_osc,
    smoothing, special_k, stc, stdev, stoch_rsi, stochastic, supertrend, swma, szo, tema,
    trend_strength, trix, tsi, twap, ulcer_index, ultimate, vhf, volatility_stop, volume, vortex,
    vwap, vwma, vzo, williams_r, wma, woodies_cci,
};

use Between::{LevelAt, Levels, PlotAt, Plots};
use Dash::{Dashed, Dotted, Solid};
use Kind::{Columns, Cross, Histogram, Line, LineBreaks, Step};
use Legend::{Param, Text, Word};
use Pane::{Overlay, Own};
use Source::{Close, Hl2, Hlc3, Ohlc4};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    /// On the price pane.
    Overlay,
    /// In a pane of its own.
    Own,
}

/// The bar input a definition reads as its source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Open,
    High,
    Low,
    Close,
    Volume,
    Hl2,
    Hlc3,
    Ohlc4,
    /// `(high + low + close + close) / 4`.
    Hlcc4,
}

impl Source {
    pub const WORDS: &'static [&'static str] = &[
        "open", "high", "low", "close", "volume", "hl2", "hlc3", "ohlc4", "hlcc4",
    ];

    /// The labels of [`Self::WORDS`], in order (chosen over
    /// the "(H + L + C)/3" style).
    pub const TITLES: &'static [&'static str] = &[
        "Open", "High", "Low", "Close", "Volume", "HL2", "HLC3", "OHLC4", "HLCC4",
    ];

    #[must_use]
    pub fn from_word(word: &str) -> Option<Self> {
        Some(match word {
            "open" => Self::Open,
            "high" => Self::High,
            "low" => Self::Low,
            "close" => Self::Close,
            "volume" => Self::Volume,
            "hl2" => Self::Hl2,
            "hlc3" => Self::Hlc3,
            "ohlc4" => Self::Ohlc4,
            "hlcc4" => Self::Hlcc4,
            _ => return None,
        })
    }

    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::High => "high",
            Self::Low => "low",
            Self::Close => "close",
            Self::Volume => "volume",
            Self::Hl2 => "hl2",
            Self::Hlc3 => "hlc3",
            Self::Ohlc4 => "ohlc4",
            Self::Hlcc4 => "hlcc4",
        }
    }

    #[must_use]
    pub fn of(self, bar: &Bar) -> f64 {
        match self {
            Self::Open => bar.open,
            Self::High => bar.high,
            Self::Low => bar.low,
            Self::Close => bar.close,
            Self::Volume => bar.volume,
            Self::Hl2 => (bar.high + bar.low) / 2.0,
            Self::Hlc3 => (bar.high + bar.low + bar.close) / 3.0,
            Self::Ohlc4 => (bar.open + bar.high + bar.low + bar.close) / 4.0,
            Self::Hlcc4 => (bar.high + bar.low + bar.close + bar.close) / 4.0,
        }
    }
}

/// One input the legend prints after the short name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Legend {
    /// The param's value.
    Param(&'static str),
    /// The param's value through `(value, word)` pairs, a bool's value `true`
    /// or `false`; a value not listed prints as itself.
    Word(&'static str, &'static [(&'static str, &'static str)]),
    Text(&'static str),
}

/// The plot styles, in menu order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Line,
    LineBreaks,
    Step,
    StepBreaks,
    StepDiamonds,
    /// Thin bars.
    Histogram,
    Cross,
    Area,
    AreaBreaks,
    /// Columns: a bar from zero per row.
    Columns,
    Circles,
}

/// A line's dash, a colour popup's Line style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dash {
    Solid,
    Dashed,
    Dotted,
}

impl Dash {
    /// The word a style and the wire use.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Solid => "solid",
            Self::Dashed => "dashed",
            Self::Dotted => "dotted",
        }
    }
}

/// A horizontal line: `title` is the line's, empty where the definition names none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Level {
    pub value: f64,
    pub color: &'static str,
    pub title: &'static str,
    pub dash: Dash,
}

/// One output as drawn: `name` is the stream's output, `title` the Data window's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plot {
    pub name: &'static str,
    pub title: &'static str,
    pub kind: Kind,
    pub color: &'static str,
    /// The Style width before a binding's, 1 to 4.
    pub width: u8,
    /// Its Style box before a binding's: unchecked rows (`display.none`, editable) draw only once checked.
    pub visible: bool,
    /// What its values count, a script plot's `unit` ([`crate::manifest::UNITS`]); `None` for a price's scale.
    pub unit: Option<&'static str>,
}

/// How a [`Paint`] picks a row's palette slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    /// 0 at or above zero, else 1.
    Sign,
    /// 0 where column `.0` is at or above zero, else 1: [`Self::Sign`] for a fill, which has no plot of its own.
    SignOf(usize),
    /// The MACD histogram: above or below zero, rising or not.
    Momentum,
    /// 0 where the previous row is at or above this one (`diff <= 0`), else 1.
    Falling,
    /// 0 where column `.0` is above column `.1`, else 1.
    Above(usize, usize),
    /// Woodies CCI's histogram: 0 when the five bars before are all above zero, 1 when all below, else 0 below zero and 1 at or above.
    Streak,
    /// BBTrend's histogram: 0 above zero and not below the previous bar, 1 above zero and below it, 2 below zero and above it, 3 below zero and not above it; 1 at zero or with no previous bar.
    Strength,
    /// The candle colour: 0 where the bar closes at or above its open, else 1; with the `prev_close` param, at or above the previous close, the first bar by its own direction.
    Candle,
    /// 0 where the value is above `.0`, else 1.
    Over(i32),
    /// 0 where the bar's source is at or above the value (Volatility Stop's `src - stop >= 0`), else 1.
    UnderSource,
}

/// Row `i`'s bar as [`Rule::Candle`] reads it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Candle {
    pub open: f64,
    pub close: f64,
    /// The bar before's close, NaN on the first.
    pub prev_close: f64,
    /// The bar's source.
    pub src: f64,
}

/// A per-bar colour rule: each row's slot indexes `colors`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paint {
    /// Output `plot`'s slot per row.
    Plot {
        plot: usize,
        rule: Rule,
        colors: &'static [&'static str],
    },
    /// Fill `fill`'s slot per row.
    Fill {
        fill: usize,
        rule: Rule,
        colors: &'static [&'static str],
    },
}

/// Comparisons: values within 1e-10 are equal.
fn ge(a: f64, b: f64) -> bool {
    a > b || (a - b).abs() <= 1e-10
}
fn gt(a: f64, b: f64) -> bool {
    a > b && (a - b).abs() > 1e-10
}
fn lt(a: f64, b: f64) -> bool {
    a < b && (a - b).abs() > 1e-10
}

/// `cols[c][i]`, `None` for NaN or past the end.
fn at(cols: &[Vec<f64>], c: usize, i: usize) -> Option<f64> {
    cols.get(c)?.get(i).copied().filter(|v| !v.is_nan())
}

fn above(cols: &[Vec<f64>], a: usize, b: usize, i: usize) -> Option<u8> {
    Some(u8::from(!gt(at(cols, a, i)?, at(cols, b, i)?)))
}

impl Paint {
    /// Row `i`'s slot over the instance's unshifted columns, its bar `candle` and its `params`; `None` draws nothing.
    #[must_use]
    pub fn slot(&self, cols: &[Vec<f64>], candle: Candle, params: &Value, i: usize) -> Option<u8> {
        match *self {
            Self::Plot { plot, rule, .. } => match rule {
                Rule::Candle => {
                    let Candle {
                        open,
                        close,
                        prev_close,
                        ..
                    } = candle;
                    let prev = params["prev_close"].as_bool() == Some(true) && !prev_close.is_nan();
                    let base = if prev { prev_close } else { open };
                    (!close.is_nan() && !base.is_nan()).then(|| u8::from(!ge(close, base)))
                }
                Rule::Sign => Some(u8::from(!ge(at(cols, plot, i)?, 0.0))),
                Rule::Over(base) => Some(u8::from(!gt(at(cols, plot, i)?, f64::from(base)))),
                Rule::UnderSource => {
                    let v = at(cols, plot, i)?;
                    (!candle.src.is_nan()).then(|| u8::from(!ge(candle.src, v)))
                }
                Rule::SignOf(c) => Some(u8::from(!ge(at(cols, c, i)?, 0.0))),
                Rule::Momentum => {
                    let v = at(cols, plot, i)?;
                    // `na < x` is false: no prior bar counts as not rising.
                    let rising = i
                        .checked_sub(1)
                        .and_then(|j| at(cols, plot, j))
                        .is_some_and(|prev| lt(prev, v));
                    Some(if ge(v, 0.0) { 0 } else { 2 } + u8::from(!rising))
                }
                Rule::Falling => {
                    let v = at(cols, plot, i)?;
                    let fell = i
                        .checked_sub(1)
                        .and_then(|j| at(cols, plot, j))
                        .is_some_and(|prev| ge(prev, v));
                    Some(u8::from(!fell))
                }
                Rule::Above(a, b) => above(cols, a, b, i),
                Rule::Strength => {
                    let v = at(cols, plot, i)?;
                    let prev = i.checked_sub(1).and_then(|j| at(cols, plot, j));
                    Some(match prev {
                        Some(p) if v > 0.0 => u8::from(lt(v, p)),
                        Some(p) if v < 0.0 => 2 + u8::from(!gt(v, p)),
                        _ => 1,
                    })
                }
                Rule::Streak => {
                    let v = at(cols, plot, i)?;
                    let prior = |hit: fn(f64, f64) -> bool| {
                        i >= 5 && (i - 5..i).all(|j| at(cols, plot, j).is_some_and(|p| hit(p, 0.0)))
                    };
                    Some(if prior(gt) {
                        0
                    } else if prior(lt) {
                        1
                    } else {
                        u8::from(!lt(v, 0.0))
                    })
                }
            },
            Self::Fill {
                rule: Rule::Above(a, b),
                ..
            } => above(cols, a, b, i),
            Self::Fill {
                rule: Rule::SignOf(c),
                ..
            } => Some(u8::from(!ge(at(cols, c, i)?, 0.0))),
            Self::Fill { .. } => None,
        }
    }
}

/// Indices into `plots` or `levels`; `PlotAt` and `LevelAt` run to a constant, a hidden helper plot or hline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Between {
    Plots(usize, usize),
    Levels(usize, usize),
    PlotAt(usize, f64),
    LevelAt(usize, f64),
}

impl Between {
    /// The wire's form, `{"plots": [a, b]}` and its kin.
    #[must_use]
    pub fn wire(self) -> Value {
        match self {
            Self::Plots(a, b) => json!({"plots": [a, b]}),
            Self::Levels(a, b) => json!({"levels": [a, b]}),
            Self::PlotAt(a, v) => json!({"plot_at": [a, v]}),
            Self::LevelAt(a, v) => json!({"level_at": [a, v]}),
        }
    }
}

/// `title` names its Style row; `alpha` is `100 − transparency`, over 100.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fill {
    pub title: &'static str,
    pub between: Between,
    pub color: &'static str,
    pub alpha: f64,
}

/// What a definition reads of its symbol's daily bars ([`stream::Stream::daily`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Daily {
    No,
    /// While its params set `daily_based`, those closed since the bar
    /// before; else it folds its own bars (Pivot Points).
    Based,
    /// The trading day before each bar's, without which it computes nothing
    /// (Prior Day Levels).
    Prior,
}

/// A product a definition reads, as a script's `data.product` entry does
/// ([`stream::Stream::product`]): rows of `product` under `words`, each cut to
/// `columns`, number or bool columns it serves.
#[derive(Clone, Debug, PartialEq)]
pub struct Read {
    pub product: &'static str,
    pub words: Value,
    pub columns: &'static [&'static str],
}

#[derive(Clone, Copy, Debug)]
pub struct Def {
    pub name: &'static str,
    pub version: u32,
    /// The word in the Indicators list, else Taji's.
    pub title: &'static str,
    /// The legend's name.
    pub short: &'static str,
    pub description: &'static str,
    pub category: &'static str,
    pub source: Source,
    pub pane: Pane,
    pub legend: &'static [Legend],
    pub plots: &'static [Plot],
    pub levels: &'static [Level],
    pub fills: &'static [Fill],
    /// Sessions of history a bind needs, 0 for none.
    pub min_sessions: u32,
    pub daily: Daily,
    /// The products its params read, in the order its stream takes them.
    pub products: fn(&Value) -> Vec<Read>,
    /// The `precision` where its source sets one with `format.price`: the values' decimals while the binding's style sets none.
    pub precision: Option<u8>,
    pub paints: &'static [Paint],
    pub defaults: fn() -> Value,
    /// Its own params in the dialect; a def-only `x-settings` (stripped when served) groups the reserved settings it shows.
    pub schema: fn() -> Value,
    /// Each plot's draw shift in bars: its stream value at bar `i` draws at
    /// `i + offset`. Params `compute` refuses, refused alike.
    pub offsets: fn(&Value) -> Result<Vec<i32>, String>,
    pub compute: Compute,
    pub make: Make,
}

/// The definition named `name`.
#[must_use]
pub fn by_name(name: &str) -> Option<&'static Def> {
    DEFS.iter().find(|d| d.name == name)
}

/// The current definition for `name` or `name@<u32>`: a built-in has one
/// version, so any `@N` binds it.
#[must_use]
pub fn resolve(definition: &str) -> Option<&'static Def> {
    match definition.split_once('@') {
        None => by_name(definition),
        Some((name, version)) => (!version.starts_with('+') && version.parse::<u32>().is_ok())
            .then(|| by_name(name))
            .flatten(),
    }
}

/// `col` as the chart draws it over the bars it came from: row `i` is
/// `col[i - offset]`. A negative `offset` draws backward, onto bars a stream
/// has not read yet, so it reads NaN.
#[must_use]
pub fn drawn(col: &[f64], offset: i32) -> Vec<f64> {
    let Ok(offset) = usize::try_from(offset) else {
        return vec![f64::NAN; col.len()];
    };
    (0..col.len())
        .map(|i| i.checked_sub(offset).map_or(f64::NAN, |j| col[j]))
        .collect()
}

impl Def {
    /// `name@version`, what a binding, a snapshot and a catalog row carry.
    #[must_use]
    pub fn id(&self) -> String {
        format!("{}@{}", self.name, self.version)
    }

    /// The paint of fill `k`, `None` for an unpainted fill.
    #[must_use]
    pub fn fill_paint(&self, k: usize) -> Option<&Paint> {
        self.paints
            .iter()
            .find(|p| matches!(p, Paint::Fill { fill, .. } if *fill == k))
    }

    /// Its steps take the symbol's daily bars ([`stream::Stream::daily`]).
    #[must_use]
    pub fn reads_daily(&self, params: &Value) -> bool {
        match self.daily {
            Daily::No => false,
            Daily::Based => params.get("daily_based") == Some(&Value::Bool(true)),
            Daily::Prior => true,
        }
    }
}

/// `ma_ribbon`'s legend words: the picker's words as the picker titles them.
const MA_WORDS: &[(&str, &str)] = &[
    ("sma", "SMA"),
    ("ema", "EMA"),
    ("rma", "SMMA (RMA)"),
    ("wma", "WMA"),
    ("vwma", "VWMA"),
];

const SOURCE_TIP: &str = "Determines what data from each bar will be used in calculations.";
const BAND_LENGTH_TIP: &str = "The time period to be used in calculating the SMA which creates the base for the Upper and Lower Bands";
const BAND_MULT_TIP: &str =
    "The number of Standard Deviations away from the SMA that the Upper and Lower Bands should be.";

fn defaults<P: Default + Serialize>() -> Value {
    serde_json::to_value(P::default()).expect("params serialize")
}

/// sma's and ema's schema: Length, then the Smoothing group.
fn smoothed_ma_schema(period: usize, ma_type: MaType, ma_length: u32, bb_mult: f64) -> Value {
    let mut properties = smoothing::properties(ma_type, ma_length, bb_mult);
    properties.insert(
        "period".into(),
        json!({"maximum": 500, "minimum": 1, "type": "integer", "default": period, "title": "Length"}),
    );
    json!({
        "properties": properties,
        "required": ["period", "ma_type", "ma_length", "bb_mult"],
        "type": "object",
        "x-order": ["period", "source", "offset", "ma_type", "ma_length", "bb_mult", "calc", "calc_closes"],
    })
}

/// macd's and ppo's schema: five inputs, then Calculation.
fn oscillator_schema() -> Value {
    let length = |default: u32, title: &str| json!({"maximum": 200, "minimum": 1, "type": "integer", "default": default, "title": title});
    let ma = |title: &str| json!({"type": "string", "enum": ["ema", "sma"], "x-titles": ["EMA", "SMA"], "default": "ema", "title": title});
    json!({
        "properties": {
            "fast": length(12, "Fast length"),
            "slow": length(26, "Slow length"),
            "signal": length(9, "Signal length"),
            "osc_ma_type": ma("Oscillator MA type"),
            "signal_ma_type": ma("Signal MA type"),
        },
        "required": ["fast", "slow", "signal", "osc_ma_type", "signal_ma_type"],
        "type": "object",
        "x-order": ["source", "fast", "slow", "signal", "osc_ma_type", "signal_ma_type", "calc", "calc_closes"],
    })
}

fn no_products(_: &Value) -> Vec<Read> {
    Vec::new()
}

fn zero<const N: usize>(_: &Value) -> Result<Vec<i32>, String> {
    Ok(vec![0; N])
}

fn alligator_offsets(params: &Value) -> Result<Vec<i32>, String> {
    let p = alligator::Params::deserialize(params).map_err(|e| e.to_string())?;
    Ok(alligator::offsets(&p))
}

fn dpo_offsets(params: &Value) -> Result<Vec<i32>, String> {
    let p = dpo::Params::deserialize(params).map_err(|e| e.to_string())?;
    Ok(dpo::offsets(&p))
}

fn rvi_offsets(params: &Value) -> Result<Vec<i32>, String> {
    let p = rvi::Params::deserialize(params).map_err(|e| e.to_string())?;
    Ok(rvi::offsets(&p))
}

fn ichimoku_offsets(params: &Value) -> Result<Vec<i32>, String> {
    let p = ichimoku::Params::deserialize(params).map_err(|e| e.to_string())?;
    Ok(ichimoku::offsets(&p))
}

pub static DEFS: &[Def] = &[
    Def {
        name: "accdist",
        version: 1,
        title: "Accumulation/distribution",
        short: "Accum/dist",
        description: "Running total of each bar's close-location-weighted volume.",
        category: "Volume",
        source: Close,
        pane: Own,
        legend: &[],
        plots: &[Plot {
            name: "accdist",
            title: "Accumulation/distribution",
            kind: Line,
            color: "#999915",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<accdist::Params>,
        schema: || json!({"properties": {}, "required": [], "type": "object", "x-order": ["calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(accdist),
        make: stream::step::<accdist::State>,
    },
    Def {
        name: "adr",
        version: 1,
        title: "Average daily range",
        short: "ADR",
        description: "Simple moving average of each bar's high − low.",
        category: "Volatility",
        source: Close,
        pane: Own,
        legend: &[Param("length")],
        plots: &[Plot {
            name: "adr",
            title: "ADR",
            kind: Line,
            color: "#2962FF",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<adr::Params>,
        schema: || json!({"properties": {"length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 14, "title": "Length"}}, "required": ["length"], "type": "object", "x-order": ["length", "calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(adr),
        make: stream::step::<adr::State>,
    },
    Def {
        name: "adx",
        version: 1,
        title: "Average directional index",
        short: "ADX",
        description: "Wilder's average directional index: trend strength without direction.",
        category: "Trend",
        source: Close,
        pane: Own,
        legend: &[Param("adx_smoothing"), Param("di_length")],
        plots: &[Plot {
            name: "adx",
            title: "ADX",
            kind: Line,
            color: "#f23645",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: Some(2),
        paints: &[],
        defaults: defaults::<adx::Params>,
        schema: || json!({"properties": {"adx_smoothing": {"maximum": 500, "minimum": 1, "type": "integer", "default": 14, "title": "ADX Smoothing", "x-tooltip": "The time period to be used in calculating the ADX which has a smoothing component."}, "di_length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 14, "title": "DI Length", "x-tooltip": "The time period to be used in calculating the DI (Directional Indicator)."}}, "required": ["adx_smoothing", "di_length"], "type": "object", "x-order": ["adx_smoothing", "di_length", "calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(adx),
        make: stream::step::<adx::State>,
    },
    Def {
        name: "adx_dmi",
        version: 1,
        title: "Directional movement index",
        short: "DMI",
        description: "ADX/DMI — directional movement index + trend strength.",
        category: "Trend",
        source: Close,
        pane: Own,
        legend: &[Param("adx_smoothing"), Param("di_length")],
        plots: &[
            Plot {
                name: "adx",
                title: "ADX",
                kind: Line,
                color: "#F50057",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "plus_di",
                title: "+DI",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "minus_di",
                title: "-DI",
                kind: Line,
                color: "#FF6D00",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: Some(4),
        paints: &[],
        defaults: defaults::<adx_dmi::Params>,
        schema: || json!({"properties": {"adx_smoothing": {"maximum": 200, "minimum": 1, "type": "integer", "default": 14, "title": "ADX Smoothing", "x-tooltip": "The time period to be used in calculating the ADX which has a smoothing component."}, "di_length": {"maximum": 200, "minimum": 1, "type": "integer", "default": 14, "title": "DI Length", "x-tooltip": "The time period to be used in calculating the DI (Directional Indicator)."}}, "required": ["adx_smoothing", "di_length"], "type": "object", "x-order": ["adx_smoothing", "di_length", "calc", "calc_closes"]}),
        offsets: zero::<3>,
        compute: compute!(adx_dmi),
        make: stream::step::<adx_dmi::State>,
    },
    Def {
        name: "alligator",
        version: 1,
        title: "Williams alligator",
        short: "Alligator",
        description: "Three smoothed moving averages of hl2, each drawn its offset bars later (earlier when negative).",
        category: "Trend",
        source: Close,
        pane: Overlay,
        legend: &[
            Param("jaw_length"),
            Param("teeth_length"),
            Param("lips_length"),
            Param("jaw_offset"),
            Param("teeth_offset"),
            Param("lips_offset"),
        ],
        plots: &[
            Plot {
                name: "jaw",
                title: "Jaw",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "teeth",
                title: "Teeth",
                kind: Line,
                color: "#E91E63",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "lips",
                title: "Lips",
                kind: Line,
                color: "#66BB6A",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<alligator::Params>,
        schema: || json!({"properties": {"jaw_length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 13, "title": "Jaw Length"}, "jaw_offset": {"maximum": 500, "minimum": -500, "type": "integer", "default": 8, "title": "Jaw Offset"}, "lips_length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 5, "title": "Lips Length"}, "lips_offset": {"maximum": 500, "minimum": -500, "type": "integer", "default": 3, "title": "Lips Offset"}, "teeth_length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 8, "title": "Teeth Length"}, "teeth_offset": {"maximum": 500, "minimum": -500, "type": "integer", "default": 5, "title": "Teeth Offset"}}, "required": ["jaw_length", "teeth_length", "lips_length", "jaw_offset", "teeth_offset", "lips_offset"], "type": "object", "x-order": ["jaw_length", "teeth_length", "lips_length", "jaw_offset", "teeth_offset", "lips_offset", "calc", "calc_closes"]}),
        offsets: alligator_offsets,
        compute: compute!(alligator),
        make: stream::step::<alligator::State>,
    },
    Def {
        name: "alma",
        version: 1,
        title: "Arnaud Legoux moving average",
        short: "ALMA",
        description: "Arnaud-Legoux moving average (Gaussian-weighted, low-lag).",
        category: "Moving Average",
        source: Close,
        pane: Overlay,
        legend: &[Param("window"), Param("offset"), Param("sigma")],
        plots: &[Plot {
            name: "alma",
            title: "ALMA",
            kind: Line,
            color: "#2962FF",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<alma::Params>,
        schema: || {
            let d = alma::Params::default();
            json!({
                "properties": {
                    "window": {"maximum": 500, "minimum": 1, "type": "integer", "default": d.window, "title": "Length"},
                    "offset": {"type": "number", "default": d.offset, "title": "Offset", "x-tooltip": "Controls tradeoff between smoothness (closer to 1) and responsiveness (closer to 0)."},
                    "sigma": {"type": "number", "default": d.sigma, "title": "Sigma", "x-tooltip": "This element is a standard deviation that is applied to the combo line in order for it to appear more sharp."},
                },
                "required": ["window", "offset", "sigma"],
                "type": "object",
                "x-order": ["window", "offset", "sigma", "calc", "calc_closes"],
            })
        },
        offsets: zero::<1>,
        compute: compute!(alma),
        make: stream::step::<alma::State>,
    },
    Def {
        name: "aroon",
        version: 1,
        title: "Aroon",
        short: "Aroon",
        description: "Aroon — trend-strength up/down lines (0–100).",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[Param("length")],
        plots: &[
            Plot {
                name: "up",
                title: "Aroon Up",
                kind: Line,
                color: "#FB8C00",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "down",
                title: "Aroon Down",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<aroon::Params>,
        schema: || json!({"properties": {"length": {"maximum": 200, "minimum": 1, "type": "integer", "default": 14, "title": "length"}}, "required": ["length"], "type": "object", "x-order": ["length", "calc", "calc_closes"]}),
        offsets: zero::<2>,
        compute: compute!(aroon),
        make: stream::step::<aroon::State>,
    },
    Def {
        name: "aroon_osc",
        version: 1,
        title: "Aroon oscillator",
        short: "Aroon osc",
        description: "Aroon up minus Aroon down (−100 to 100).",
        category: "Trend",
        source: Close,
        pane: Own,
        legend: &[Param("length")],
        plots: &[Plot {
            name: "osc",
            title: "Oscillator",
            kind: Line,
            color: "#4CAF50",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[
            Level {
                value: 0.0,
                color: "#808080",
                title: "Center",
                dash: Dashed,
            },
            Level {
                value: 90.0,
                color: "#808080",
                title: "Upper level",
                dash: Dashed,
            },
            Level {
                value: -90.0,
                color: "#808080",
                title: "Lower level",
                dash: Dashed,
            },
        ],
        fills: &[Fill {
            title: "Oscillator fill",
            between: PlotAt(0, 0.0),
            color: "#4CAF50",
            alpha: 0.1,
        }],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[
            Paint::Plot {
                plot: 0,
                rule: Rule::Sign,
                colors: &["#4caf50", "#ff5252"],
            },
            Paint::Fill {
                fill: 0,
                rule: Rule::SignOf(0),
                colors: &["#4caf50", "#ff5252"],
            },
        ],
        defaults: defaults::<aroon_osc::Params>,
        schema: || json!({"properties": {"length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 14, "title": "Length"}}, "required": ["length"], "type": "object", "x-order": ["length", "calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(aroon_osc),
        make: stream::step::<aroon_osc::State>,
    },
    Def {
        name: "atr",
        version: 1,
        title: "Average true range",
        short: "ATR",
        description: "Average True Range — Wilder-smoothed true range, volatility magnitude.",
        category: "Volatility",
        source: Close,
        pane: Own,
        legend: &[
            Param("period"),
            Word(
                "smoothing",
                &[
                    ("rma", "RMA"),
                    ("sma", "SMA"),
                    ("ema", "EMA"),
                    ("wma", "WMA"),
                ],
            ),
        ],
        plots: &[Plot {
            name: "atr",
            title: "ATR",
            kind: Line,
            color: "#B71C1C",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<atr::Params>,
        schema: || json!({"properties": {"period": {"maximum": 500, "minimum": 1, "type": "integer", "default": 14, "title": "Length"}, "smoothing": {"type": "string", "enum": ["rma", "sma", "ema", "wma"], "x-titles": ["RMA", "SMA", "EMA", "WMA"], "default": "rma", "title": "Smoothing"}}, "required": ["period", "smoothing"], "type": "object", "x-order": ["period", "smoothing", "calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(atr),
        make: stream::step::<atr::State>,
    },
    Def {
        name: "awesome",
        version: 1,
        title: "Awesome oscillator",
        short: "AO",
        description: "Awesome Oscillator — SMA(hl2,5) − SMA(hl2,34), momentum histogram.",
        category: "Momentum",
        source: Hl2,
        pane: Own,
        legend: &[],
        plots: &[Plot {
            name: "ao",
            title: "AO",
            kind: Columns,
            color: "",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[Paint::Plot {
            plot: 0,
            rule: Rule::Falling,
            colors: &["#F44336", "#009688"],
        }],
        defaults: defaults::<awesome::Params>,
        schema: || json!({"properties": {}, "type": "object", "x-order": ["calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(awesome),
        make: stream::step::<awesome::State>,
    },
    Def {
        name: "bb_percent_b",
        version: 1,
        title: "Bollinger Bands %b",
        short: "BB %b",
        description: "Where the source sits between the Bollinger Bands: 0 at the lower, 1 at the upper.",
        category: "Volatility",
        source: Close,
        pane: Own,
        legend: &[Param("length"), Text("close"), Param("std_dev")],
        plots: &[Plot {
            name: "bbr",
            title: "Bollinger Bands %b",
            kind: Line,
            color: "#2962FF",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[
            Level {
                value: 1.0,
                color: "#F2364580",
                title: "Overbought",
                dash: Dashed,
            },
            Level {
                value: 0.5,
                color: "#2962FF80",
                title: "Middle Band",
                dash: Dashed,
            },
            Level {
                value: 0.0,
                color: "#08998180",
                title: "Oversold",
                dash: Dashed,
            },
        ],
        fills: &[
            Fill {
                title: "Middle Background",
                between: Levels(0, 2),
                color: "#2962FF",
                alpha: 0.1,
            },
            Fill {
                title: "Overbought background",
                between: LevelAt(0, 100.0),
                color: "#F23645",
                alpha: 0.1,
            },
            Fill {
                title: "Oversold background",
                between: LevelAt(2, -100.0),
                color: "#089981",
                alpha: 0.1,
            },
        ],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: Some(2),
        paints: &[],
        defaults: defaults::<bb_percent_b::Params>,
        schema: || {
            let d = bb_percent_b::Params::default();
            json!({
                "properties": {
                    "length": {"maximum": 500, "minimum": 1, "type": "integer", "default": d.length, "title": "Length", "x-tooltip": BAND_LENGTH_TIP},
                    "std_dev": {"maximum": 50.0, "minimum": 0.001, "type": "number", "default": d.std_dev, "title": "StdDev", "x-tooltip": BAND_MULT_TIP},
                },
                "required": ["length", "std_dev"],
                "type": "object",
                "x-order": ["length", "source", "std_dev", "calc", "calc_closes"],
                "x-settings": {"source": {"x-tooltip": SOURCE_TIP}},
            })
        },
        offsets: zero::<1>,
        compute: compute!(bb_percent_b),
        make: stream::step::<bb_percent_b::State>,
    },
    Def {
        name: "bbtrend",
        version: 1,
        title: "BBTrend",
        short: "BBTrend",
        description: "Trend from the gap between a short and a long Bollinger Band, as a percent of the short basis.",
        category: "Trend",
        source: Close,
        pane: Own,
        legend: &[
            Param("short_length"),
            Param("long_length"),
            Param("std_dev"),
        ],
        plots: &[Plot {
            name: "bbtrend",
            title: "BBTrend",
            kind: Columns,
            color: "",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[Level {
            value: 0.0,
            color: "#808080",
            title: "Zero line",
            dash: Dashed,
        }],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[Paint::Plot {
            plot: 0,
            rule: Rule::Strength,
            colors: &["#089981BF", "#08998180", "#F2364580", "#F23645BF"],
        }],
        defaults: defaults::<bbtrend::Params>,
        schema: || {
            let d = bbtrend::Params::default();
            json!({
                "properties": {
                    "short_length": {"maximum": 500, "minimum": 1, "type": "integer", "default": d.short_length, "title": "Short BB Length"},
                    "long_length": {"maximum": 500, "minimum": 1, "type": "integer", "default": d.long_length, "title": "Long BB Length"},
                    "std_dev": {"maximum": 50.0, "minimum": 0.001, "type": "number", "default": d.std_dev, "title": "StdDev"},
                },
                "required": ["short_length", "long_length", "std_dev"],
                "type": "object",
                "x-order": ["short_length", "long_length", "std_dev", "calc", "calc_closes"],
            })
        },
        offsets: zero::<1>,
        compute: compute!(bbtrend),
        make: stream::step::<bbtrend::State>,
    },
    Def {
        name: "bbw",
        version: 1,
        title: "Bollinger BandWidth",
        short: "BBW",
        description: "Bollinger Band Width — band spread as a percent of the basis, with its highest and lowest over the last bars.",
        category: "Volatility",
        source: Close,
        pane: Own,
        legend: &[Param("period"), Text("close"), Param("std_dev")],
        plots: &[
            Plot {
                name: "bbw",
                title: "Bollinger BandWidth",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "expansion",
                title: "Highest Expansion",
                kind: Line,
                color: "#F2364580",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "contraction",
                title: "Lowest Contraction",
                kind: Line,
                color: "#08998980",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: Some(2),
        paints: &[],
        defaults: defaults::<bbw::Params>,
        schema: || {
            let d = bbw::Params::default();
            json!({
                "properties": {
                    "period": {"maximum": 500, "minimum": 1, "type": "integer", "default": d.period, "title": "Length", "x-tooltip": BAND_LENGTH_TIP},
                    "std_dev": {"maximum": 50.0, "minimum": 0.001, "type": "number", "default": d.std_dev, "title": "StdDev", "x-tooltip": BAND_MULT_TIP},
                    "expansion_length": {"maximum": 5000, "minimum": 1, "type": "integer", "default": d.expansion_length, "title": "Highest Expansion Length", "x-tooltip": "The Highest Expansion plot displays the highest value that BBW had in the last N bars, where N is the length specified by this input."},
                    "contraction_length": {"maximum": 5000, "minimum": 1, "type": "integer", "default": d.contraction_length, "title": "Lowest Contraction Length", "x-tooltip": "The Lowest Contraction plot displays the lowest value that BBW had in the last N bars, where N is the length specified by this input."},
                },
                "required": ["period", "std_dev", "expansion_length", "contraction_length"],
                "type": "object",
                "x-order": ["period", "source", "std_dev", "expansion_length", "contraction_length", "calc", "calc_closes"],
                "x-settings": {"source": {"x-tooltip": SOURCE_TIP}},
            })
        },
        offsets: zero::<3>,
        compute: compute!(bbw),
        make: stream::step::<bbw::State>,
    },
    Def {
        name: "bollinger",
        version: 1,
        title: "Bollinger Bands",
        short: "BB",
        description: "Moving-average envelope at a configurable standard-deviation width.",
        category: "Volatility",
        source: Close,
        pane: Overlay,
        legend: &[
            Param("period"),
            Word("ma_type", MA_WORDS),
            Text("close"),
            Param("std_dev"),
        ],
        plots: &[
            Plot {
                name: "basis",
                title: "Basis",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "upper",
                title: "Upper",
                kind: Line,
                color: "#F23645",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "lower",
                title: "Lower",
                kind: Line,
                color: "#089981",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[],
        fills: &[Fill {
            title: "Background",
            between: Plots(1, 2),
            color: "#2196F3",
            alpha: 0.05,
        }],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<bollinger::Params>,
        schema: || {
            let d = bollinger::Params::default();
            json!({
                "properties": {
                    "period": {"maximum": 500, "minimum": 1, "type": "integer", "default": d.period, "title": "Length", "x-tooltip": "The time period to be used in calculating the MA which creates the base for the Upper and Lower Bands."},
                    "ma_type": {"type": "string", "enum": MA_WORDS.iter().map(|w| w.0).collect::<Vec<_>>(), "x-titles": MA_WORDS.iter().map(|w| w.1).collect::<Vec<_>>(), "default": d.ma_type, "title": "Basis MA Type", "x-tooltip": "Determines the type of Moving Average that is applied to the basis plot line."},
                    "std_dev": {"maximum": 50.0, "minimum": 0.001, "type": "number", "default": d.std_dev, "title": "StdDev", "x-tooltip": "The number of Standard Deviations away from the MA that the Upper and Lower Bands should be."},
                },
                "required": ["period", "ma_type", "std_dev"],
                "type": "object",
                "x-order": ["period", "ma_type", "source", "std_dev", "offset", "calc", "calc_closes"],
                "x-settings": {
                    "source": {"x-tooltip": SOURCE_TIP},
                    "offset": {"x-tooltip": "Changing this number will move the Bollinger Bands either Forwards or Backwards relative to the current market."},
                },
            })
        },
        offsets: zero::<3>,
        compute: compute!(bollinger),
        make: stream::step::<bollinger::State>,
    },
    Def {
        name: "bop",
        version: 1,
        title: "Balance of power",
        short: "Balance of power",
        description: "(close − open) / (high − low).",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[],
        plots: &[Plot {
            name: "bop",
            title: "BOP",
            kind: Line,
            color: "#f23645",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: Some(2),
        paints: &[],
        defaults: defaults::<bop::Params>,
        schema: || json!({"properties": {}, "type": "object", "x-order": ["calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(bop),
        make: stream::step::<bop::State>,
    },
    Def {
        name: "bull_bear_power",
        version: 1,
        title: "Bull bear power",
        short: "BBP",
        description: "High and low against an EMA of close, summed: bulls above zero, bears below.",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[Param("length")],
        plots: &[Plot {
            name: "bbp",
            title: "BBPower",
            kind: Columns,
            color: "",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[Level {
            value: 0.0,
            color: "#808080",
            title: "Zero line",
            dash: Dashed,
        }],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[Paint::Plot {
            plot: 0,
            rule: Rule::Sign,
            colors: &["#089981", "#f23645"],
        }],
        defaults: defaults::<bull_bear_power::Params>,
        schema: || json!({"properties": {"length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 13, "title": "Length"}}, "required": ["length"], "type": "object", "x-order": ["length"]}),
        offsets: zero::<1>,
        compute: compute!(bull_bear_power),
        make: stream::step::<bull_bear_power::State>,
    },
    Def {
        name: "cci",
        version: 1,
        title: "Commodity channel index",
        short: "CCI",
        description: "Commodity Channel Index — typical-price deviation oscillator, with an optional smoothing MA and Bollinger Bands on it.",
        category: "Momentum",
        source: Hlc3,
        pane: Own,
        legend: &[Param("length"), Text("hlc3")],
        plots: &[
            Plot {
                name: "cci",
                title: "CCI",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "ma",
                title: "CCI-based MA",
                kind: Line,
                color: "#FDD835",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "bb_upper",
                title: "Upper Bollinger Band",
                kind: Line,
                color: "#4CAF50",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "bb_lower",
                title: "Lower Bollinger Band",
                kind: Line,
                color: "#4CAF50",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[
            Level {
                value: 100.0,
                color: "#787b86",
                title: "Upper Band",
                dash: Dashed,
            },
            Level {
                value: 0.0,
                color: "#787b8680",
                title: "Middle Band",
                dash: Dashed,
            },
            Level {
                value: -100.0,
                color: "#787b86",
                title: "Lower Band",
                dash: Dashed,
            },
        ],
        fills: &[
            Fill {
                title: "Background",
                between: Levels(0, 2),
                color: "#2196F3",
                alpha: 0.1,
            },
            Fill {
                title: "Bollinger Bands Background Fill",
                between: Plots(2, 3),
                color: "#4CAF50",
                alpha: 0.1,
            },
        ],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: Some(2),
        paints: &[],
        defaults: defaults::<cci::Params>,
        schema: || {
            let d = cci::Params::default();
            let mut properties = smoothing::properties(d.ma_type, d.ma_length, d.bb_mult);
            properties.insert(
                "length".into(),
                json!({"maximum": 500, "minimum": 1, "type": "integer", "default": d.length, "title": "Length"}),
            );
            json!({
                "properties": properties,
                "required": ["length", "ma_type", "ma_length", "bb_mult"],
                "type": "object",
                "x-order": ["length", "source", "ma_type", "ma_length", "bb_mult", "calc", "calc_closes"],
            })
        },
        offsets: zero::<4>,
        compute: compute!(cci),
        make: stream::step::<cci::State>,
    },
    Def {
        name: "chaikin_osc",
        version: 1,
        title: "Chaikin oscillator",
        short: "Chaikin osc",
        description: "Fast EMA minus slow EMA of accumulation/distribution.",
        category: "Volume",
        source: Close,
        pane: Own,
        legend: &[Param("fast"), Param("slow")],
        plots: &[Plot {
            name: "osc",
            title: "Chaikin oscillator",
            kind: Line,
            color: "#EC407A",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[Level {
            value: 0.0,
            color: "#787b86",
            title: "Zero",
            dash: Dashed,
        }],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<chaikin_osc::Params>,
        schema: || json!({"properties": {"fast": {"maximum": 500, "minimum": 1, "type": "integer", "default": 3, "title": "Fast Length"}, "slow": {"maximum": 500, "minimum": 1, "type": "integer", "default": 10, "title": "Slow Length"}}, "required": ["fast", "slow"], "type": "object", "x-order": ["fast", "slow", "calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(chaikin_osc),
        make: stream::step::<chaikin_osc::State>,
    },
    Def {
        name: "chande_kroll_stop",
        version: 1,
        title: "Chande Kroll stop",
        short: "Chande Kroll stop",
        description: "ATR-offset highs and lows, their extremes over the stop length: long and short stops.",
        category: "Volatility",
        source: Close,
        pane: Overlay,
        legend: &[
            Param("atr_length"),
            Param("atr_coefficient"),
            Param("stop_length"),
        ],
        plots: &[
            Plot {
                name: "stop_long",
                title: "Stop Long",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "stop_short",
                title: "Stop Short",
                kind: Line,
                color: "#ff6d00",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<chande_kroll_stop::Params>,
        schema: || json!({"properties": {"atr_coefficient": {"maximum": 100, "minimum": 1, "type": "integer", "default": 1, "title": "ATR Coefficient (x)"}, "atr_length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 10, "title": "ATR Length (p)"}, "stop_length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 9, "title": "Stop Length (q)"}}, "required": ["atr_length", "atr_coefficient", "stop_length"], "type": "object", "x-order": ["atr_length", "atr_coefficient", "stop_length", "calc", "calc_closes"]}),
        offsets: zero::<2>,
        compute: compute!(chande_kroll_stop),
        make: stream::step::<chande_kroll_stop::State>,
    },
    Def {
        name: "chandelier_exit",
        version: 1,
        title: "Chandelier exit",
        short: "Chandelier",
        description: "Highest high less, and lowest low plus, a multiple of ATR: trailing exits.",
        category: "Volatility",
        source: Close,
        pane: Overlay,
        legend: &[Param("length"), Param("atr_length"), Param("atr_mult")],
        plots: &[
            Plot {
                name: "long_exit",
                title: "Long exit",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "short_exit",
                title: "Short exit",
                kind: Line,
                color: "#ff6d00",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<chandelier_exit::Params>,
        schema: || json!({"properties": {"atr_length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 22, "title": "ATR length"}, "atr_mult": {"maximum": 100.0, "minimum": 0.0, "type": "number", "default": 3.0, "title": "ATR multiplier", "x-step": 0.01}, "length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 22, "title": "Length"}}, "required": ["length", "atr_length", "atr_mult"], "type": "object", "x-order": ["length", "atr_length", "atr_mult", "calc", "calc_closes"]}),
        offsets: zero::<2>,
        compute: compute!(chandelier_exit),
        make: stream::step::<chandelier_exit::State>,
    },
    Def {
        name: "chop",
        version: 1,
        title: "Choppiness index",
        short: "CHOP",
        description: "Choppy (near 100) versus trending (near 0), from summed true range against the range.",
        category: "Volatility",
        source: Close,
        pane: Own,
        legend: &[Param("length"), Param("offset")],
        plots: &[Plot {
            name: "chop",
            title: "CHOP",
            kind: Line,
            color: "#2962FF",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[
            Level {
                value: 61.8,
                color: "#787b86",
                title: "Upper Band",
                dash: Dashed,
            },
            Level {
                value: 50.0,
                color: "#787b8680",
                title: "Middle Band",
                dash: Dashed,
            },
            Level {
                value: 38.2,
                color: "#787b86",
                title: "Lower Band",
                dash: Dashed,
            },
        ],
        fills: &[Fill {
            title: "Background",
            between: Levels(0, 2),
            color: "#2196f3",
            alpha: 0.1,
        }],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: Some(2),
        paints: &[],
        defaults: defaults::<chop::Params>,
        schema: || json!({"properties": {"length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 14, "title": "Length"}}, "required": ["length"], "type": "object", "x-order": ["length", "offset", "calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(chop),
        make: stream::step::<chop::State>,
    },
    Def {
        name: "cmf",
        version: 1,
        title: "Chaikin money flow",
        short: "CMF",
        description: "Money-flow volume over volume across the length.",
        category: "Volume",
        source: Close,
        pane: Own,
        legend: &[Param("length")],
        plots: &[Plot {
            name: "cmf",
            title: "CMF",
            kind: Line,
            color: "#43a047",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[Level {
            value: 0.0,
            color: "#787b86",
            title: "Zero",
            dash: Dashed,
        }],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: Some(2),
        paints: &[],
        defaults: defaults::<cmf::Params>,
        schema: || json!({"properties": {"length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 20, "title": "Length"}}, "required": ["length"], "type": "object", "x-order": ["length", "calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(cmf),
        make: stream::step::<cmf::State>,
    },
    Def {
        name: "cmo",
        version: 1,
        title: "Chande momentum oscillator",
        short: "ChandeMO",
        description: "Chande Momentum Oscillator — net directional strength.",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[Param("length"), Text("close")],
        plots: &[Plot {
            name: "cmo",
            title: "Chande MO",
            kind: Line,
            color: "#2962FF",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[Level {
            value: 0.0,
            color: "#787b86",
            title: "Zero Line",
            dash: Dashed,
        }],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: Some(2),
        paints: &[],
        defaults: defaults::<cmo::Params>,
        schema: || json!({"properties": {"length": {"maximum": 2000, "minimum": 1, "type": "integer", "default": 9, "title": "Length"}}, "required": ["length"], "type": "object", "x-order": ["length", "source", "calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(cmo),
        make: stream::step::<cmo::State>,
    },
    Def {
        name: "cog",
        version: 1,
        title: "Center of Gravity",
        short: "Center of Gravity",
        description: "Center of Gravity — Ehlers' weighted center-of-mass oscillator.",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[Param("length")],
        plots: &[Plot {
            name: "cog",
            title: "cog",
            kind: Line,
            color: "",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<cog::Params>,
        schema: || json!({"properties": {"length": {"maximum": 200, "minimum": 2, "type": "integer"}}, "required": ["length"], "type": "object"}),
        offsets: zero::<1>,
        compute: compute!(cog),
        make: stream::step::<cog::State>,
    },
    Def {
        name: "connors_rsi",
        version: 1,
        title: "Connors RSI",
        short: "CRSI",
        description: "Mean of a short RSI, an RSI of the up/down streak and the percent rank of the one-bar change.",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[
            Param("rsi_length"),
            Param("updown_length"),
            Param("roc_length"),
        ],
        plots: &[Plot {
            name: "crsi",
            title: "CRSI",
            kind: Line,
            color: "#2962FF",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[
            Level {
                value: 70.0,
                color: "#787b86",
                title: "Upper Band",
                dash: Dashed,
            },
            Level {
                value: 50.0,
                color: "#787b8680",
                title: "Middle Band",
                dash: Dashed,
            },
            Level {
                value: 30.0,
                color: "#787b86",
                title: "Lower Band",
                dash: Dashed,
            },
        ],
        fills: &[Fill {
            title: "Background",
            between: Levels(0, 2),
            color: "#2196f3",
            alpha: 0.1,
        }],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: Some(2),
        paints: &[],
        defaults: defaults::<connors_rsi::Params>,
        schema: || json!({"properties": {"rsi_length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 3, "title": "RSI Length"}, "updown_length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 2, "title": "UpDown Length"}, "roc_length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 100, "title": "ROC Length"}}, "required": ["rsi_length", "updown_length", "roc_length"], "type": "object", "x-order": ["rsi_length", "updown_length", "roc_length", "calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(connors_rsi),
        make: stream::step::<connors_rsi::State>,
    },
    Def {
        name: "coppock",
        version: 1,
        title: "Coppock curve",
        short: "Coppock curve",
        description: "Coppock Curve — long-term momentum (WMA of summed ROCs).",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[Param("wma_length"), Param("long_roc"), Param("short_roc")],
        plots: &[Plot {
            name: "coppock",
            title: "Coppock Curve",
            kind: Line,
            color: "#2962FF",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<coppock::Params>,
        schema: || json!({"properties": {"long_roc": {"maximum": 200, "minimum": 1, "type": "integer", "default": 14, "title": "Long RoC Length"}, "short_roc": {"maximum": 200, "minimum": 1, "type": "integer", "default": 11, "title": "Short RoC Length"}, "wma_length": {"maximum": 200, "minimum": 1, "type": "integer", "default": 10, "title": "WMA Length"}}, "required": ["wma_length", "long_roc", "short_roc"], "type": "object", "x-order": ["wma_length", "long_roc", "short_roc", "calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(coppock),
        make: stream::step::<coppock::State>,
    },
    Def {
        name: "dema",
        version: 1,
        title: "Double exponential moving average",
        short: "DEMA",
        description: "2·EMA − EMA of the EMA: a faster EMA.",
        category: "Moving Average",
        source: Close,
        pane: Overlay,
        legend: &[Param("length"), Text("close")],
        plots: &[Plot {
            name: "dema",
            title: "DEMA",
            kind: Line,
            color: "#43A047",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<dema::Params>,
        schema: || {
            let d = dema::Params::default();
            json!({
                "properties": {
                    "length": {"maximum": 500, "minimum": 1, "type": "integer", "default": d.length, "title": "Length"},
                },
                "required": ["length"],
                "type": "object",
                "x-order": ["length", "source", "calc", "calc_closes"],
            })
        },
        offsets: zero::<1>,
        compute: compute!(dema),
        make: stream::step::<dema::State>,
    },
    Def {
        name: "demarker",
        version: 1,
        title: "DeMarker",
        short: "DeMarker",
        description: "DeMarker — directional exhaustion oscillator (0–1).",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[Param("length")],
        plots: &[Plot {
            name: "dem",
            title: "dem",
            kind: Line,
            color: "",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<demarker::Params>,
        schema: || json!({"properties": {"length": {"maximum": 200, "minimum": 2, "type": "integer"}}, "required": ["length"], "type": "object"}),
        offsets: zero::<1>,
        compute: compute!(demarker),
        make: stream::step::<demarker::State>,
    },
    Def {
        name: "donchian",
        version: 1,
        title: "Donchian channels",
        short: "DC",
        description: "Donchian Channels — rolling highest-high / lowest-low envelope.",
        category: "Volatility",
        source: Close,
        pane: Overlay,
        legend: &[Param("period"), Param("offset")],
        plots: &[
            Plot {
                name: "basis",
                title: "Basis",
                kind: Line,
                color: "#FF6D00",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "upper",
                title: "Upper",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "lower",
                title: "Lower",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[],
        fills: &[Fill {
            title: "Background",
            between: Plots(1, 2),
            color: "#2196F3",
            alpha: 0.05,
        }],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<donchian::Params>,
        schema: || json!({"properties": {"period": {"maximum": 500, "minimum": 1, "type": "integer", "default": 20, "title": "Length"}}, "required": ["period"], "type": "object", "x-order": ["period", "offset", "calc", "calc_closes"]}),
        offsets: zero::<3>,
        compute: compute!(donchian),
        make: stream::step::<donchian::State>,
    },
    Def {
        name: "dpo",
        version: 1,
        title: "Detrended price oscillator",
        short: "DPO",
        description: "Close less an SMA from half its length back: cycles without the trend.",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[Param("length")],
        plots: &[Plot {
            name: "dpo",
            title: "DPO",
            kind: Line,
            color: "#43A047",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[Level {
            value: 0.0,
            color: "#787b86",
            title: "Zero Line",
            dash: Dashed,
        }],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: Some(2),
        paints: &[],
        defaults: defaults::<dpo::Params>,
        schema: || json!({"properties": {"centered": {"type": "boolean", "default": false, "title": "Centered", "x-tooltip": "When the DPO is centered, the DPO line stays offset towards the left. When it is not centered, it shifts back to the right to match current price."}, "length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 21, "title": "Length"}}, "required": ["length", "centered"], "type": "object", "x-order": ["length", "centered", "calc", "calc_closes"]}),
        offsets: dpo_offsets,
        compute: compute!(dpo),
        make: stream::step::<dpo::State>,
    },
    Def {
        name: "efi",
        version: 1,
        title: "Elder's force index",
        short: "EFI",
        description: "EMA of the close's change times volume.",
        category: "Volume",
        source: Close,
        pane: Own,
        legend: &[Param("length")],
        plots: &[Plot {
            name: "efi",
            title: "Elder Force Index",
            kind: Line,
            color: "#F44336",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[Level {
            value: 0.0,
            color: "#787b86",
            title: "Zero",
            dash: Dashed,
        }],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<efi::Params>,
        schema: || json!({"properties": {"length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 13, "title": "Length"}}, "required": ["length"], "type": "object", "x-order": ["length", "calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(efi),
        make: stream::step::<efi::State>,
    },
    Def {
        name: "ema",
        version: 1,
        title: "Exponential moving average",
        short: "EMA",
        description: "Exponential moving average, with an optional smoothing MA and Bollinger Bands on it.",
        category: "Moving Average",
        source: Close,
        pane: Overlay,
        legend: &[Param("period"), Text("close")],
        plots: &[
            Plot {
                name: "ema",
                title: "EMA",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "ma",
                title: "EMA-based MA",
                kind: Line,
                color: "#FDD835",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "bb_upper",
                title: "Upper Bollinger Band",
                kind: Line,
                color: "#4CAF50",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "bb_lower",
                title: "Lower Bollinger Band",
                kind: Line,
                color: "#4CAF50",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[],
        fills: &[Fill {
            title: "Bollinger Bands Background Fill",
            between: Plots(2, 3),
            color: "#4CAF50",
            alpha: 0.1,
        }],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<ema::Params>,
        schema: || {
            let d = ema::Params::default();
            smoothed_ma_schema(d.period, d.ma_type, d.ma_length, d.bb_mult)
        },
        offsets: zero::<4>,
        compute: compute!(ema),
        make: stream::step::<ema::State>,
    },
    Def {
        name: "envelope",
        version: 1,
        title: "Envelope",
        short: "Env",
        description: "A moving average and bands a fixed percent above and below it.",
        category: "Volatility",
        source: Close,
        pane: Overlay,
        legend: &[Param("length"), Param("percent"), Text("close")],
        plots: &[
            Plot {
                name: "basis",
                title: "Basis",
                kind: Line,
                color: "#FF6D00",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "upper",
                title: "Upper",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "lower",
                title: "Lower",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[],
        fills: &[Fill {
            title: "Background",
            between: Plots(1, 2),
            color: "#2196F3",
            alpha: 0.05,
        }],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<envelope::Params>,
        schema: || {
            let d = envelope::Params::default();
            json!({
                "properties": {
                    "length": {"maximum": 500, "minimum": 1, "type": "integer", "default": d.length, "title": "Length"},
                    "percent": {"type": "number", "default": d.percent, "title": "Percent"},
                    "exponential": {"type": "boolean", "default": d.exponential, "title": "Exponential"},
                },
                "required": ["length", "percent", "exponential"],
                "type": "object",
                "x-order": ["length", "percent", "source", "exponential", "calc", "calc_closes"],
            })
        },
        offsets: zero::<3>,
        compute: compute!(envelope),
        make: stream::step::<envelope::State>,
    },
    Def {
        name: "eom",
        version: 1,
        title: "Ease of movement",
        short: "EOM",
        description: "Ease of Movement — Arms volume/price-move oscillator (base 0).",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[Param("length"), Param("divisor")],
        plots: &[Plot {
            name: "eom",
            title: "EOM",
            kind: Line,
            color: "#43A047",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<eom::Params>,
        schema: || json!({"properties": {"length": {"maximum": 200, "minimum": 1, "type": "integer", "default": 14, "title": "Length"}, "divisor": {"minimum": 1, "type": "integer", "default": 10000, "title": "Divisor"}}, "required": ["length", "divisor"], "type": "object", "x-order": ["length", "divisor", "calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(eom),
        make: stream::step::<eom::State>,
    },
    Def {
        name: "fisher",
        version: 1,
        title: "Fisher transform",
        short: "Fisher",
        description: "Fisher Transform — Gaussian-normalized price oscillator with a lag-1 trigger line.",
        category: "Momentum",
        source: Hl2,
        pane: Own,
        legend: &[Param("length")],
        plots: &[
            Plot {
                name: "fisher",
                title: "Fisher",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "trigger",
                title: "Trigger",
                kind: Line,
                color: "#FF6D00",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[
            Level {
                value: 1.5,
                color: "#E91E63",
                title: "1.5",
                dash: Dashed,
            },
            Level {
                value: 0.75,
                color: "#787b86",
                title: "0.75",
                dash: Dashed,
            },
            Level {
                value: 0.0,
                color: "#E91E63",
                title: "0",
                dash: Dashed,
            },
            Level {
                value: -0.75,
                color: "#787b86",
                title: "-0.75",
                dash: Dashed,
            },
            Level {
                value: -1.5,
                color: "#E91E63",
                title: "-1.5",
                dash: Dashed,
            },
        ],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: Some(2),
        paints: &[],
        defaults: defaults::<fisher::Params>,
        schema: || json!({"properties": {"length": {"maximum": 200, "minimum": 1, "type": "integer", "default": 9, "title": "Length"}}, "required": ["length"], "type": "object", "x-order": ["length", "calc", "calc_closes"]}),
        offsets: zero::<2>,
        compute: compute!(fisher),
        make: stream::step::<fisher::State>,
    },
    Def {
        name: "highest",
        version: 1,
        title: "Highest",
        short: "Highest",
        description: "Highest value of the source over N bars.",
        category: "Volatility",
        source: Close,
        pane: Overlay,
        legend: &[Param("period")],
        plots: &[Plot {
            name: "highest",
            title: "highest",
            kind: Line,
            color: "",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<highest::Params>,
        schema: || json!({"type": "object", "properties": {"period": {"type": "integer", "minimum": 1, "maximum": 500}}, "required": ["period"]}),
        offsets: zero::<1>,
        compute: compute!(highest),
        make: stream::step::<highest::State>,
    },
    Def {
        name: "hma",
        version: 1,
        title: "Hull moving average",
        short: "HMA",
        description: "Hull moving average (low-lag, smoothed).",
        category: "Moving Average",
        source: Close,
        pane: Overlay,
        legend: &[Param("period"), Text("close")],
        plots: &[Plot {
            name: "hma",
            title: "HMA",
            kind: Line,
            color: "#2962FF",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<hma::Params>,
        schema: || json!({"properties": {"period": {"maximum": 500, "minimum": 2, "type": "integer", "default": 9, "title": "Length"}}, "required": ["period"], "type": "object", "x-order": ["period", "source", "calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(hma),
        make: stream::step::<hma::State>,
    },
    Def {
        name: "hv",
        version: 1,
        title: "Historical volatility",
        short: "HV",
        description: "Annualized standard deviation of log returns, in percent.",
        category: "Volatility",
        source: Close,
        pane: Own,
        legend: &[Param("length")],
        plots: &[Plot {
            name: "hv",
            title: "HV",
            kind: Line,
            color: "#2962FF",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: Some(2),
        paints: &[],
        defaults: defaults::<hv::Params>,
        schema: || json!({"properties": {"length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 10, "title": "Length"}}, "required": ["length"], "type": "object", "x-order": ["length", "calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(hv),
        make: stream::step::<hv::State>,
    },
    Def {
        name: "ichimoku",
        version: 1,
        title: "Ichimoku cloud",
        short: "Ichimoku",
        description: "Ichimoku Cloud — five-line trend system with a displaced, bi-color cloud (Senkou span A/B).",
        category: "Trend",
        source: Close,
        pane: Overlay,
        legend: &[
            Param("conversion_length"),
            Param("base_length"),
            Param("leading_span_b_length"),
            Param("displacement"),
        ],
        plots: &[
            Plot {
                name: "tenkan",
                title: "Conversion Line",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "kijun",
                title: "Base Line",
                kind: Line,
                color: "#B71C1C",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "chikou",
                title: "Lagging Span",
                kind: Line,
                color: "#43A047",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "senkou_a",
                title: "Leading Span A",
                kind: Line,
                color: "#A5D6A7",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "senkou_b",
                title: "Leading Span B",
                kind: Line,
                color: "#EF9A9A",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "kumo_upper",
                title: "Kumo Cloud Upper Line",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: false,
                unit: None,
            },
            Plot {
                name: "kumo_lower",
                title: "Kumo Cloud Lower Line",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: false,
                unit: None,
            },
        ],
        levels: &[],
        fills: &[Fill {
            title: "Cloud Fill",
            between: Plots(3, 4),
            color: "#43a047",
            alpha: 0.1,
        }],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[Paint::Fill {
            fill: 0,
            rule: Rule::Above(3, 4),
            colors: &["#43a047", "#f44336"],
        }],
        defaults: defaults::<ichimoku::Params>,
        schema: || json!({"properties": {"base_length": {"maximum": 400, "minimum": 1, "type": "integer", "default": 26, "title": "Base Line Length"}, "conversion_length": {"maximum": 200, "minimum": 1, "type": "integer", "default": 9, "title": "Conversion Line Length"}, "displacement": {"maximum": 200, "minimum": 1, "type": "integer", "default": 26, "title": "Lagging Span"}, "leading_span_b_length": {"maximum": 400, "minimum": 1, "type": "integer", "default": 52, "title": "Leading Span B Length"}}, "required": ["conversion_length", "base_length", "leading_span_b_length", "displacement"], "type": "object", "x-order": ["conversion_length", "base_length", "leading_span_b_length", "displacement"]}),
        offsets: ichimoku_offsets,
        compute: compute!(ichimoku),
        make: stream::step::<ichimoku::State>,
    },
    Def {
        name: "iv",
        version: 1,
        title: "Implied volatility",
        short: "Implied volatility",
        description: "The underlying's implied volatility off its options, in percent, with its historical volatility beside it. A daily bar carries the value published before it, one session behind Cboe's own chart.",
        category: "Volatility",
        source: Close,
        pane: Own,
        legend: &[],
        plots: &[
            Plot {
                name: "iv",
                title: "IV",
                kind: Step,
                color: "#2962ff",
                width: 1,
                visible: true,
                unit: Some("percent"),
            },
            Plot {
                name: "hist",
                title: "HV",
                kind: Step,
                color: "#ff9800",
                width: 1,
                visible: true,
                unit: Some("percent"),
            },
        ],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: iv::products,
        precision: None,
        paints: &[],
        defaults: defaults::<iv::Params>,
        schema: || json!({"properties": {"hv": {"type": "boolean", "default": true, "title": "Historical volatility"}}, "required": ["hv"], "type": "object", "x-order": ["hv", "offset", "calc", "calc_closes"]}),
        offsets: zero::<2>,
        compute: compute!(iv),
        make: stream::step::<iv::State>,
    },
    Def {
        name: "iv_percentile",
        version: 1,
        title: "IV percentile",
        short: "IV percentile",
        description: "The share of the past 252 sessions whose implied volatility closed below the last published, in percent. A daily bar carries the value published before it, one session behind Cboe's own chart.",
        category: "Volatility",
        source: Close,
        pane: Own,
        legend: &[],
        plots: &[Plot {
            name: "percentile",
            title: "IV percentile",
            kind: Step,
            color: "#2962ff",
            width: 1,
            visible: true,
            unit: Some("percent"),
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: iv_percentile::products,
        precision: None,
        paints: &[],
        defaults: defaults::<iv_percentile::Params>,
        schema: || json!({"properties": {}, "required": [], "type": "object", "x-order": ["offset", "calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(iv_percentile),
        make: stream::step::<iv_percentile::State>,
    },
    Def {
        name: "iv_rank",
        version: 1,
        title: "IV rank",
        short: "IV rank",
        description: "Where implied volatility sits between its 52-week low and high, 0 to 100. A daily bar carries the value published before it, one session behind Cboe's own chart.",
        category: "Volatility",
        source: Close,
        pane: Own,
        legend: &[],
        plots: &[Plot {
            name: "rank",
            title: "IV rank",
            kind: Step,
            color: "#2962ff",
            width: 1,
            visible: true,
            unit: Some("percent"),
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: iv_rank::products,
        precision: None,
        paints: &[],
        defaults: defaults::<iv_rank::Params>,
        schema: || json!({"properties": {}, "required": [], "type": "object", "x-order": ["offset", "calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(iv_rank),
        make: stream::step::<iv_rank::State>,
    },
    Def {
        name: "kama",
        version: 1,
        title: "Kaufman's adaptive moving average",
        short: "KAMA",
        description: "A moving average that speeds up in trends and slows in noise, by the efficiency ratio.",
        category: "Moving Average",
        source: Close,
        pane: Overlay,
        legend: &[
            Text("close"),
            Param("er_length"),
            Param("fast_length"),
            Param("slow_length"),
        ],
        plots: &[Plot {
            name: "kama",
            title: "KAMA",
            kind: Line,
            color: "#2962FF",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<kama::Params>,
        schema: || json!({"properties": {"er_length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 10, "title": "ER length"}, "fast_length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 2, "title": "Fast length"}, "slow_length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 30, "title": "Slow length"}}, "required": ["er_length", "fast_length", "slow_length"], "type": "object", "x-order": ["source", "er_length", "fast_length", "slow_length", "calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(kama),
        make: stream::step::<kama::State>,
    },
    Def {
        name: "kcw",
        version: 1,
        title: "KC Width",
        short: "KC Width",
        description: "Keltner Channel Width — channel spread relative to the basis.",
        category: "Volatility",
        source: Close,
        pane: Own,
        legend: &[Param("mult"), Param("period")],
        plots: &[Plot {
            name: "kcw",
            title: "kcw",
            kind: Line,
            color: "",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<kcw::Params>,
        schema: || json!({"properties": {"mult": {"maximum": 10.0, "minimum": 0.1, "type": "number"}, "period": {"maximum": 500, "minimum": 2, "type": "integer"}, "use_true_range": {"type": "boolean"}}, "required": ["period", "mult", "use_true_range"], "type": "object"}),
        offsets: zero::<1>,
        compute: compute!(kcw),
        make: stream::step::<kcw::State>,
    },
    Def {
        name: "keltner",
        version: 1,
        title: "Keltner channels",
        short: "KC",
        description: "Keltner Channels — an EMA or SMA basis with an ATR, true-range or range envelope.",
        category: "Volatility",
        source: Close,
        pane: Overlay,
        legend: &[Param("period"), Param("mult"), Text("close")],
        plots: &[
            Plot {
                name: "upper",
                title: "Upper",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "basis",
                title: "Basis",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "lower",
                title: "Lower",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[],
        fills: &[Fill {
            title: "Background",
            between: Plots(0, 2),
            color: "#2196F3",
            alpha: 0.05,
        }],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<keltner::Params>,
        schema: || json!({"properties": {"period": {"maximum": 500, "minimum": 1, "type": "integer", "default": 20, "title": "Length"}, "mult": {"type": "number", "default": 2.0, "title": "Multiplier"}, "use_ema": {"type": "boolean", "default": true, "title": "Use Exponential MA"}, "bands_style": {"type": "string", "enum": ["atr", "tr", "range"], "x-titles": ["Average True Range", "True Range", "Range"], "default": "atr", "title": "Bands Style"}, "atr_length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 10, "title": "ATR Length"}}, "required": ["period", "mult", "use_ema", "bands_style", "atr_length"], "type": "object", "x-order": ["period", "mult", "source", "use_ema", "bands_style", "atr_length", "calc", "calc_closes"]}),
        offsets: zero::<3>,
        compute: compute!(keltner),
        make: stream::step::<keltner::State>,
    },
    Def {
        name: "klinger",
        version: 1,
        title: "Klinger oscillator",
        short: "Klinger oscillator",
        description: "Klinger Oscillator — EMA 34 minus EMA 55 of signed volume, and its 13 EMA.",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[],
        plots: &[
            Plot {
                name: "kvo",
                title: "Klinger Oscillator",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "signal",
                title: "Signal",
                kind: Line,
                color: "#43A047",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<klinger::Params>,
        schema: || json!({"properties": {}, "required": [], "type": "object", "x-order": ["calc", "calc_closes"]}),
        offsets: zero::<2>,
        compute: compute!(klinger),
        make: stream::step::<klinger::State>,
    },
    Def {
        name: "kst",
        version: 1,
        title: "Know sure thing",
        short: "KST",
        description: "Weighted sum of four smoothed rates of change, with a signal line.",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[
            Param("roc_length1"),
            Param("roc_length2"),
            Param("roc_length3"),
            Param("roc_length4"),
            Param("sma_length1"),
            Param("sma_length2"),
            Param("sma_length3"),
            Param("sma_length4"),
            Param("signal_length"),
        ],
        plots: &[
            Plot {
                name: "kst",
                title: "KST",
                kind: Line,
                color: "#009688",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "signal",
                title: "Signal",
                kind: Line,
                color: "#f44336",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[Level {
            value: 0.0,
            color: "#787b86",
            title: "Zero",
            dash: Dashed,
        }],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: Some(4),
        paints: &[],
        defaults: defaults::<kst::Params>,
        schema: || json!({"properties": {"roc_length1": {"maximum": 500, "minimum": 1, "type": "integer", "default": 10, "title": "ROC Length #1"}, "roc_length2": {"maximum": 500, "minimum": 1, "type": "integer", "default": 15, "title": "ROC Length #2"}, "roc_length3": {"maximum": 500, "minimum": 1, "type": "integer", "default": 20, "title": "ROC Length #3"}, "roc_length4": {"maximum": 500, "minimum": 1, "type": "integer", "default": 30, "title": "ROC Length #4"}, "signal_length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 9, "title": "Signal Line Length"}, "sma_length1": {"maximum": 500, "minimum": 1, "type": "integer", "default": 10, "title": "SMA Length #1"}, "sma_length2": {"maximum": 500, "minimum": 1, "type": "integer", "default": 10, "title": "SMA Length #2"}, "sma_length3": {"maximum": 500, "minimum": 1, "type": "integer", "default": 10, "title": "SMA Length #3"}, "sma_length4": {"maximum": 500, "minimum": 1, "type": "integer", "default": 15, "title": "SMA Length #4"}}, "required": ["roc_length1", "roc_length2", "roc_length3", "roc_length4", "sma_length1", "sma_length2", "sma_length3", "sma_length4", "signal_length"], "type": "object", "x-order": ["roc_length1", "roc_length2", "roc_length3", "roc_length4", "sma_length1", "sma_length2", "sma_length3", "sma_length4", "signal_length", "calc", "calc_closes"]}),
        offsets: zero::<2>,
        compute: compute!(kst),
        make: stream::step::<kst::State>,
    },
    Def {
        name: "lowest",
        version: 1,
        title: "Lowest",
        short: "Lowest",
        description: "Lowest value of the source over N bars.",
        category: "Volatility",
        source: Close,
        pane: Overlay,
        legend: &[Param("period")],
        plots: &[Plot {
            name: "lowest",
            title: "lowest",
            kind: Line,
            color: "",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<lowest::Params>,
        schema: || json!({"type": "object", "properties": {"period": {"type": "integer", "minimum": 1, "maximum": 500}}, "required": ["period"]}),
        offsets: zero::<1>,
        compute: compute!(lowest),
        make: stream::step::<lowest::State>,
    },
    Def {
        name: "lsma",
        version: 1,
        title: "Least squares moving average",
        short: "LSMA",
        description: "The end of a least-squares line fitted over the length.",
        category: "Moving Average",
        source: Close,
        pane: Overlay,
        legend: &[Param("length"), Param("offset"), Text("close")],
        plots: &[Plot {
            name: "lsma",
            title: "LSMA",
            kind: Line,
            color: "#2962FF",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<lsma::Params>,
        schema: || {
            let d = lsma::Params::default();
            json!({
                "properties": {
                    "length": {"maximum": 500, "minimum": 1, "type": "integer", "default": d.length, "title": "Length"},
                    "offset": {"maximum": 500, "minimum": -500, "type": "integer", "default": d.offset, "title": "Offset"},
                },
                "required": ["length", "offset"],
                "type": "object",
                "x-order": ["length", "offset", "source", "calc", "calc_closes"],
            })
        },
        offsets: zero::<1>,
        compute: compute!(lsma),
        make: stream::step::<lsma::State>,
    },
    Def {
        name: "ma_cross",
        version: 1,
        title: "Moving average crossover",
        short: "Moving average crossover",
        description: "A short and a long simple moving average of close, and a cross mark on the short one where they cross.",
        category: "Moving Average",
        source: Close,
        pane: Overlay,
        legend: &[Param("short_length"), Param("long_length")],
        plots: &[
            Plot {
                name: "short",
                title: "Short MA",
                kind: Line,
                color: "#FF6D00",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "long",
                title: "Long MA",
                kind: Line,
                color: "#43A047",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "cross",
                title: "Cross",
                kind: Cross,
                color: "#2962FF",
                width: 4,
                visible: true,
                unit: None,
            },
        ],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<ma_cross::Params>,
        schema: || {
            let d = ma_cross::Params::default();
            json!({
                "properties": {
                    "short_length": {"maximum": 500, "minimum": 1, "type": "integer", "default": d.short_length, "title": "Short MA Length"},
                    "long_length": {"maximum": 500, "minimum": 1, "type": "integer", "default": d.long_length, "title": "Long MA Length"},
                },
                "required": ["short_length", "long_length"],
                "type": "object",
                "x-order": ["short_length", "long_length", "calc", "calc_closes"],
            })
        },
        offsets: zero::<3>,
        compute: compute!(ma_cross),
        make: stream::step::<ma_cross::State>,
    },
    Def {
        name: "ma_ribbon",
        version: 1,
        title: "Moving average ribbon",
        short: "MA ribbon",
        description: "Four moving averages, each its own kind, source and length.",
        category: "Moving Average",
        source: Close,
        pane: Overlay,
        legend: &[
            Word("ma1_type", MA_WORDS),
            Param("ma1_length"),
            Word("ma2_type", MA_WORDS),
            Param("ma2_length"),
            Word("ma3_type", MA_WORDS),
            Param("ma3_length"),
            Word("ma4_type", MA_WORDS),
            Param("ma4_length"),
        ],
        plots: &[
            Plot {
                name: "ma1",
                title: "MA #1",
                kind: Line,
                color: "#F6C309",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "ma2",
                title: "MA #2",
                kind: Line,
                color: "#FB9800",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "ma3",
                title: "MA #3",
                kind: Line,
                color: "#FB6500",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "ma4",
                title: "MA #4",
                kind: Line,
                color: "#F60C0C",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<ma_ribbon::Params>,
        schema: || {
            let d = defaults::<ma_ribbon::Params>();
            let (mut properties, mut keys) = (serde_json::Map::new(), Vec::new());
            for k in 1..=4 {
                let (show, kind, source, length) = (
                    format!("show_ma{k}"),
                    format!("ma{k}_type"),
                    format!("ma{k}_source"),
                    format!("ma{k}_length"),
                );
                let inline = format!("MA #{k}");
                // One inline row: the checkbox is titled, the rest take its row and grey with it.
                properties.insert(show.clone(), json!({"type": "boolean", "default": d[&show], "title": inline, "x-inline": inline}));
                properties.insert(kind.clone(), json!({"type": "string", "enum": MA_WORDS.iter().map(|w| w.0).collect::<Vec<_>>(), "x-titles": MA_WORDS.iter().map(|w| w.1).collect::<Vec<_>>(), "default": d[&kind], "x-inline": inline, "x-active": show}));
                properties.insert(source.clone(), json!({"type": "string", "enum": Source::WORDS, "x-titles": Source::TITLES, "default": d[&source], "x-inline": inline, "x-active": show}));
                properties.insert(length.clone(), json!({"type": "integer", "minimum": 1, "maximum": 500, "default": d[&length], "x-inline": inline, "x-active": show}));
                keys.extend([show, kind, source, length]);
            }
            let mut order = keys.clone();
            order.extend(["calc".to_string(), "calc_closes".to_string()]);
            json!({"properties": properties, "required": keys, "type": "object", "x-order": order})
        },
        offsets: zero::<4>,
        compute: compute!(ma_ribbon),
        make: stream::step::<ma_ribbon::State>,
    },
    Def {
        name: "macd",
        version: 1,
        title: "Moving average convergence divergence",
        short: "MACD",
        description: "MACD — fast/slow MA divergence, signal line, histogram.",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[Text("close"), Param("fast"), Param("slow"), Param("signal")],
        plots: &[
            Plot {
                name: "hist",
                title: "Histogram",
                kind: Columns,
                color: "",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "macd",
                title: "MACD",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "signal",
                title: "Signal line",
                kind: Line,
                color: "#FF6D00",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[Level {
            value: 0.0,
            color: "#787b8680",
            title: "Zero",
            dash: Dashed,
        }],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[Paint::Plot {
            plot: 0,
            rule: Rule::Momentum,
            colors: &["#26a69a", "#b2dfdb", "#ffcdd2", "#ff5252"],
        }],
        defaults: defaults::<macd::Params>,
        schema: oscillator_schema,
        offsets: zero::<3>,
        compute: compute!(macd),
        make: stream::step::<macd::State>,
    },
    Def {
        name: "mass_index",
        version: 1,
        title: "Mass index",
        short: "Mass index",
        description: "Sum of the ratio of a single to a double EMA of the high − low range: range expansion.",
        category: "Volatility",
        source: Close,
        pane: Own,
        legend: &[Param("length")],
        plots: &[Plot {
            name: "mi",
            title: "Mass Index",
            kind: Line,
            color: "#2962FF",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: Some(2),
        paints: &[],
        defaults: defaults::<mass_index::Params>,
        schema: || json!({"properties": {"length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 10, "title": "Length"}}, "required": ["length"], "type": "object", "x-order": ["length", "calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(mass_index),
        make: stream::step::<mass_index::State>,
    },
    Def {
        name: "mcginley",
        version: 1,
        title: "McGinley dynamic",
        short: "McGinley dynamic",
        description: "A moving average that adjusts its speed to the market's.",
        category: "Moving Average",
        source: Close,
        pane: Overlay,
        legend: &[Param("length")],
        plots: &[Plot {
            name: "mg",
            title: "McGinley Dynamic",
            kind: Line,
            color: "#2962FF",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<mcginley::Params>,
        schema: || {
            let d = mcginley::Params::default();
            json!({
                "properties": {
                    "length": {"maximum": 500, "minimum": 1, "type": "integer", "default": d.length, "title": "Length"},
                },
                "required": ["length"],
                "type": "object",
                "x-order": ["length", "calc", "calc_closes"],
            })
        },
        offsets: zero::<1>,
        compute: compute!(mcginley),
        make: stream::step::<mcginley::State>,
    },
    Def {
        name: "median",
        version: 1,
        title: "Median",
        short: "Median",
        description: "Rolling median of the source (nearest rank), ATR bands around it and its EMA.",
        category: "Trend",
        source: Hl2,
        pane: Overlay,
        legend: &[
            Text("hl2"),
            Param("length"),
            Param("atr_length"),
            Param("atr_mult"),
        ],
        plots: &[
            Plot {
                name: "median",
                title: "Median",
                kind: Line,
                color: "#F23645",
                width: 3,
                visible: true,
                unit: None,
            },
            Plot {
                name: "upper",
                title: "Upper Band",
                kind: Line,
                color: "#00E676",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "lower",
                title: "Lower Band",
                kind: Line,
                color: "#E040FB",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "median_ema",
                title: "Median EMA",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[],
        fills: &[Fill {
            title: "Fill color",
            between: Plots(0, 3),
            color: "#00E676E6",
            alpha: 0.9,
        }],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[Paint::Fill {
            fill: 0,
            rule: Rule::Above(0, 3),
            colors: &["#00E676E6", "#E040FBE6"],
        }],
        defaults: defaults::<median::Params>,
        schema: || {
            let d = median::Params::default();
            json!({
                "properties": {
                    "length": {"maximum": 500, "minimum": 1, "type": "integer", "default": d.length, "title": "Median Length"},
                    "atr_length": {"maximum": 500, "minimum": 1, "type": "integer", "default": d.atr_length, "title": "ATR Length"},
                    "atr_mult": {"maximum": 100, "minimum": 0, "type": "integer", "default": d.atr_mult, "title": "ATR Multiplier"},
                },
                "required": ["length", "atr_length", "atr_mult"],
                "type": "object",
                "x-order": ["source", "length", "atr_length", "atr_mult", "calc", "calc_closes"],
                "x-settings": {"source": {"title": "Median Source"}},
            })
        },
        offsets: zero::<4>,
        compute: compute!(median),
        make: stream::step::<median::State>,
    },
    Def {
        name: "mfi",
        version: 1,
        title: "Money flow index",
        short: "MFI",
        description: "Money Flow Index — volume-weighted momentum on a 0–100 scale.",
        category: "Momentum",
        source: Hlc3,
        pane: Own,
        legend: &[Param("length")],
        plots: &[Plot {
            name: "mfi",
            title: "MF",
            kind: Line,
            color: "#7E57C2",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[
            Level {
                value: 80.0,
                color: "#787b86",
                title: "Overbought",
                dash: Dashed,
            },
            Level {
                value: 50.0,
                color: "#787b8680",
                title: "Middle Band",
                dash: Dashed,
            },
            Level {
                value: 20.0,
                color: "#787b86",
                title: "Oversold",
                dash: Dashed,
            },
        ],
        fills: &[Fill {
            title: "Background",
            between: Levels(0, 2),
            color: "#7E57C2",
            alpha: 0.1,
        }],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: Some(2),
        paints: &[],
        defaults: defaults::<mfi::Params>,
        schema: || json!({"properties": {"length": {"maximum": 2000, "minimum": 1, "type": "integer", "default": 14, "title": "Length"}}, "required": ["length"], "type": "object", "x-order": ["length", "calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(mfi),
        make: stream::step::<mfi::State>,
    },
    Def {
        name: "momentum",
        version: 1,
        title: "Momentum",
        short: "Mom",
        description: "Momentum — close minus close N bars ago.",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[Param("length"), Text("close")],
        plots: &[Plot {
            name: "mom",
            title: "MOM",
            kind: Line,
            color: "#2962FF",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<momentum::Params>,
        schema: || json!({"properties": {"length": {"maximum": 200, "minimum": 1, "type": "integer", "default": 10, "title": "Length"}}, "required": ["length"], "type": "object", "x-order": ["length", "source", "calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(momentum),
        make: stream::step::<momentum::State>,
    },
    Def {
        name: "nvi",
        version: 1,
        title: "Negative volume index",
        short: "NVI",
        description: "Compounds the close's change on bars whose volume fell, with its EMA.",
        category: "Volume",
        source: Close,
        pane: Own,
        legend: &[Param("ema_length")],
        plots: &[
            Plot {
                name: "nvi",
                title: "NVI",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "ema",
                title: "NVI-based EMA",
                kind: Line,
                color: "#ff9800",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<nvi::Params>,
        schema: || json!({"properties": {"ema_length": {"maximum": 1000, "minimum": 1, "type": "integer", "default": 255, "title": "EMA length"}}, "required": ["ema_length"], "type": "object", "x-order": ["ema_length", "calc", "calc_closes"]}),
        offsets: zero::<2>,
        compute: compute!(nvi),
        make: stream::step::<nvi::State>,
    },
    Def {
        name: "obv",
        version: 1,
        title: "On-balance volume",
        short: "OBV",
        description: "Running total of volume, added on up closes and taken on down closes.",
        category: "Volume",
        source: Close,
        pane: Own,
        legend: &[],
        plots: &[
            Plot {
                name: "obv",
                title: "OnBalanceVolume",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "ma",
                title: "OBV-based MA",
                kind: Line,
                color: "#FDD835",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "bb_upper",
                title: "Upper Bollinger Band",
                kind: Line,
                color: "#4CAF50",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "bb_lower",
                title: "Lower Bollinger Band",
                kind: Line,
                color: "#4CAF50",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[],
        fills: &[Fill {
            title: "Bollinger Bands Background Fill",
            between: Plots(2, 3),
            color: "#4CAF50",
            alpha: 0.1,
        }],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<obv::Params>,
        schema: || {
            let d = obv::Params::default();
            json!({"properties": smoothing::properties(d.ma_type, d.ma_length, d.bb_mult), "required": ["ma_type", "ma_length", "bb_mult"], "type": "object", "x-order": ["ma_type", "ma_length", "bb_mult", "calc", "calc_closes"]})
        },
        offsets: zero::<4>,
        compute: compute!(obv),
        make: stream::step::<obv::State>,
    },
    Def {
        name: "opening_range",
        version: 1,
        title: "Opening Range",
        short: "Opening Range",
        description: "Opening Range — running high/low of RTH bars in the first N minutes after the open; freezes once the window closes. Requires an intraday chart.",
        category: "Session",
        source: Close,
        pane: Overlay,
        legend: &[Param("minutes")],
        plots: &[
            Plot {
                name: "or_high",
                title: "or_high",
                kind: LineBreaks,
                color: "",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "or_low",
                title: "or_low",
                kind: LineBreaks,
                color: "",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[],
        fills: &[],
        min_sessions: 2,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<opening_range::Params>,
        schema: || json!({"properties": {"minutes": {"maximum": 240, "minimum": 1, "type": "integer"}}, "required": ["minutes"], "type": "object"}),
        offsets: zero::<2>,
        compute: compute!(opening_range),
        make: stream::step::<opening_range::State>,
    },
    Def {
        name: "parabolic_sar",
        version: 1,
        title: "Parabolic SAR",
        short: "SAR",
        description: "Parabolic SAR — Wilder's stop-and-reverse trend-following system; dots trail below (uptrend) or above (downtrend) price.",
        category: "Trend",
        source: Close,
        pane: Overlay,
        legend: &[Param("start"), Param("increment"), Param("maximum")],
        plots: &[Plot {
            name: "sar",
            title: "ParabolicSAR",
            kind: Cross,
            color: "#2962FF",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<parabolic_sar::Params>,
        schema: || json!({"properties": {"increment": {"maximum": 1.0, "minimum": 0.001, "type": "number", "default": 0.02, "title": "Increment"}, "maximum": {"maximum": 1.0, "minimum": 0.001, "type": "number", "default": 0.2, "title": "Max value"}, "start": {"maximum": 1.0, "minimum": 0.001, "type": "number", "default": 0.02, "title": "Start"}}, "required": ["start", "increment", "maximum"], "type": "object", "x-order": ["start", "increment", "maximum", "calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(parabolic_sar),
        make: stream::step::<parabolic_sar::State>,
    },
    Def {
        name: "pivot_point_levels",
        version: 1,
        title: "Pivot points standard",
        short: "Pivots",
        description: "Pivot Points Standard — support/resistance levels (P, R1-R5, S1-S5 by type) from the prior day, week, month or longer period, drawn as lines and labels; daily-based reads the vendor's daily bars, off the chart's own bars, extended hours included, on a chart up to a day. Auto is daily on bars up to 15 minutes, weekly on longer intraday ones and monthly from a day. P, R1-R3 and S1-S3 are its plots, hidden.",
        category: "Session",
        source: Close,
        pane: Overlay,
        legend: &[
            Word(
                "kind",
                &[
                    ("traditional", "Traditional"),
                    ("fibonacci", "Fibonacci"),
                    ("woodie", "Woodie"),
                    ("classic", "Classic"),
                    ("dm", "DM"),
                    ("camarilla", "Camarilla"),
                ],
            ),
            Word(
                "anchor",
                &[
                    ("auto", "Auto"),
                    ("daily", "Daily"),
                    ("weekly", "Weekly"),
                    ("monthly", "Monthly"),
                    ("quarterly", "Quarterly"),
                    ("yearly", "Yearly"),
                    ("biyearly", "Biyearly"),
                    ("triyearly", "Triyearly"),
                    ("quinquennially", "Quinquennially"),
                    ("decennially", "Decennially"),
                ],
            ),
        ],
        plots: &[
            Plot {
                name: "p",
                title: "P",
                kind: LineBreaks,
                color: pivot_point_levels::LEVEL_COLOR,
                width: 1,
                visible: false,
                unit: None,
            },
            Plot {
                name: "r1",
                title: "R1",
                kind: LineBreaks,
                color: pivot_point_levels::LEVEL_COLOR,
                width: 1,
                visible: false,
                unit: None,
            },
            Plot {
                name: "r2",
                title: "R2",
                kind: LineBreaks,
                color: pivot_point_levels::LEVEL_COLOR,
                width: 1,
                visible: false,
                unit: None,
            },
            Plot {
                name: "r3",
                title: "R3",
                kind: LineBreaks,
                color: pivot_point_levels::LEVEL_COLOR,
                width: 1,
                visible: false,
                unit: None,
            },
            Plot {
                name: "s1",
                title: "S1",
                kind: LineBreaks,
                color: pivot_point_levels::LEVEL_COLOR,
                width: 1,
                visible: false,
                unit: None,
            },
            Plot {
                name: "s2",
                title: "S2",
                kind: LineBreaks,
                color: pivot_point_levels::LEVEL_COLOR,
                width: 1,
                visible: false,
                unit: None,
            },
            Plot {
                name: "s3",
                title: "S3",
                kind: LineBreaks,
                color: pivot_point_levels::LEVEL_COLOR,
                width: 1,
                visible: false,
                unit: None,
            },
        ],
        levels: &[],
        fills: &[],
        min_sessions: 3,
        daily: Daily::Based,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<pivot_point_levels::Params>,
        schema: || {
            let (labels, levels) = ("Pane labels", "Levels");
            let color = |title: &str, row: &str| json!({"type": "string", "format": "color", "default": pivot_point_levels::LEVEL_COLOR, "title": title, "x-group": levels, "x-inline": row});
            let show = |row: &str| json!({"type": "boolean", "default": true, "x-group": levels, "x-inline": row});
            let mut properties = json!({
                "kind": {"type": "string", "enum": ["traditional", "fibonacci", "woodie", "classic", "dm", "camarilla"], "x-titles": ["Traditional", "Fibonacci", "Woodie", "Classic", "DM", "Camarilla"], "default": "traditional", "title": "Type"},
                "anchor": {"type": "string", "enum": ["auto", "daily", "weekly", "monthly", "quarterly", "yearly", "biyearly", "triyearly", "quinquennially", "decennially"], "x-titles": ["Auto", "Daily", "Weekly", "Monthly", "Quarterly", "Yearly", "Biyearly", "Triyearly", "Quinquennially", "Decennially"], "default": "auto", "title": "Pivots timeframe"},
                "back": {"type": "integer", "minimum": 1, "default": 15, "title": "Number of pivots back"},
                "daily_based": {"type": "boolean", "default": true, "title": "Use daily-based values", "x-tooltip": "When not selected, the indicator uses intraday data instead of EOD data on intraday charts. If the chart includes data from extended hours, the pivot level calculation takes that data into account. If intraday OHLC values differ from EOD values (normal for stocks), the calculated pivot levels will also differ."},
                "labels": {"type": "boolean", "default": true, "title": "Show labels", "x-group": labels},
                "prices": {"type": "boolean", "default": true, "title": "Show prices", "x-group": labels},
                "labels_at": {"type": "string", "enum": ["left", "right"], "x-titles": ["Left", "Right"], "default": "left", "title": "Labels position", "x-group": labels},
                "width": {"type": "integer", "minimum": 1, "maximum": 4, "default": 1, "title": "Line width", "x-group": levels},
                "p_color": color("P", "p"),
                "p": show("p"),
            });
            let mut order = vec![
                "kind",
                "anchor",
                "back",
                "daily_based",
                "labels",
                "prices",
                "labels_at",
                "width",
                "p_color",
                "p",
            ];
            for (s, r, sc, rc, row) in [
                ("s1", "r1", "s1_color", "r1_color", "1"),
                ("s2", "r2", "s2_color", "r2_color", "2"),
                ("s3", "r3", "s3_color", "r3_color", "3"),
                ("s4", "r4", "s4_color", "r4_color", "4"),
                ("s5", "r5", "s5_color", "r5_color", "5"),
            ] {
                properties[sc] = color(&s.to_uppercase(), row);
                properties[s] = show(row);
                properties[rc] = color(&r.to_uppercase(), row);
                properties[r] = show(row);
                order.extend([sc, s, rc, r]);
            }
            json!({"type": "object", "properties": properties, "required": order, "x-order": order})
        },
        offsets: zero::<7>,
        compute: compute!(pivot_point_levels),
        make: stream::step::<pivot_point_levels::State>,
    },
    Def {
        name: "pmo",
        version: 1,
        title: "Price momentum oscillator",
        short: "PMO",
        description: "Price Momentum Oscillator — double-smoothed rate-of-change (DecisionPoint).",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[
            Text("close"),
            Param("length1"),
            Param("length2"),
            Param("signal_length"),
        ],
        plots: &[
            Plot {
                name: "pmo",
                title: "PMO",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "signal",
                title: "Signal",
                kind: Line,
                color: "#FF6D00",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[Level {
            value: 0.0,
            color: "#808080",
            title: "Zero",
            dash: Dashed,
        }],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<pmo::Params>,
        schema: || json!({"properties": {"length1": {"maximum": 200, "minimum": 1, "type": "integer", "default": 35, "title": "Length 1"}, "length2": {"maximum": 200, "minimum": 1, "type": "integer", "default": 20, "title": "Length 2"}, "signal_length": {"maximum": 200, "minimum": 1, "type": "integer", "default": 10, "title": "Signal length"}}, "required": ["length1", "length2", "signal_length"], "type": "object", "x-order": ["source", "length1", "length2", "signal_length", "calc", "calc_closes"]}),
        offsets: zero::<2>,
        compute: compute!(pmo),
        make: stream::step::<pmo::State>,
    },
    Def {
        name: "ppo",
        version: 1,
        title: "Price oscillator",
        short: "PPO",
        description: "Percentage Price Oscillator — MA-spread %, signal + histogram.",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[Text("close"), Param("fast"), Param("slow"), Param("signal")],
        plots: &[
            Plot {
                name: "hist",
                title: "Histogram",
                kind: Columns,
                color: "",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "ppo",
                title: "PPO",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "signal",
                title: "Signal line",
                kind: Line,
                color: "#FF6D00",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[Level {
            value: 0.0,
            color: "#787b8680",
            title: "Zero",
            dash: Dashed,
        }],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[Paint::Plot {
            plot: 0,
            rule: Rule::Momentum,
            colors: &["#26a69a", "#b2dfdb", "#ffcdd2", "#ff5252"],
        }],
        defaults: defaults::<ppo::Params>,
        schema: oscillator_schema,
        offsets: zero::<3>,
        compute: compute!(ppo),
        make: stream::step::<ppo::State>,
    },
    Def {
        name: "premarket_range",
        version: 1,
        title: "Premarket Range",
        short: "Premarket Range",
        description: "Premarket Range — running high/low of premarket bars, visible while the range forms; freezes at the regular-session open. Requires an intraday chart.",
        category: "Session",
        source: Close,
        pane: Overlay,
        legend: &[],
        plots: &[
            Plot {
                name: "pm_high",
                title: "pm_high",
                kind: LineBreaks,
                color: "",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "pm_low",
                title: "pm_low",
                kind: LineBreaks,
                color: "",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[],
        fills: &[],
        min_sessions: 2,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<premarket_range::Params>,
        schema: || json!({"properties": {}, "required": [], "type": "object"}),
        offsets: zero::<2>,
        compute: compute!(premarket_range),
        make: stream::step::<premarket_range::State>,
    },
    Def {
        name: "prior_day_levels",
        version: 1,
        title: "Prior Day Levels",
        short: "Prior Day Levels",
        description: "Prior Day Levels — the high/low/close of the vendor's daily bar of the trading day before, drawn across the current session (toggle each level independently). Requires an intraday chart.",
        category: "Session",
        source: Close,
        pane: Overlay,
        legend: &[],
        plots: &[
            Plot {
                name: "pdh",
                title: "pdh",
                kind: LineBreaks,
                color: "",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "pdl",
                title: "pdl",
                kind: LineBreaks,
                color: "",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "pdc",
                title: "pdc",
                kind: LineBreaks,
                color: "",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::Prior,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<prior_day_levels::Params>,
        schema: || json!({"properties": {"close": {"type": "boolean"}, "high": {"type": "boolean"}, "low": {"type": "boolean"}}, "required": ["high", "low", "close"], "type": "object"}),
        offsets: zero::<3>,
        compute: compute!(prior_day_levels),
        make: stream::step::<prior_day_levels::State>,
    },
    Def {
        name: "pullback_ma",
        version: 1,
        title: "Pullback to Rising MA",
        short: "Pullback to Rising MA",
        description: "Setup detector: price pulls back to a rising moving average and closes above it (verdict 0/1 plus evidence).",
        category: "Trend",
        source: Close,
        pane: Own,
        legend: &[Param("ma_period"), Param("touch_pct"), Param("trend_bars")],
        plots: &[
            Plot {
                name: "verdict",
                title: "verdict",
                kind: Columns,
                color: "",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "ma_slope_pct",
                title: "ma_slope_pct",
                kind: Line,
                color: "",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "low_vs_ma_pct",
                title: "low_vs_ma_pct",
                kind: Line,
                color: "",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "close_vs_ma_pct",
                title: "close_vs_ma_pct",
                kind: Line,
                color: "",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[Paint::Plot {
            plot: 0,
            rule: Rule::Sign,
            colors: &["up", "down"],
        }],
        defaults: defaults::<pullback_ma::Params>,
        schema: || json!({"properties": {"ma_period": {"maximum": 500, "minimum": 2, "type": "integer"}, "touch_pct": {"maximum": 10.0, "minimum": 0.0, "type": "number"}, "trend_bars": {"maximum": 100, "minimum": 1, "type": "integer"}}, "required": ["ma_period", "trend_bars", "touch_pct"], "type": "object"}),
        offsets: zero::<4>,
        compute: compute!(pullback_ma),
        make: stream::step::<pullback_ma::State>,
    },
    Def {
        name: "put_call",
        version: 1,
        title: "Put/call ratio",
        short: "Put/call ratio",
        description: "Put volume over call volume on the underlying's options, or put over call open interest.",
        category: "Volume",
        source: Close,
        pane: Own,
        legend: &[],
        plots: &[Plot {
            name: "ratio",
            title: "P/C",
            kind: Step,
            color: "#ff9800",
            width: 1,
            visible: true,
            unit: Some("ratio"),
        }],
        levels: &[Level {
            value: 1.0,
            color: "#787B8680",
            title: "Parity",
            dash: Dashed,
        }],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: put_call::products,
        precision: None,
        paints: &[],
        defaults: defaults::<put_call::Params>,
        schema: || json!({"properties": {"basis": {"type": "string", "enum": ["volume", "open_interest"], "x-titles": ["Volume", "Open interest"], "default": "volume", "title": "Basis"}}, "required": ["basis"], "type": "object", "x-order": ["basis", "offset", "calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(put_call),
        make: stream::step::<put_call::State>,
    },
    Def {
        name: "pvi",
        version: 1,
        title: "Positive volume index",
        short: "PVI",
        description: "Compounds the close's change on bars whose volume rose, with its EMA.",
        category: "Volume",
        source: Close,
        pane: Own,
        legend: &[Param("ema_length")],
        plots: &[
            Plot {
                name: "pvi",
                title: "PVI",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "ema",
                title: "PVI-based EMA",
                kind: Line,
                color: "#FF9800",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<pvi::Params>,
        schema: || json!({"properties": {"ema_length": {"maximum": 1000, "minimum": 1, "type": "integer", "default": 255, "title": "EMA length"}}, "required": ["ema_length"], "type": "object", "x-order": ["ema_length", "calc", "calc_closes"]}),
        offsets: zero::<2>,
        compute: compute!(pvi),
        make: stream::step::<pvi::State>,
    },
    Def {
        name: "pvo",
        version: 1,
        title: "Percentage volume oscillator",
        short: "PVO",
        description: "Percent spread of a fast and a slow volume average, signal and histogram.",
        category: "Volume",
        source: Close,
        pane: Own,
        legend: &[Param("fast"), Param("slow"), Param("signal")],
        plots: &[
            Plot {
                name: "hist",
                title: "Histogram",
                kind: Columns,
                color: "#26A69A",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "pvo",
                title: "PVO",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "signal",
                title: "Signal line",
                kind: Line,
                color: "#FF6D00",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[Level {
            value: 0.0,
            color: "#787b8680",
            title: "Zero",
            dash: Dashed,
        }],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[Paint::Plot {
            plot: 0,
            rule: Rule::Momentum,
            colors: &["#26A69A", "#B2DFDB", "#FFCDD2", "#FF5252"],
        }],
        defaults: defaults::<pvo::Params>,
        schema: || json!({"properties": {"fast": {"maximum": 500, "minimum": 1, "type": "integer", "default": 12, "title": "Fast length"}, "osc_type": {"enum": ["EMA", "SMA"], "type": "string", "default": "EMA", "title": "Oscillator MA type"}, "signal": {"maximum": 500, "minimum": 1, "type": "integer", "default": 9, "title": "Signal length"}, "signal_type": {"enum": ["EMA", "SMA"], "type": "string", "default": "EMA", "title": "Signal MA type"}, "slow": {"maximum": 500, "minimum": 1, "type": "integer", "default": 26, "title": "Slow length"}}, "required": ["fast", "slow", "signal", "osc_type", "signal_type"], "type": "object", "x-order": ["fast", "slow", "signal", "osc_type", "signal_type", "calc", "calc_closes"]}),
        offsets: zero::<3>,
        compute: compute!(pvo),
        make: stream::step::<pvo::State>,
    },
    Def {
        name: "pvt",
        version: 1,
        title: "Price-volume trend",
        short: "PVT",
        description: "Running total of volume times the close's percent change.",
        category: "Volume",
        source: Close,
        pane: Own,
        legend: &[],
        plots: &[Plot {
            name: "pvt",
            title: "PVT",
            kind: Line,
            color: "#2962FF",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<pvt::Params>,
        schema: || json!({"properties": {}, "required": [], "type": "object", "x-order": ["calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(pvt),
        make: stream::step::<pvt::State>,
    },
    Def {
        name: "pzo",
        version: 1,
        title: "Price Zone Oscillator",
        short: "Price Zone Oscillator",
        description: "Price Zone Oscillator — EMA-smoothed net close-direction as a percent of EMA(close).",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[Param("length")],
        plots: &[Plot {
            name: "pzo",
            title: "pzo",
            kind: Line,
            color: "",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<pzo::Params>,
        schema: || json!({"properties": {"length": {"maximum": 200, "minimum": 2, "type": "integer"}}, "required": ["length"], "type": "object"}),
        offsets: zero::<1>,
        compute: compute!(pzo),
        make: stream::step::<pzo::State>,
    },
    Def {
        name: "rci",
        version: 1,
        title: "Rank correlation index",
        short: "RCI",
        description: "RCI — Spearman rank correlation between price and time over a trailing window.",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[Text("close"), Param("length")],
        plots: &[
            Plot {
                name: "rci",
                title: "RCI",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "ma",
                title: "RCI-based MA",
                kind: Line,
                color: "#FDD835",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "bb_upper",
                title: "Upper Bollinger Band",
                kind: Line,
                color: "#4CAF50",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "bb_lower",
                title: "Lower Bollinger Band",
                kind: Line,
                color: "#4CAF50",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[
            Level {
                value: 0.0,
                color: "#808080",
                title: "Middle band",
                dash: Dashed,
            },
            Level {
                value: 80.0,
                color: "#808080",
                title: "Upper band",
                dash: Dashed,
            },
            Level {
                value: -80.0,
                color: "#808080",
                title: "Lower band",
                dash: Dashed,
            },
        ],
        fills: &[
            Fill {
                title: "Hlines Background",
                between: Levels(1, 2),
                color: "#2962FF",
                alpha: 0.1,
            },
            Fill {
                title: "Bollinger Bands Background Fill",
                between: Plots(2, 3),
                color: "#4CAF50",
                alpha: 0.1,
            },
        ],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<rci::Params>,
        schema: || {
            let d = rci::Params::default();
            let mut properties = smoothing::properties(d.ma_type, d.ma_length, d.bb_mult);
            properties.insert(
                "length".into(),
                json!({"maximum": 200, "minimum": 1, "type": "integer", "default": d.length, "title": "RCI Length"}),
            );
            json!({
                "properties": properties,
                "required": ["length", "ma_type", "ma_length", "bb_mult"],
                "type": "object",
                "x-order": ["source", "length", "ma_type", "ma_length", "bb_mult", "calc", "calc_closes"],
            })
        },
        offsets: zero::<4>,
        compute: compute!(rci),
        make: stream::step::<rci::State>,
    },
    Def {
        name: "rci_ribbon",
        version: 1,
        title: "RCI ribbon",
        short: "RCI ribbon",
        description: "Rank correlation index over a short, a middle and a long length.",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[
            Text("close"),
            Param("short_length"),
            Param("middle_length"),
            Param("long_length"),
        ],
        plots: &[
            Plot {
                name: "short",
                title: "Short RCI",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "middle",
                title: "Middle RCI",
                kind: Line,
                color: "#F23645",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "long",
                title: "Long RCI",
                kind: Line,
                color: "#4CAF50",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[
            Level {
                value: 0.0,
                color: "#808080",
                title: "Middle band",
                dash: Dashed,
            },
            Level {
                value: 80.0,
                color: "#808080",
                title: "Upper band",
                dash: Dashed,
            },
            Level {
                value: -80.0,
                color: "#808080",
                title: "Lower band",
                dash: Dashed,
            },
        ],
        fills: &[Fill {
            title: "Hlines Background",
            between: Levels(1, 2),
            color: "#2962FF",
            alpha: 0.1,
        }],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<rci_ribbon::Params>,
        schema: || json!({"properties": {"long_length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 50, "title": "Long RCI Length"}, "middle_length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 30, "title": "Middle RCI Length"}, "short_length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 10, "title": "Short RCI Length"}}, "required": ["short_length", "middle_length", "long_length"], "type": "object", "x-order": ["source", "short_length", "middle_length", "long_length", "calc", "calc_closes"]}),
        offsets: zero::<3>,
        compute: compute!(rci_ribbon),
        make: stream::step::<rci_ribbon::State>,
    },
    Def {
        name: "relative_volume",
        version: 1,
        title: "Relative volume at time",
        short: "Rel vol",
        description: "Relative Volume at Time — cumulative session volume at the current time-of-day, divided by the average of the same time-of-day cumulative volume over up to N prior complete sessions. An RTH-elapsed measure; premarket readings are unreliable on sparse names. Requires an intraday chart.",
        category: "Volume",
        source: Close,
        pane: Own,
        legend: &[Text("1D"), Param("length"), Text("Cumulative")],
        plots: &[Plot {
            name: "rvol",
            title: "Relative Volume Ratio",
            kind: Columns,
            color: "#4CAF504D",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[Level {
            value: 1.0,
            color: "#787B8680",
            title: "Level",
            dash: Dashed,
        }],
        fills: &[],
        min_sessions: 12,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[Paint::Plot {
            plot: 0,
            rule: Rule::Over(1),
            colors: &["#4CAF504D", "#F236454D"],
        }],
        defaults: defaults::<relative_volume::Params>,
        schema: || json!({"properties": {"length": {"maximum": 60, "minimum": 1, "type": "integer", "default": 10, "title": "Length"}}, "required": ["length"], "type": "object", "x-order": ["length"]}),
        offsets: zero::<1>,
        compute: compute!(relative_volume),
        make: stream::step::<relative_volume::State>,
    },
    Def {
        name: "rma",
        version: 1,
        title: "Smoothed moving average",
        short: "Smoothed MA",
        description: "Smoothed moving average (SMMA, Wilder's RMA): an SMA seed, then (prev·(length−1) + source)/length.",
        category: "Moving Average",
        source: Close,
        pane: Overlay,
        legend: &[Param("period"), Text("close")],
        plots: &[Plot {
            name: "rma",
            title: "SMMA",
            kind: Line,
            color: "#673AB7",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<rma::Params>,
        schema: || json!({"properties": {"period": {"maximum": 500, "minimum": 1, "type": "integer", "default": 7, "title": "Length"}}, "required": ["period"], "type": "object", "x-order": ["period", "source", "calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(rma),
        make: stream::step::<rma::State>,
    },
    Def {
        name: "roc",
        version: 1,
        title: "Rate of change",
        short: "ROC",
        description: "Rate of Change — percent change over N bars.",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[Param("length"), Text("close")],
        plots: &[Plot {
            name: "roc",
            title: "ROC",
            kind: Line,
            color: "#2962FF",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[Level {
            value: 0.0,
            color: "#787b86",
            title: "Zero Line",
            dash: Dashed,
        }],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: Some(2),
        paints: &[],
        defaults: defaults::<roc::Params>,
        schema: || json!({"properties": {"length": {"maximum": 200, "minimum": 1, "type": "integer", "default": 9, "title": "Length"}}, "required": ["length"], "type": "object", "x-order": ["length", "source", "calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(roc),
        make: stream::step::<roc::State>,
    },
    Def {
        name: "rsi",
        version: 1,
        title: "Relative strength index",
        short: "RSI",
        description: "Relative Strength Index — momentum oscillator on a 0–100 scale, with an optional smoothing MA and Bollinger Bands on it.",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[Param("length"), Text("close")],
        plots: &[
            Plot {
                name: "rsi",
                title: "RSI",
                kind: Line,
                color: "#7E57C2",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "ma",
                title: "RSI-based MA",
                kind: Line,
                color: "#FDD835",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "bb_upper",
                title: "Upper Bollinger Band",
                kind: Line,
                color: "#4CAF50",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "bb_lower",
                title: "Lower Bollinger Band",
                kind: Line,
                color: "#4CAF50",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[
            Level {
                value: 70.0,
                color: "#787b86",
                title: "RSI Upper Band",
                dash: Dashed,
            },
            Level {
                value: 50.0,
                color: "#787b8680",
                title: "RSI Middle Band",
                dash: Dashed,
            },
            Level {
                value: 30.0,
                color: "#787b86",
                title: "RSI Lower Band",
                dash: Dashed,
            },
        ],
        fills: &[
            Fill {
                title: "RSI Background Fill",
                between: Levels(0, 2),
                color: "#7E57C2",
                alpha: 0.1,
            },
            Fill {
                title: "Bollinger Bands Background Fill",
                between: Plots(2, 3),
                color: "#4CAF50",
                alpha: 0.1,
            },
        ],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<rsi::Params>,
        schema: || {
            let d = rsi::Params::default();
            let group = "RSI Settings";
            let mut properties = smoothing::properties(d.ma_type, d.ma_length, d.bb_mult);
            properties.insert(
                "length".into(),
                json!({"maximum": 100, "minimum": 1, "type": "integer", "default": d.length, "title": "RSI Length", "x-group": group}),
            );
            properties.insert(
                "divergence".into(),
                json!({"type": "boolean", "default": d.divergence, "title": "Calculate Divergence", "x-group": group, "x-tooltip": "Calculating divergences is needed in order for divergence alerts to fire."}),
            );
            json!({
                "properties": properties,
                "required": ["length", "divergence", "ma_type", "ma_length", "bb_mult"],
                "type": "object",
                "x-order": ["length", "source", "divergence", "ma_type", "ma_length", "bb_mult", "calc", "calc_closes"],
                "x-settings": {"source": {"x-group": group}},
            })
        },
        offsets: zero::<4>,
        compute: compute!(rsi),
        make: stream::step::<rsi::State>,
    },
    Def {
        name: "rvgi",
        version: 1,
        title: "Relative vigor index",
        short: "RVGI",
        description: "Close − open against high − low, smoothed and summed, with a signal line.",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[Param("length")],
        plots: &[
            Plot {
                name: "rvgi",
                title: "RVGI",
                kind: Line,
                color: "#008000",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "signal",
                title: "Signal",
                kind: Line,
                color: "#FF0000",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: Some(4),
        paints: &[],
        defaults: defaults::<rvgi::Params>,
        schema: || json!({"properties": {"length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 10, "title": "Length"}}, "required": ["length"], "type": "object", "x-order": ["length", "offset", "calc", "calc_closes"]}),
        offsets: zero::<2>,
        compute: compute!(rvgi),
        make: stream::step::<rvgi::State>,
    },
    Def {
        name: "rvi",
        version: 1,
        title: "Relative volatility index",
        short: "Rel volatility idx",
        description: "RSI-style index of the standard deviation on up and down closes.",
        category: "Volatility",
        source: Close,
        pane: Own,
        legend: &[Param("length"), Param("offset")],
        plots: &[
            Plot {
                name: "rvi",
                title: "RVI",
                kind: Line,
                color: "#7E57C2",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "ma",
                title: "RVI-based MA",
                kind: Line,
                color: "#FDD835",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "bb_upper",
                title: "Upper Bollinger Band",
                kind: Line,
                color: "#4CAF50",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "bb_lower",
                title: "Lower Bollinger Band",
                kind: Line,
                color: "#4CAF50",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[
            Level {
                value: 80.0,
                color: "#787b86",
                title: "Upper Band",
                dash: Dashed,
            },
            Level {
                value: 50.0,
                color: "#787b8680",
                title: "Middle Band",
                dash: Dashed,
            },
            Level {
                value: 20.0,
                color: "#787b86",
                title: "Lower Band",
                dash: Dashed,
            },
        ],
        fills: &[
            Fill {
                title: "Background",
                between: Levels(0, 2),
                color: "#7E57C2",
                alpha: 0.1,
            },
            Fill {
                title: "Bollinger Bands Background Fill",
                between: Plots(2, 3),
                color: "#4CAF50",
                alpha: 0.1,
            },
        ],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: Some(2),
        paints: &[],
        defaults: defaults::<rvi::Params>,
        schema: || {
            let d = rvi::Params::default();
            let mut properties = smoothing::properties(d.ma_type, d.ma_length, d.bb_mult);
            properties.insert(
                "length".into(),
                json!({"maximum": 500, "minimum": 1, "type": "integer", "default": d.length, "title": "length"}),
            );
            properties.insert(
                "offset".into(),
                json!({"maximum": 500, "minimum": -500, "type": "integer", "default": d.offset, "title": "Offset"}),
            );
            json!({"properties": properties, "required": ["length", "ma_type", "ma_length", "bb_mult"], "type": "object", "x-order": ["length", "offset", "ma_type", "ma_length", "bb_mult", "calc", "calc_closes"]})
        },
        offsets: rvi_offsets,
        compute: compute!(rvi),
        make: stream::step::<rvi::State>,
    },
    Def {
        name: "rwi",
        version: 1,
        title: "Random Walk Index",
        short: "Random Walk Index",
        description: "Random Walk Index — ATR-normalized high/low deviation from a random walk.",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[Param("length")],
        plots: &[
            Plot {
                name: "rwi_high",
                title: "rwi_high",
                kind: Line,
                color: "",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "rwi_low",
                title: "rwi_low",
                kind: Line,
                color: "",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<rwi::Params>,
        schema: || json!({"properties": {"length": {"maximum": 200, "minimum": 2, "type": "integer"}}, "required": ["length"], "type": "object"}),
        offsets: zero::<2>,
        compute: compute!(rwi),
        make: stream::step::<rwi::State>,
    },
    Def {
        name: "sma",
        version: 1,
        title: "Simple moving average",
        short: "SMA",
        description: "Simple moving average, with an optional smoothing MA and Bollinger Bands on it.",
        category: "Moving Average",
        source: Close,
        pane: Overlay,
        legend: &[Param("period"), Text("close")],
        plots: &[
            Plot {
                name: "sma",
                title: "MA",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "ma",
                title: "SMA-based MA",
                kind: Line,
                color: "#FDD835",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "bb_upper",
                title: "Upper Bollinger Band",
                kind: Line,
                color: "#4CAF50",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "bb_lower",
                title: "Lower Bollinger Band",
                kind: Line,
                color: "#4CAF50",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[],
        fills: &[Fill {
            title: "Bollinger Bands Background Fill",
            between: Plots(2, 3),
            color: "#4CAF50",
            alpha: 0.1,
        }],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<sma::Params>,
        schema: || {
            let d = sma::Params::default();
            smoothed_ma_schema(d.period, d.ma_type, d.ma_length, d.bb_mult)
        },
        offsets: zero::<4>,
        compute: compute!(sma),
        make: stream::step::<sma::State>,
    },
    Def {
        name: "smi",
        version: 1,
        title: "Stochastic momentum index",
        short: "Stoch MI",
        description: "Close against the midpoint of the high–low range, double-smoothed, with its EMA.",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[Param("k_length"), Param("d_length"), Param("ema_length")],
        plots: &[
            Plot {
                name: "smi",
                title: "SMI",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "ema",
                title: "SMI-based EMA",
                kind: Line,
                color: "#FF9800",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[
            Level {
                value: 40.0,
                color: "#808080",
                title: "Overbought Line",
                dash: Dashed,
            },
            Level {
                value: -40.0,
                color: "#808080",
                title: "Oversold Line",
                dash: Dashed,
            },
            Level {
                value: 0.0,
                color: "#787b8680",
                title: "Middle Line",
                dash: Dashed,
            },
        ],
        fills: &[Fill {
            title: "Background",
            between: Levels(0, 1),
            color: "#2962FF",
            alpha: 0.1,
        }],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<smi::Params>,
        schema: || json!({"properties": {"d_length": {"maximum": 4999, "minimum": 1, "type": "integer", "default": 3, "title": "%D Length"}, "ema_length": {"maximum": 4999, "minimum": 1, "type": "integer", "default": 3, "title": "EMA Length"}, "k_length": {"maximum": 15000, "minimum": 1, "type": "integer", "default": 10, "title": "%K Length"}}, "required": ["k_length", "d_length", "ema_length"], "type": "object", "x-order": ["k_length", "d_length", "ema_length", "calc", "calc_closes"]}),
        offsets: zero::<2>,
        compute: compute!(smi),
        make: stream::step::<smi::State>,
    },
    Def {
        name: "smi_ergodic",
        version: 1,
        title: "SMI ergodic indicator",
        short: "SMII",
        description: "True strength ratio of close, with an EMA signal.",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[
            Param("long_length"),
            Param("short_length"),
            Param("signal_length"),
        ],
        plots: &[
            Plot {
                name: "smi",
                title: "SMI",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "signal",
                title: "Signal",
                kind: Line,
                color: "#FF6D00",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: Some(4),
        paints: &[],
        defaults: defaults::<smi_ergodic::Params>,
        schema: || json!({"properties": {"long_length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 20, "title": "Long Length"}, "short_length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 5, "title": "Short Length"}, "signal_length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 5, "title": "Signal Line Length"}}, "required": ["long_length", "short_length", "signal_length"], "type": "object", "x-order": ["long_length", "short_length", "signal_length", "calc", "calc_closes"]}),
        offsets: zero::<2>,
        compute: compute!(smi_ergodic),
        make: stream::step::<smi_ergodic::State>,
    },
    Def {
        name: "smi_ergodic_osc",
        version: 1,
        title: "SMI ergodic oscillator",
        short: "SMIO",
        description: "SMI ergodic indicator less its signal.",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[
            Param("long_length"),
            Param("short_length"),
            Param("signal_length"),
        ],
        plots: &[Plot {
            name: "osc",
            title: "SMI ergodic oscillator",
            kind: Histogram,
            color: "#FF5252",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: Some(4),
        paints: &[],
        defaults: defaults::<smi_ergodic_osc::Params>,
        schema: || json!({"properties": {"long_length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 20, "title": "Long Length"}, "short_length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 5, "title": "Short Length"}, "signal_length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 5, "title": "Signal Line Length"}}, "required": ["long_length", "short_length", "signal_length"], "type": "object", "x-order": ["long_length", "short_length", "signal_length", "calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(smi_ergodic_osc),
        make: stream::step::<smi_ergodic_osc::State>,
    },
    Def {
        name: "special_k",
        version: 1,
        title: "Pring's special K",
        short: "Special K",
        description: "Pring's Special K — combined short- and long-term KST (12 weighted ROC/SMA terms).",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[
            Text("close"),
            Param("signal_length1"),
            Param("signal_length2"),
        ],
        plots: &[
            Plot {
                name: "special_k",
                title: "Special K",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "signal",
                title: "Signal",
                kind: Line,
                color: "#FF6D00",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[Level {
            value: 0.0,
            color: "#808080",
            title: "Zero",
            dash: Dashed,
        }],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<special_k::Params>,
        schema: || json!({"properties": {"signal_length1": {"maximum": 500, "minimum": 1, "type": "integer", "default": 100, "title": "Signal length 1"}, "signal_length2": {"maximum": 500, "minimum": 1, "type": "integer", "default": 100, "title": "Signal length 2"}}, "required": ["signal_length1", "signal_length2"], "type": "object", "x-order": ["source", "signal_length1", "signal_length2", "calc", "calc_closes"]}),
        offsets: zero::<2>,
        compute: compute!(special_k),
        make: stream::step::<special_k::State>,
    },
    Def {
        name: "stc",
        version: 1,
        title: "Schaff Trend Cycle",
        short: "Schaff Trend Cycle",
        description: "Schaff Trend Cycle — double-stochastic-smoothed MACD cycle oscillator (0–100).",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[
            Param("cycle_length"),
            Param("factor"),
            Param("fast_length"),
            Param("slow_length"),
        ],
        plots: &[Plot {
            name: "stc",
            title: "stc",
            kind: Line,
            color: "",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<stc::Params>,
        schema: || json!({"properties": {"cycle_length": {"maximum": 200, "minimum": 2, "type": "integer"}, "factor": {"maximum": 1.0, "minimum": 0.01, "type": "number"}, "fast_length": {"maximum": 200, "minimum": 1, "type": "integer"}, "slow_length": {"maximum": 200, "minimum": 1, "type": "integer"}}, "required": ["fast_length", "slow_length", "cycle_length", "factor"], "type": "object"}),
        offsets: zero::<1>,
        compute: compute!(stc),
        make: stream::step::<stc::State>,
    },
    Def {
        name: "stdev",
        version: 1,
        title: "Standard deviation",
        short: "Stdev",
        description: "Population standard deviation of the source over N bars.",
        category: "Volatility",
        source: Close,
        pane: Own,
        legend: &[Param("period")],
        plots: &[Plot {
            name: "stdev",
            title: "stdev",
            kind: Line,
            color: "",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<stdev::Params>,
        schema: || json!({"type": "object", "properties": {"period": {"type": "integer", "minimum": 1, "maximum": 500}}, "required": ["period"]}),
        offsets: zero::<1>,
        compute: compute!(stdev),
        make: stream::step::<stdev::State>,
    },
    Def {
        name: "stoch_rsi",
        version: 1,
        title: "Stochastic RSI",
        short: "Stoch RSI",
        description: "Stochastic RSI — stochastic of RSI, %K/%D (0–100).",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[
            Param("smooth_k"),
            Param("smooth_d"),
            Param("length_rsi"),
            Param("length_stoch"),
            Text("close"),
        ],
        plots: &[
            Plot {
                name: "k",
                title: "K",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "d",
                title: "D",
                kind: Line,
                color: "#FF6D00",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[
            Level {
                value: 80.0,
                color: "#787b86",
                title: "Upper Band",
                dash: Dashed,
            },
            Level {
                value: 50.0,
                color: "#787b8680",
                title: "Middle Band",
                dash: Dashed,
            },
            Level {
                value: 20.0,
                color: "#787b86",
                title: "Lower Band",
                dash: Dashed,
            },
        ],
        fills: &[Fill {
            title: "Background",
            between: Levels(0, 2),
            color: "#2196F3",
            alpha: 0.1,
        }],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: Some(2),
        paints: &[],
        defaults: defaults::<stoch_rsi::Params>,
        schema: || json!({"properties": {"length_rsi": {"maximum": 200, "minimum": 1, "type": "integer", "default": 14, "title": "RSI Length"}, "length_stoch": {"maximum": 200, "minimum": 1, "type": "integer", "default": 14, "title": "Stochastic Length"}, "smooth_d": {"maximum": 50, "minimum": 1, "type": "integer", "default": 3, "title": "D"}, "smooth_k": {"maximum": 50, "minimum": 1, "type": "integer", "default": 3, "title": "K"}}, "required": ["smooth_k", "smooth_d", "length_rsi", "length_stoch"], "type": "object", "x-order": ["smooth_k", "smooth_d", "length_rsi", "length_stoch", "source", "calc", "calc_closes"], "x-settings": {"source": {"title": "RSI Source"}}}),
        offsets: zero::<2>,
        compute: compute!(stoch_rsi),
        make: stream::step::<stoch_rsi::State>,
    },
    Def {
        name: "stochastic",
        version: 1,
        title: "Stochastic",
        short: "Stoch",
        description: "Stochastic oscillator — %K/%D momentum.",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[Param("k_length"), Param("smooth_k"), Param("d_length")],
        plots: &[
            Plot {
                name: "k",
                title: "%K",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "d",
                title: "%D",
                kind: Line,
                color: "#FF6D00",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[
            Level {
                value: 80.0,
                color: "#787b86",
                title: "Upper Band",
                dash: Dashed,
            },
            Level {
                value: 50.0,
                color: "#787b8680",
                title: "Middle Band",
                dash: Dashed,
            },
            Level {
                value: 20.0,
                color: "#787b86",
                title: "Lower Band",
                dash: Dashed,
            },
        ],
        fills: &[Fill {
            title: "Background",
            between: Levels(0, 2),
            color: "#2196F3",
            alpha: 0.1,
        }],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: Some(2),
        paints: &[],
        defaults: defaults::<stochastic::Params>,
        schema: || json!({"properties": {"d_length": {"maximum": 50, "minimum": 1, "type": "integer", "default": 3, "title": "%D Smoothing"}, "k_length": {"maximum": 200, "minimum": 1, "type": "integer", "default": 14, "title": "%K Length"}, "smooth_k": {"maximum": 50, "minimum": 1, "type": "integer", "default": 1, "title": "%K Smoothing"}}, "required": ["k_length", "smooth_k", "d_length"], "type": "object", "x-order": ["k_length", "smooth_k", "d_length", "calc", "calc_closes"]}),
        offsets: zero::<2>,
        compute: compute!(stochastic),
        make: stream::step::<stochastic::State>,
    },
    Def {
        name: "supertrend",
        version: 1,
        title: "Supertrend",
        short: "Supertrend",
        description: "Supertrend — ATR-band trend-following stop; direction-colored line switches between lower band (uptrend) and upper band (downtrend).",
        category: "Trend",
        source: Close,
        pane: Overlay,
        legend: &[Param("atr_length"), Param("factor")],
        plots: &[
            Plot {
                name: "uptrend",
                title: "Up Trend",
                kind: Kind::LineBreaks,
                color: "#4CAF50",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "downtrend",
                title: "Down Trend",
                kind: Kind::LineBreaks,
                color: "#F23645",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "body_middle",
                title: "Body Middle",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: false,
                unit: None,
            },
        ],
        levels: &[],
        fills: &[
            Fill {
                title: "Uptrend background",
                between: Plots(0, 2),
                color: "#4CAF50",
                alpha: 0.1,
            },
            Fill {
                title: "Downtrend background",
                between: Plots(1, 2),
                color: "#F23645",
                alpha: 0.1,
            },
        ],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<supertrend::Params>,
        schema: || json!({"properties": {"atr_length": {"maximum": 200, "minimum": 1, "type": "integer", "default": 10, "title": "ATR Length"}, "factor": {"maximum": 20.0, "minimum": 0.01, "type": "number", "default": 3.0, "title": "Factor"}}, "required": ["factor", "atr_length"], "type": "object", "x-order": ["atr_length", "factor", "calc", "calc_closes"]}),
        offsets: zero::<3>,
        compute: compute!(supertrend),
        make: stream::step::<supertrend::State>,
    },
    Def {
        name: "swma",
        version: 1,
        title: "SWMA",
        short: "SWMA",
        description: "Symmetrically-weighted 4-tap moving average (fixed [1,2,2,1]/6).",
        category: "Moving Average",
        source: Close,
        pane: Overlay,
        legend: &[],
        plots: &[Plot {
            name: "swma",
            title: "swma",
            kind: Line,
            color: "",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<swma::Params>,
        schema: || json!({"properties": {}, "required": [], "type": "object"}),
        offsets: zero::<1>,
        compute: compute!(swma),
        make: stream::step::<swma::State>,
    },
    Def {
        name: "szo",
        version: 1,
        title: "Sentiment Zone Oscillator",
        short: "Sentiment Zone Oscillator",
        description: "Sentiment Zone Oscillator — TEMA-smoothed net price-direction sentiment.",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[Param("length")],
        plots: &[Plot {
            name: "szo",
            title: "szo",
            kind: Line,
            color: "",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<szo::Params>,
        schema: || json!({"properties": {"length": {"maximum": 200, "minimum": 2, "type": "integer"}}, "required": ["length"], "type": "object"}),
        offsets: zero::<1>,
        compute: compute!(szo),
        make: stream::step::<szo::State>,
    },
    Def {
        name: "tema",
        version: 1,
        title: "Triple exponential moving average",
        short: "TEMA",
        description: "3·(EMA − EMA²) + EMA³ of close: a faster EMA.",
        category: "Moving Average",
        source: Close,
        pane: Overlay,
        legend: &[Param("length")],
        plots: &[Plot {
            name: "tema",
            title: "TEMA",
            kind: Line,
            color: "#2962FF",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<tema::Params>,
        schema: || {
            let d = tema::Params::default();
            json!({
                "properties": {
                    "length": {"maximum": 500, "minimum": 1, "type": "integer", "default": d.length, "title": "Length"},
                },
                "required": ["length"],
                "type": "object",
                "x-order": ["length", "calc", "calc_closes"],
            })
        },
        offsets: zero::<1>,
        compute: compute!(tema),
        make: stream::step::<tema::State>,
    },
    Def {
        name: "trend_strength",
        version: 1,
        title: "Trend strength index",
        short: "TSI",
        description: "Correlation of close with time over the length (−1 to 1).",
        category: "Trend",
        source: Close,
        pane: Own,
        legend: &[Param("length")],
        plots: &[Plot {
            name: "tsi",
            title: "Trend Strength Index",
            kind: Line,
            color: "#7E57C2",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[
            Level {
                value: 0.0,
                color: "#787b8680",
                title: "TSI Middle Band",
                dash: Dashed,
            },
            Level {
                value: 1.0,
                color: "#089981",
                title: "TSI Bullish Band",
                dash: Dashed,
            },
            Level {
                value: -1.0,
                color: "#f23645",
                title: "TSI Bearish Band",
                dash: Dashed,
            },
        ],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: Some(2),
        paints: &[],
        defaults: defaults::<trend_strength::Params>,
        schema: || json!({"properties": {"length": {"maximum": 500, "minimum": 2, "type": "integer", "default": 14, "title": "Length"}}, "required": ["length"], "type": "object", "x-order": ["length", "calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(trend_strength),
        make: stream::step::<trend_strength::State>,
    },
    Def {
        name: "trix",
        version: 1,
        title: "TRIX",
        short: "TRIX",
        description: "TRIX — one-bar change of the triple-smoothed EMA of ln(close), in basis points.",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[Param("length")],
        plots: &[Plot {
            name: "trix",
            title: "TRIX",
            kind: Line,
            color: "#F44336",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[Level {
            value: 0.0,
            color: "#787b86",
            title: "Zero",
            dash: Dashed,
        }],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: Some(2),
        paints: &[],
        defaults: defaults::<trix::Params>,
        schema: || json!({"properties": {"length": {"maximum": 2000, "minimum": 1, "type": "integer", "default": 18, "title": "Length"}}, "required": ["length"], "type": "object", "x-order": ["length", "calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(trix),
        make: stream::step::<trix::State>,
    },
    Def {
        name: "tsi",
        version: 1,
        title: "True strength index",
        short: "TSI",
        description: "True Strength Index — double-smoothed momentum with signal.",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[Param("long"), Param("short"), Param("signal")],
        plots: &[
            Plot {
                name: "tsi",
                title: "True Strength Index",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "signal",
                title: "Signal",
                kind: Line,
                color: "#E91E63",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[Level {
            value: 0.0,
            color: "#787b86",
            title: "Zero",
            dash: Dashed,
        }],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: Some(4),
        paints: &[],
        defaults: defaults::<tsi::Params>,
        schema: || json!({"properties": {"long": {"maximum": 200, "minimum": 1, "type": "integer", "default": 25, "title": "Long Length"}, "short": {"maximum": 200, "minimum": 1, "type": "integer", "default": 13, "title": "Short Length"}, "signal": {"maximum": 200, "minimum": 1, "type": "integer", "default": 13, "title": "Signal Length"}}, "required": ["long", "short", "signal"], "type": "object", "x-order": ["long", "short", "signal", "calc", "calc_closes"]}),
        offsets: zero::<2>,
        compute: compute!(tsi),
        make: stream::step::<tsi::State>,
    },
    Def {
        name: "twap",
        version: 1,
        title: "Time-weighted average price",
        short: "TWAP",
        description: "Mean of the source since the session, week or month opened.",
        category: "Volume",
        source: Ohlc4,
        pane: Overlay,
        legend: &[
            Word(
                "anchor",
                &[("session", "1D"), ("week", "1W"), ("month", "1M")],
            ),
            Text("ohlc4"),
        ],
        plots: &[Plot {
            name: "twap",
            title: "TWAP",
            kind: Line,
            color: "#DD7A28",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<twap::Params>,
        schema: || json!({"properties": {"anchor": {"enum": ["session", "week", "month"], "x-titles": ["1 day", "1 week", "1 month"], "type": "string", "default": "session", "title": "Anchor Period"}}, "required": ["anchor"], "type": "object", "x-order": ["anchor", "source", "offset", "calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(twap),
        make: stream::step::<twap::State>,
    },
    Def {
        name: "ulcer_index",
        version: 1,
        title: "Ulcer index",
        short: "Ulcer index",
        description: "Ulcer Index — RMS of percentage drawdown from the rolling highest close.",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[Text("close"), Param("length")],
        plots: &[Plot {
            name: "ulcer_index",
            title: "Ulcer Index",
            kind: Line,
            color: "#2962FF",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[Level {
            value: 0.0,
            color: "#808080",
            title: "Zero",
            dash: Dashed,
        }],
        fills: &[Fill {
            title: "Plots Background",
            between: PlotAt(0, 0.0),
            color: "#2196F3",
            alpha: 0.1,
        }],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<ulcer_index::Params>,
        schema: || json!({"properties": {"length": {"maximum": 200, "minimum": 1, "type": "integer", "default": 14, "title": "Length"}}, "required": ["length"], "type": "object", "x-order": ["source", "length", "calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(ulcer_index),
        make: stream::step::<ulcer_index::State>,
    },
    Def {
        name: "ultimate",
        version: 1,
        title: "Ultimate oscillator",
        short: "UO",
        description: "Ultimate Oscillator — 3-period weighted buying-pressure momentum.",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[Param("fast"), Param("mid"), Param("slow")],
        plots: &[Plot {
            name: "uo",
            title: "Oscillator",
            kind: Line,
            color: "#F44336",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: Some(2),
        paints: &[],
        defaults: defaults::<ultimate::Params>,
        schema: || json!({"properties": {"fast": {"maximum": 100, "minimum": 1, "type": "integer", "default": 7, "title": "Fast Length"}, "mid": {"maximum": 200, "minimum": 1, "type": "integer", "default": 14, "title": "Middle Length"}, "slow": {"maximum": 400, "minimum": 1, "type": "integer", "default": 28, "title": "Slow Length"}}, "required": ["fast", "mid", "slow"], "type": "object", "x-order": ["fast", "mid", "slow", "calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(ultimate),
        make: stream::step::<ultimate::State>,
    },
    Def {
        name: "vhf",
        version: 1,
        title: "Vertical Horizontal Filter",
        short: "Vertical Horizontal Filter",
        description: "Vertical Horizontal Filter — trend-vs-range strength ratio (Adam White).",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[Param("length")],
        plots: &[Plot {
            name: "vhf",
            title: "vhf",
            kind: Line,
            color: "",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<vhf::Params>,
        schema: || json!({"properties": {"length": {"maximum": 200, "minimum": 2, "type": "integer"}}, "required": ["length"], "type": "object"}),
        offsets: zero::<1>,
        compute: compute!(vhf),
        make: stream::step::<vhf::State>,
    },
    Def {
        name: "volatility_stop",
        version: 1,
        title: "Volatility stop",
        short: "VStop",
        description: "Volatility Stop — ATR-based trailing stop; direction-colored line ratchets toward price until a flip.",
        category: "Volatility",
        source: Close,
        pane: Overlay,
        legend: &[Param("length"), Text("close"), Param("multiplier")],
        plots: &[Plot {
            name: "stop",
            title: "Volatility Stop",
            kind: Cross,
            color: "#009688",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[Paint::Plot {
            plot: 0,
            rule: Rule::UnderSource,
            colors: &["#009688", "#F44336"],
        }],
        defaults: defaults::<volatility_stop::Params>,
        schema: || json!({"properties": {"length": {"maximum": 200, "minimum": 2, "type": "integer", "default": 20, "title": "Length"}, "multiplier": {"maximum": 20.0, "minimum": 0.25, "type": "number", "default": 2.0, "title": "Multiplier"}}, "required": ["length", "multiplier"], "type": "object", "x-order": ["length", "source", "multiplier", "calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(volatility_stop),
        make: stream::step::<volatility_stop::State>,
    },
    Def {
        name: "volume",
        version: 1,
        title: "Volume",
        short: "Vol",
        description: "Traded volume per bar, coloured by the bar's direction, with an optional moving average.",
        category: "Volume",
        source: Close,
        pane: Overlay,
        legend: &[],
        plots: &[
            Plot {
                name: "volume",
                title: "Volume",
                kind: Columns,
                color: "",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "ma",
                title: "Volume MA",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: false,
                unit: None,
            },
        ],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[Paint::Plot {
            plot: 0,
            rule: Rule::Candle,
            colors: &["#1fc7a080", "#ff4d5e80"],
        }],
        defaults: defaults::<volume::Params>,
        schema: || json!({"properties": {"ma_length": {"maximum": 500, "minimum": 1, "type": "integer", "default": 20, "title": "MA Length"}, "prev_close": {"type": "boolean", "default": false, "title": "Color based on previous close"}}, "required": ["ma_length", "prev_close"], "type": "object", "x-order": ["ma_length", "prev_close"]}),
        offsets: zero::<2>,
        compute: compute!(volume),
        make: stream::step::<volume::State>,
    },
    Def {
        name: "vortex",
        version: 1,
        title: "Vortex indicator",
        short: "VI",
        description: "Vortex Indicator — directional-movement VI+/VI− trend strength.",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[Param("length")],
        plots: &[
            Plot {
                name: "vi_plus",
                title: "VI +",
                kind: Line,
                color: "#2962FF",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "vi_minus",
                title: "VI -",
                kind: Line,
                color: "#E91E63",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: Some(4),
        paints: &[],
        defaults: defaults::<vortex::Params>,
        schema: || json!({"properties": {"length": {"maximum": 200, "minimum": 2, "type": "integer", "default": 14, "title": "Length"}}, "required": ["length"], "type": "object", "x-order": ["length", "calc", "calc_closes"]}),
        offsets: zero::<2>,
        compute: compute!(vortex),
        make: stream::step::<vortex::State>,
    },
    Def {
        name: "vwap",
        version: 1,
        title: "Volume-weighted average price",
        short: "VWAP",
        description: "VWAP — volume-weighted average price restarting on an anchor (session, week, month, quarter, year, decade, century, or an earnings, dividend or split date) with three bands, standard deviation or percentage.",
        category: "Volume",
        source: Hlc3,
        pane: Overlay,
        legend: &[
            Word(
                "anchor",
                &[
                    ("session", "Session"),
                    ("week", "Week"),
                    ("month", "Month"),
                    ("quarter", "Quarter"),
                    ("year", "Year"),
                    ("decade", "Decade"),
                    ("century", "Century"),
                    ("earnings", "Earnings"),
                    ("dividends", "Dividends"),
                    ("splits", "Splits"),
                ],
            ),
            Text("hlc3"),
        ],
        plots: &[
            Plot {
                name: "vwap",
                title: "VWAP",
                kind: Line,
                color: "#2962ff",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "upper_1",
                title: "Upper Band #1",
                kind: Line,
                color: "#4caf50",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "lower_1",
                title: "Lower Band #1",
                kind: Line,
                color: "#4caf50",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "upper_2",
                title: "Upper Band #2",
                kind: Line,
                color: "#808000",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "lower_2",
                title: "Lower Band #2",
                kind: Line,
                color: "#808000",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "upper_3",
                title: "Upper Band #3",
                kind: Line,
                color: "#089981",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "lower_3",
                title: "Lower Band #3",
                kind: Line,
                color: "#089981",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[],
        fills: &[
            Fill {
                title: "Bands Fill #1",
                between: Plots(1, 2),
                color: "#4caf50",
                alpha: 0.05,
            },
            Fill {
                title: "Bands Fill #2",
                between: Plots(3, 4),
                color: "#808000",
                alpha: 0.05,
            },
            Fill {
                title: "Bands Fill #3",
                between: Plots(5, 6),
                color: "#089981",
                alpha: 0.05,
            },
        ],
        min_sessions: 2,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<vwap::Params>,
        schema: || {
            let (vwap, bands) = ("VWAP Settings", "Bands Settings");
            let toggle = |k: u8, default: bool| json!({"type": "boolean", "default": default, "x-group": bands, "x-inline": k.to_string()});
            let mult = |k: u8, default: f64| json!({"type": "number", "minimum": 0, "default": default, "title": format!("Bands Multiplier #{k}"), "x-group": bands, "x-inline": k.to_string(), "x-active": format!("band_{k}")});
            json!({
                "type": "object",
                "properties": {
                    "hide_on_dwm": {"type": "boolean", "default": false, "title": "Hide VWAP on 1D or Above", "x-group": vwap},
                    "anchor": {"type": "string", "enum": anchor::Anchor::WORDS, "x-titles": ["Session", "Week", "Month", "Quarter", "Year", "Decade", "Century", "Earnings", "Dividends", "Splits"], "default": "session", "title": "Anchor Period", "x-group": vwap},
                    "bands_mode": {"type": "string", "enum": ["stdev", "percent"], "x-titles": ["Standard Deviation", "Percentage"], "default": "stdev", "title": "Bands Calculation Mode", "x-group": bands, "x-tooltip": "Determines the units used to calculate the distance of the bands. When 'Percentage' is selected, a multiplier of 1 means 1%."},
                    "band_1": toggle(1, true),
                    "band_mult_1": mult(1, 1.0),
                    "band_2": toggle(2, false),
                    "band_mult_2": mult(2, 2.0),
                    "band_3": toggle(3, false),
                    "band_mult_3": mult(3, 3.0),
                },
                "required": ["hide_on_dwm", "anchor", "bands_mode", "band_1", "band_mult_1", "band_2", "band_mult_2", "band_3", "band_mult_3"],
                "x-order": ["hide_on_dwm", "anchor", "source", "offset", "bands_mode", "band_1", "band_mult_1", "band_2", "band_mult_2", "band_3", "band_mult_3", "calc", "calc_closes"],
                "x-settings": {
                    "source": {"x-group": vwap},
                    "offset": {"x-group": vwap},
                },
            })
        },
        offsets: zero::<7>,
        compute: compute!(vwap),
        make: stream::step::<vwap::State>,
    },
    Def {
        name: "vwma",
        version: 1,
        title: "Volume-weighted moving average",
        short: "VWMA",
        description: "Volume-weighted moving average of close price.",
        category: "Moving Average",
        source: Close,
        pane: Overlay,
        legend: &[Param("period"), Text("close"), Param("offset")],
        plots: &[Plot {
            name: "vwma",
            title: "VWMA",
            kind: Line,
            color: "#2962FF",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<vwma::Params>,
        schema: || json!({"properties": {"period": {"maximum": 500, "minimum": 1, "type": "integer", "default": 20, "title": "Length"}}, "required": ["period"], "type": "object"}),
        offsets: zero::<1>,
        compute: compute!(vwma),
        make: stream::step::<vwma::State>,
    },
    Def {
        name: "vzo",
        version: 1,
        title: "Volume Zone Oscillator",
        short: "Volume Zone Oscillator",
        description: "Volume Zone Oscillator — EMA-smoothed net directional volume as a percent of EMA(volume).",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[Param("length")],
        plots: &[Plot {
            name: "vzo",
            title: "vzo",
            kind: Line,
            color: "",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<vzo::Params>,
        schema: || json!({"properties": {"length": {"maximum": 200, "minimum": 2, "type": "integer"}}, "required": ["length"], "type": "object"}),
        offsets: zero::<1>,
        compute: compute!(vzo),
        make: stream::step::<vzo::State>,
    },
    Def {
        name: "williams_r",
        version: 1,
        title: "Williams percent range",
        short: "%R",
        description: "Williams %R — close position within the N-bar high/low range.",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[Param("length"), Text("close")],
        plots: &[Plot {
            name: "wpr",
            title: "%R",
            kind: Line,
            color: "#7E57C2",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[
            Level {
                value: -20.0,
                color: "#787b86",
                title: "Upper Band",
                dash: Dashed,
            },
            Level {
                value: -50.0,
                color: "#787b86",
                title: "Middle Level",
                dash: Dotted,
            },
            Level {
                value: -80.0,
                color: "#787b86",
                title: "Lower Band",
                dash: Dashed,
            },
        ],
        fills: &[Fill {
            title: "Background",
            between: Levels(0, 2),
            color: "#7E57C2",
            alpha: 0.1,
        }],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: Some(2),
        paints: &[],
        defaults: defaults::<williams_r::Params>,
        schema: || json!({"properties": {"length": {"maximum": 2000, "minimum": 1, "type": "integer", "default": 14, "title": "Length"}}, "required": ["length"], "type": "object", "x-order": ["length", "source", "calc", "calc_closes"]}),
        offsets: zero::<1>,
        compute: compute!(williams_r),
        make: stream::step::<williams_r::State>,
    },
    Def {
        name: "wma",
        version: 1,
        title: "Weighted moving average",
        short: "WMA",
        description: "Linearly-weighted moving average (newest bars weighted heaviest).",
        category: "Moving Average",
        source: Close,
        pane: Overlay,
        legend: &[Param("period"), Text("close")],
        plots: &[Plot {
            name: "wma",
            title: "WMA",
            kind: Line,
            color: "#2962FF",
            width: 1,
            visible: true,
            unit: None,
        }],
        levels: &[],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[],
        defaults: defaults::<wma::Params>,
        schema: || json!({"properties": {"period": {"maximum": 500, "minimum": 1, "type": "integer", "default": 9, "title": "Length"}}, "required": ["period"], "type": "object"}),
        offsets: zero::<1>,
        compute: compute!(wma),
        make: stream::step::<wma::State>,
    },
    Def {
        name: "woodies_cci",
        version: 1,
        title: "Woodies CCI",
        short: "Woodies CCI",
        description: "CCI of close over 14 bars as a histogram and a line, and a 6-bar turbo CCI.",
        category: "Momentum",
        source: Close,
        pane: Own,
        legend: &[Param("turbo_length"), Param("cci_length")],
        plots: &[
            Plot {
                name: "hist",
                title: "CCI Turbo Histogram",
                kind: Histogram,
                color: "#009688",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "turbo",
                title: "CCI Turbo",
                kind: Line,
                color: "#009688",
                width: 1,
                visible: true,
                unit: None,
            },
            Plot {
                name: "cci",
                title: "CCI 14",
                kind: Line,
                color: "#F44336",
                width: 1,
                visible: true,
                unit: None,
            },
        ],
        levels: &[
            Level {
                value: 0.0,
                color: "#787B86",
                title: "Zero Line",
                dash: Solid,
            },
            Level {
                value: 100.0,
                color: "#787B86",
                title: "Hundred Line",
                dash: Dotted,
            },
            Level {
                value: -100.0,
                color: "#787B86",
                title: "Minus Line",
                dash: Dotted,
            },
        ],
        fills: &[],
        min_sessions: 0,
        daily: Daily::No,
        products: no_products,
        precision: None,
        paints: &[Paint::Plot {
            plot: 0,
            rule: Rule::Streak,
            colors: &["#009688", "#F44336"],
        }],
        defaults: defaults::<woodies_cci::Params>,
        schema: || json!({"properties": {"cci_length": {"maximum": 20, "minimum": 7, "type": "integer", "default": 14, "title": "CCI 14 Length"}, "turbo_length": {"maximum": 14, "minimum": 3, "type": "integer", "default": 6, "title": "CCI Turbo Length"}}, "required": ["turbo_length", "cci_length"], "type": "object", "x-order": ["turbo_length", "cci_length", "calc", "calc_closes"]}),
        offsets: zero::<3>,
        compute: compute!(woodies_cci),
        make: stream::step::<woodies_cci::State>,
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawn_shifts_forward_and_reads_nothing_backward() {
        let col = [1.0, 2.0, 3.0, 4.0];
        assert_eq!(drawn(&col, 0), col);
        let fwd = drawn(&col, 2);
        assert!(fwd[0].is_nan() && fwd[1].is_nan());
        assert_eq!(fwd[2..], [1.0, 2.0]);
        assert!(drawn(&col, 9).iter().all(|v| v.is_nan()));
        assert!(drawn(&col, -1).iter().all(|v| v.is_nan()));
    }

    #[test]
    fn bull_bear_power_paints_its_columns() {
        let d = by_name("bull_bear_power").unwrap();
        assert!(matches!(
            d.paints,
            &[Paint::Plot {
                plot: 0,
                rule: Rule::Sign,
                colors: &["#089981", "#f23645"],
            }]
        ));
    }

    #[test]
    fn params_are_read_and_unknown_fields_refused() {
        let src: Vec<f64> = (0..40).map(|i| 100.0 + f64::from(i % 7)).collect();
        let rsi = by_name("rsi").unwrap();
        let bars = crate::Bars::default();
        let bits = |v: &[Vec<f64>]| -> Vec<u64> { v[0].iter().map(|x| x.to_bits()).collect() };
        let got = (rsi.compute)(&bars, &src, &json!({"length": 14})).unwrap();
        let want = rsi::compute(&bars, &src, &rsi::Params::default());
        assert_eq!(bits(&got), bits(&want));
        assert!((rsi.compute)(&bars, &src, &json!({"period": 14})).is_err());
        assert!(by_name("nope").is_none());
    }

    #[test]
    fn a_stream_per_plot() {
        for d in DEFS {
            let step = (d.make)(&(d.defaults)()).expect("defaults stream");
            assert_eq!(step.outputs().len(), d.plots.len(), "{}", d.name);
        }
    }

    #[test]
    fn defaults_parse_and_the_schema_names_them() {
        for d in DEFS {
            let defaults = (d.defaults)();
            assert!(
                (d.compute)(&crate::Bars::default(), &[], &defaults).is_ok(),
                "{}",
                d.name
            );
            let mut keys: Vec<&String> = defaults.as_object().expect("an object").keys().collect();
            let schema = (d.schema)();
            let mut props: Vec<&String> = schema["properties"]
                .as_object()
                .expect("properties")
                .keys()
                .collect();
            keys.sort();
            props.sort();
            assert_eq!(keys, props, "{}", d.name);
            assert_eq!(
                (d.offsets)(&defaults).map(|o| o.len()),
                Ok(d.plots.len()),
                "{}",
                d.name
            );
        }
    }

    #[test]
    fn legend_params_and_fills_point_at_what_exists() {
        for d in DEFS {
            let defaults = (d.defaults)();
            for l in d.legend {
                if let Param(key) | Word(key, _) = l {
                    // `offset` is a reserved setting a def may print without holding.
                    assert!(
                        defaults.get(key).is_some() || *key == "offset",
                        "{} legend {key}",
                        d.name
                    );
                }
            }
            for f in d.fills {
                match f.between {
                    Plots(a, b) => assert!(a.max(b) < d.plots.len(), "{}", d.name),
                    Levels(a, b) => assert!(a.max(b) < d.levels.len(), "{}", d.name),
                    PlotAt(a, _) => assert!(a < d.plots.len(), "{}", d.name),
                    LevelAt(a, _) => assert!(a < d.levels.len(), "{}", d.name),
                }
            }
            for paint in d.paints {
                if let Paint::Fill { fill, .. } = *paint {
                    assert!(fill < d.fills.len(), "{}", d.name);
                }
            }
        }
    }

    #[test]
    fn a_legend_word_names_the_x_titles_of_the_param_it_prints() {
        let mut words = 0;
        for d in DEFS {
            let schema = (d.schema)();
            for l in d.legend {
                let Word(key, pairs) = l else { continue };
                let property = &schema["properties"][key];
                let (Some(options), Some(titles)) =
                    (property["enum"].as_array(), property["x-titles"].as_array())
                else {
                    continue;
                };
                words += 1;
                let want: Vec<(&str, &str)> = options
                    .iter()
                    .filter_map(Value::as_str)
                    .zip(titles.iter().filter_map(Value::as_str))
                    .collect();
                // The twap dialog says "1 day", its legend "1D".
                if d.name == "twap" {
                    let keys: Vec<&str> = pairs.iter().map(|(k, _)| *k).collect();
                    let enum_keys: Vec<&str> = want.iter().map(|(k, _)| *k).collect();
                    assert_eq!(keys, enum_keys, "twap legend anchor");
                    continue;
                }
                assert_eq!(*pairs, want, "{} legend {key}", d.name);
            }
        }
        assert!(words >= 5, "ma_ribbon's four and vwap's anchor");
    }

    #[test]
    fn resolve_takes_a_name_or_name_at_version() {
        let macd = by_name("macd").unwrap();
        assert_eq!(macd.id(), "macd@1");
        for ok in ["macd", "macd@1", "macd@7"] {
            assert_eq!(resolve(ok).unwrap().name, "macd", "{ok}");
        }
        for bad in [
            "", "nope", "macd@", "macd@x", "macd@-1", "macd@+1", "macd@1@1", "@1", "macd@1.0",
        ] {
            assert!(resolve(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn offsets_follow_the_params() {
        let ichimoku = by_name("ichimoku").unwrap();
        assert_eq!(
            (ichimoku.offsets)(&json!({"displacement": 30})),
            Ok(vec![0, 0, -29, 29, 29, 29, 29])
        );
        let alligator = by_name("alligator").unwrap();
        assert_eq!((alligator.offsets)(&json!({})), Ok(vec![8, 5, 3]));
        assert_eq!(
            (alligator.offsets)(&json!({"jaw_offset": -1})),
            Ok(vec![-1, 5, 3])
        );
        let dpo = by_name("dpo").unwrap();
        assert_eq!((dpo.offsets)(&json!({})), Ok(vec![0]));
        assert_eq!((dpo.offsets)(&json!({"centered": true})), Ok(vec![-11]));
        assert!((ichimoku.offsets)(&json!({"nope": 1})).is_err());
        // The RVI Offset shifts the RVI plot alone.
        let rvi = by_name("rvi").unwrap();
        assert_eq!((rvi.offsets)(&json!({"offset": 3})), Ok(vec![3, 0, 0, 0]));
    }

    fn paint(rule: Rule) -> Paint {
        Paint::Plot {
            plot: 0,
            rule,
            colors: &["a", "b"],
        }
    }

    fn slots(rule: Rule, col: &[f64]) -> Vec<Option<u8>> {
        let cols = [col.to_vec()];
        (0..col.len())
            .map(|i| paint(rule).slot(&cols, Candle::default(), &Value::Null, i))
            .collect()
    }

    #[test]
    fn sign_splits_at_zero_with_ties_up() {
        let nan = f64::NAN;
        assert_eq!(
            slots(Rule::Sign, &[1.0, 0.0, -1e-11, 1e-11, -1e-9, nan]),
            [Some(0), Some(0), Some(0), Some(0), Some(1), None]
        );
    }

    #[test]
    fn volume_paints_by_the_candle_or_the_previous_close_with_ties_growing() {
        let volume = by_name("volume").unwrap();
        let paint = volume.paints[0];
        let (open, close) = (
            [10.0, 12.0, 11.0, 11.0, 9.0],
            [10.0, 11.0, 11.0, 12.0, f64::NAN],
        );
        let slots = |params: Value| -> Vec<Option<u8>> {
            (0..open.len())
                .map(|i| {
                    let prev_close = i.checked_sub(1).map_or(f64::NAN, |j| close[j]);
                    let candle = Candle {
                        open: open[i],
                        close: close[i],
                        prev_close,
                        src: f64::NAN,
                    };
                    paint.slot(&[], candle, &params, i)
                })
                .collect()
        };
        assert_eq!(
            slots(json!({"prev_close": false})),
            [Some(0), Some(1), Some(0), Some(0), None]
        );
        assert_eq!(
            slots(json!({"prev_close": true})),
            [Some(0), Some(0), Some(0), Some(0), None]
        );
        let falls = Candle {
            open: 5.0,
            close: 4.0,
            prev_close: 4.5,
            src: f64::NAN,
        };
        assert_eq!(
            paint.slot(&[], falls, &json!({"prev_close": true}), 1),
            Some(1)
        );
    }

    #[test]
    fn a_fill_signs_the_column_it_names() {
        let fill = Paint::Fill {
            fill: 0,
            rule: Rule::SignOf(1),
            colors: &["a", "b"],
        };
        let cols = [vec![-1.0; 3], vec![1.0, -1.0, f64::NAN]];
        let got: Vec<_> = (0..3)
            .map(|i| fill.slot(&cols, Candle::default(), &Value::Null, i))
            .collect();
        assert_eq!(got, [Some(0), Some(1), None]);
    }

    #[test]
    fn the_unchecked_rows_and_the_constant_fills_are_the_defaults() {
        let off = |name: &str| -> Vec<&str> {
            by_name(name)
                .unwrap()
                .plots
                .iter()
                .filter(|p| !p.visible)
                .map(|p| p.title)
                .collect()
        };
        assert_eq!(off("volume"), ["Volume MA"]);
        assert_eq!(off("supertrend"), ["Body Middle"]);
        assert_eq!(
            off("ichimoku"),
            ["Kumo Cloud Upper Line", "Kumo Cloud Lower Line"]
        );
        // Pivots has no plots; its lines and labels are drawings.
        assert_eq!(
            off("pivot_point_levels"),
            ["P", "R1", "R2", "R3", "S1", "S2", "S3"]
        );
        assert_eq!(
            DEFS.iter()
                .filter(|d| d.plots.iter().any(|p| !p.visible))
                .count(),
            4
        );
        let at = |name: &str| -> Vec<Value> {
            by_name(name)
                .unwrap()
                .fills
                .iter()
                .map(|f| f.between.wire())
                .collect()
        };
        assert_eq!(at("ulcer_index"), [json!({"plot_at": [0, 0.0]})]);
        assert_eq!(at("aroon_osc"), [json!({"plot_at": [0, 0.0]})]);
        assert_eq!(
            at("bb_percent_b"),
            [
                json!({"levels": [0, 2]}),
                json!({"level_at": [0, 100.0]}),
                json!({"level_at": [2, -100.0]})
            ]
        );
    }

    #[test]
    fn momentum_is_the_macd_histogram() {
        let nan = f64::NAN;
        // i = 0 has no prior bar: not rising.
        assert_eq!(slots(Rule::Momentum, &[1.0]), [Some(1)]);
        assert_eq!(slots(Rule::Momentum, &[-1.0]), [Some(3)]);
        assert_eq!(
            slots(Rule::Momentum, &[1.0, 2.0, 1.0, -1.0, -2.0, -1.0]),
            [Some(1), Some(0), Some(1), Some(3), Some(3), Some(2)]
        );
        // A tie within 1e-10 is not rising; a zero is above.
        assert_eq!(
            slots(Rule::Momentum, &[1.0, 1.0 + 1e-11, 0.0, -1.0 - 1e-11, -1.0]),
            [Some(1), Some(1), Some(1), Some(3), Some(3)]
        );
        assert_eq!(slots(Rule::Momentum, &[0.0, 1e-11]), [Some(1), Some(1)]);
        // A NaN prior counts as not rising, a NaN value draws nothing.
        assert_eq!(
            slots(Rule::Momentum, &[nan, 1.0, nan, -1.0]),
            [None, Some(1), None, Some(3)]
        );
    }

    #[test]
    fn falling_is_diff_at_or_below_zero_and_the_first_bar_is_not_falling() {
        let nan = f64::NAN;
        assert_eq!(slots(Rule::Falling, &[5.0]), [Some(1)]);
        assert_eq!(
            slots(Rule::Falling, &[1.0, 2.0, 2.0, 1.0, -1.0, 3.0]),
            [Some(1), Some(1), Some(0), Some(0), Some(0), Some(1)]
        );
        // A change within 1e-10 is flat, so falling.
        assert_eq!(
            slots(Rule::Falling, &[1.0, 1.0 + 1e-11, 1.0 + 1e-9]),
            [Some(1), Some(0), Some(1)]
        );
        // A NaN prior is not falling, a NaN value draws nothing.
        assert_eq!(
            slots(Rule::Falling, &[nan, 1.0, nan, -1.0]),
            [None, Some(1), None, Some(1)]
        );
    }

    #[test]
    fn paints_follow_the_standard_colours() {
        let paint = |name: &str| by_name(name).unwrap().paints[0];
        let momentum: &[&str] = &["#26a69a", "#b2dfdb", "#ffcdd2", "#ff5252"];
        for name in ["macd", "ppo"] {
            assert_eq!(
                paint(name),
                Paint::Plot {
                    plot: 0,
                    rule: Rule::Momentum,
                    colors: momentum
                },
                "{name}"
            );
        }
        assert_eq!(
            paint("awesome"),
            Paint::Plot {
                plot: 0,
                rule: Rule::Falling,
                colors: &["#F44336", "#009688"]
            }
        );
        assert_eq!(
            by_name("bbtrend").unwrap().paints,
            [Paint::Plot {
                plot: 0,
                rule: Rule::Strength,
                colors: &["#089981BF", "#08998180", "#F2364580", "#F23645BF"],
            }]
        );
    }

    #[test]
    fn streak_is_woodies_ccis_histogram_colour() {
        let nan = f64::NAN;
        let col = [
            1.0, 1.0, 1.0, 1.0, 1.0, 2.0, -1.0, -1.0, -1.0, -1.0, -1.0, -2.0,
        ];
        assert_eq!(
            slots(Rule::Streak, &col),
            [
                // No five prior bars: mixed, so positive is slot 1.
                Some(1),
                Some(1),
                Some(1),
                Some(1),
                Some(1),
                // Five up before a positive value: slot 0, which the mixed rule gives 1.
                Some(0),
                // Row 6 follows an up run and rows 7..10 mixed runs, all negative: slot 0.
                Some(0),
                Some(0),
                Some(0),
                Some(0),
                Some(0),
                // Five down before a negative value: slot 1, which the mixed rule gives 0.
                Some(1),
            ]
        );
        // A zero among the prior five is neither up nor down; a NaN draws nothing and breaks a run.
        assert_eq!(
            slots(Rule::Streak, &[1.0, 1.0, 1.0, 1.0, 0.0, -1.0]),
            [Some(1), Some(1), Some(1), Some(1), Some(1), Some(0)]
        );
        assert_eq!(
            slots(Rule::Streak, &[1.0, 1.0, nan, 1.0, 1.0, -1.0]),
            [Some(1), Some(1), None, Some(1), Some(1), Some(0)]
        );
    }

    #[test]
    fn strength_is_bbtrends_histogram_colour() {
        let nan = f64::NAN;
        // Row 0 has no prior bar: weak positive whatever the sign.
        assert_eq!(slots(Rule::Strength, &[1.0]), [Some(1)]);
        assert_eq!(slots(Rule::Strength, &[-1.0]), [Some(1)]);
        assert_eq!(
            slots(Rule::Strength, &[1.0, 2.0, 1.0, -1.0, -2.0, -1.0]),
            [Some(1), Some(0), Some(1), Some(3), Some(3), Some(2)]
        );
        // Equal to the previous bar: positive is strong, negative strong; within 1e-10 is equal.
        assert_eq!(
            slots(
                Rule::Strength,
                &[1.0, 1.0, 1.0 - 1e-11, -1.0, -1.0, -1.0 + 1e-11]
            ),
            [Some(1), Some(0), Some(0), Some(3), Some(3), Some(3)]
        );
        // Zero is the default branch; a NaN prior is no prior bar, a NaN value draws nothing.
        assert_eq!(
            slots(Rule::Strength, &[1.0, 0.0, 1.0, nan, 1.0, nan, -1.0]),
            [Some(1), Some(1), Some(0), None, Some(1), None, Some(1)]
        );
    }

    #[test]
    fn above_is_strict_with_ties_within_1e_10_below() {
        let nan = f64::NAN;
        let cols = [
            vec![2.0, 1.0, 1.0 + 1e-11, 1.0 + 1e-9, nan, 1.0],
            vec![1.0, 1.0, 1.0, 1.0, 1.0, nan],
        ];
        let p = Paint::Fill {
            fill: 0,
            rule: Rule::Above(0, 1),
            colors: &["a", "b"],
        };
        let got: Vec<_> = (0..6)
            .map(|i| p.slot(&cols, Candle::default(), &Value::Null, i))
            .collect();
        assert_eq!(got, [Some(0), Some(1), Some(1), Some(0), None, None]);
    }

    #[test]
    fn a_two_slot_fill_with_alpha_colours_picks_its_slot_per_bar() {
        let cols = [vec![3.0, 1.0, 2.0, f64::NAN], vec![2.0, 3.0, 2.0, 1.0]];
        let p = Paint::Fill {
            fill: 0,
            rule: Rule::Above(0, 1),
            colors: &["#00E676E6", "#E040FBE6"],
        };
        let got: Vec<_> = (0..4)
            .map(|i| p.slot(&cols, Candle::default(), &Value::Null, i))
            .collect();
        assert_eq!(got, [Some(0), Some(1), Some(1), None]);
    }

    #[test]
    fn paints_take_two_valid_colours_a_line_too() {
        let word = |c: &str| {
            matches!(c, "accent" | "up" | "down")
                || (matches!(c.len(), 7 | 9)
                    && c.starts_with('#')
                    && c[1..].bytes().all(|b| b.is_ascii_hexdigit()))
        };
        for d in DEFS {
            for paint in d.paints {
                let colors = match *paint {
                    Paint::Plot { plot, colors, .. } => {
                        assert!(plot < d.plots.len(), "{}", d.name);
                        colors
                    }
                    Paint::Fill { rule, colors, .. } => {
                        assert!(
                            matches!(rule, Rule::Above(..) | Rule::SignOf(_)),
                            "{}",
                            d.name
                        );
                        colors
                    }
                };
                assert!(colors.len() >= 2, "{}", d.name);
                assert!(colors.iter().all(|c| word(c)), "{} {colors:?}", d.name);
            }
        }
    }

    /// Relative volume's columns are `ratio > 1 ? green : red`
    /// at 70 transparency, per bar.
    #[test]
    fn relative_volume_columns_are_green_above_one_else_red() {
        let d = by_name("relative_volume").unwrap();
        let paint = d.paints.first().expect("a paint");
        let cols = [vec![1.5, 1.0, 0.5, f64::NAN]];
        let slots: Vec<Option<u8>> = (0..4)
            .map(|i| paint.slot(&cols, Candle::default(), &Value::Null, i))
            .collect();
        assert_eq!(slots, [Some(0), Some(1), Some(1), None]);
        let Paint::Plot { colors, .. } = *paint else {
            panic!("a plot paint")
        };
        assert_eq!(colors, ["#4CAF504D", "#F236454D"]);
    }

    /// Volatility Stop's crosses are teal while the source is at or above
    /// the stop (`uptrend`), else red.
    #[test]
    fn volatility_stop_is_red_while_the_source_is_under_it() {
        let d = by_name("volatility_stop").unwrap();
        let paint = d.paints.first().expect("a paint");
        let cols = [vec![10.0, 10.0, 10.0, f64::NAN]];
        let slots: Vec<Option<u8>> = [11.0, 10.0, 9.0, 9.0]
            .into_iter()
            .enumerate()
            .map(|(i, src)| {
                let candle = Candle {
                    src,
                    ..Candle::default()
                };
                paint.slot(&cols, candle, &Value::Null, i)
            })
            .collect();
        assert_eq!(slots, [Some(0), Some(0), Some(1), None]);
        let Paint::Plot { colors, .. } = *paint else {
            panic!("a plot paint")
        };
        assert_eq!(colors, ["#009688", "#F44336"]);
    }

    #[test]
    fn session_levels_break_at_na() {
        for (def, plots) in [
            ("opening_range", &["or_high", "or_low"][..]),
            ("premarket_range", &["pm_high", "pm_low"]),
            ("prior_day_levels", &["pdh", "pdl", "pdc"]),
            (
                "pivot_point_levels",
                &["p", "r1", "r2", "r3", "s1", "s2", "s3"],
            ),
        ] {
            let d = by_name(def).unwrap();
            assert_eq!(d.plots.len(), plots.len(), "{def}");
            for (p, name) in d.plots.iter().zip(plots) {
                assert_eq!((p.name, p.kind), (*name, Kind::LineBreaks), "{def}");
            }
        }
    }

    #[test]
    fn plot_widths_follow_the_standard_widths() {
        let width = |def: &str, plot: &str| {
            by_name(def)
                .unwrap()
                .plots
                .iter()
                .find(|p| p.name == plot)
                .unwrap()
                .width
        };
        assert_eq!(
            (width("median", "median"), width("median", "upper")),
            (3, 1)
        );
        assert_eq!(
            (width("ma_cross", "cross"), width("ma_cross", "short")),
            (4, 1)
        );
    }

    #[test]
    fn source_words_round_trip_and_hlcc4_doubles_the_close() {
        for word in Source::WORDS {
            assert_eq!(Source::from_word(word).map(Source::word), Some(*word));
        }
        assert_eq!(Source::from_word("hlc"), None);
        let bar = Bar {
            high: 12.0,
            low: 8.0,
            close: 11.0,
            ..Bar::default()
        };
        assert_eq!(Source::Hlcc4.of(&bar), 10.5);
    }
}
