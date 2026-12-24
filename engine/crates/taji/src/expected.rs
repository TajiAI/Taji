//! Expected answers kept with a written plugin or indicator: types, validation,
//! value comparison (reusing [`crate::indicators::compare::agree`]), and
//! kernel-written change sentences ([`moved`]) that never quote agent text.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::path::Path;
use std::str::FromStr;

use rust_decimal::Decimal;
use schemars::JsonSchema;
use serde::de::Error;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use taji_brokerage::Subject;
use taji_plugin::{ColumnDecl, ColumnType, ProductDecl};
use taji_types::{OHLCV, px};

use crate::indicators::compare::agree;

/// Most expected-answer cases per tool.
pub const MAX_CASES: usize = 16;
/// Most characters in `said`.
pub const MAX_SAID: usize = 200;
/// Most differing cells listed in one refusal.
pub const MAX_LISTED_CELLS: usize = 10;
/// Most changed rows of one case told by [`moved`] before `"and N more rows"`.
const MAX_MOVED_ROWS: usize = 10;
/// The least slack of an expected 0 with no `tol`: a share of it is 0, which float rounding alone is past.
const ZERO_SLACK: f64 = 1e-9;
/// The columns holding a row's instant, and whether each counts milliseconds.
const INSTANTS: [(&str, bool); 2] = [("ts_ms", true), ("ts_utc", false)];
/// Most bytes in an indicator's `expected` JSON payload (256 KiB).
pub const MAX_INDICATOR_BYTES: usize = 256 << 10;

/// Who vouches for an expected answer.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum By {
    Trader,
    Hand,
    Last,
}

impl By {
    /// Kernel-written label for this provenance.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Trader => "the trader said so",
            Self::Hand => "worked by hand",
            Self::Last => "only what the last version answered",
        }
    }

    /// Refusal fix guidance for a mismatch against a case of this provenance.
    #[must_use]
    pub const fn fix(self) -> &'static str {
        match self {
            Self::Trader => "correct the code; change this answer only on the trader's word",
            Self::Hand => "work it again by hand, then correct the code or the answer",
            Self::Last => {
                "if the change is meant, replace the answer in this write and tell the trader what moved"
            }
        }
    }
}

impl fmt::Display for By {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// One plugin case's `expected/<case>/answer.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PluginAnswer {
    /// Bare `[[products]]` name, so a fork keeps it.
    pub product: String,
    /// The item, `kind:key`; absent or null where the read names no item.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    pub symbol: Option<Subject>,
    /// The product's other query words.
    #[serde(default)]
    pub words: BTreeMap<String, String>,
    /// UTC seconds, inclusive; null is open.
    #[serde(default)]
    pub from: Option<i64>,
    /// UTC seconds, exclusive; null is open.
    #[serde(default)]
    pub to: Option<i64>,
    /// Provenance of the expected answer.
    pub by: By,
    /// One line of 1 to 200 characters explaining where the answer came from.
    pub said: String,
    /// Explicit numeric tolerance; unset uses half a unit of the finest fractional digit in that column.
    #[serde(default)]
    pub tol: Option<Decimal>,
    /// Expected rows; unnamed rows and columns are not judged. A figure is text (`"1.50"`), whose last digit is kept, or a whole number; an instant is an integer.
    pub rows: Vec<BTreeMap<String, Value>>,
}

/// One bar of an indicator's expected answer: `[time, open, high, low, close, volume]`, its time the open in UTC seconds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ExpectedBar(
    pub i64,
    pub Decimal,
    pub Decimal,
    pub Decimal,
    pub Decimal,
    pub Decimal,
);

impl ExpectedBar {
    #[must_use]
    pub fn to_ohlcv(&self) -> OHLCV {
        OHLCV {
            time: self.0,
            open: self.1,
            high: self.2,
            low: self.3,
            close: self.4,
            volume: self.5,
            ..OHLCV::default()
        }
    }
}

/// One bar's expected value in an indicator's expected answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExpectedValue {
    /// The bar's open, UTC seconds; for a daily or longer bar, any time on its UTC date.
    pub at: i64,
    /// Expected value: text (`"1.50"`), whose last digit is kept, or a whole number; `null` for na.
    #[serde(default, deserialize_with = "as_written")]
    #[schemars(!default, transform = whole)]
    pub value: Option<Decimal>,
}

fn as_written<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Decimal>, D::Error> {
    let figure = Value::deserialize(deserializer)?;
    if let Some(why) = clipped(&figure) {
        return Err(D::Error::custom(why));
    }
    Option::deserialize(figure).map_err(D::Error::custom)
}

/// `figure`'s schema, whose JSON number is a whole one.
fn whole(figure: &mut schemars::Schema) {
    if let Some(Value::Array(types)) = figure.get_mut("type") {
        for one in types.iter_mut().filter(|one| *one == "number") {
            *one = "integer".into();
        }
    }
}

/// Why `figure` is refused: a JSON number drops a fraction's last 0, and with it
/// how closely the answer is held.
fn clipped(figure: &Value) -> Option<String> {
    figure.is_f64().then(|| {
        format!(
            "{figure} is a JSON number: write a figure with a fraction as text (\"1.50\"), so its last digit is kept"
        )
    })
}

/// `value`'s figures: a list's, else itself.
fn figures(value: &Value) -> &[Value] {
    value
        .as_array()
        .map_or(std::slice::from_ref(value), Vec::as_slice)
}

/// One expected-answer case for a written indicator, an item of `expected` in its `<N>.expected.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IndicatorAnswer {
    /// Case name, `[a-z0-9-]{1,64}`.
    pub name: String,
    /// Parameters passed to the indicator.
    #[serde(default)]
    pub params: BTreeMap<String, Value>,
    /// The item, `kind:key`.
    #[schemars(with = "String")]
    pub symbol: Subject,
    /// Bar interval word (`15m`, `D`).
    pub timeframe: String,
    /// Synthetic bars to run the indicator on.
    pub bars: Vec<ExpectedBar>,
    /// Plot name; unset selects the indicator's only plot.
    #[serde(default)]
    pub plot: Option<String>,
    /// Provenance of the expected answer.
    pub by: By,
    /// One line of 1 to 200 characters explaining where the answer came from.
    pub said: String,
    /// Explicit numeric tolerance; unset uses half a unit of the finest fractional digit.
    #[serde(default)]
    pub tol: Option<Decimal>,
    /// Expected plot values at named bar opens.
    pub values: Vec<ExpectedValue>,
}

/// One plugin expected-answer case as loaded from `expected/<name>/`.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginCase {
    pub name: String,
    pub answer: PluginAnswer,
    /// Recorded vendor bodies under `bodies/`, keyed by relative path.
    pub bodies: BTreeMap<String, String>,
    /// Case fixtures under `fixtures/<product>.jsonl`, keyed by product name.
    pub fixtures: BTreeMap<String, String>,
}

/// Either kind of expected-answer case, for [`moved`].
pub trait Case {
    fn name(&self) -> &str;
    fn by(&self) -> By;
    /// What `new` holds otherwise, a clause each: how closely it is held and on whose word, then its rows.
    fn diff(&self, new: &Self) -> Vec<String>;
}

/// The `$defs` of `schema/taji.json` that an expected answer's file is.
#[cfg(test)]
pub(crate) fn defs() -> serde_json::Map<String, Value> {
    // JSON Schema defines no number format.
    let bare = |schema: &mut schemars::Schema| {
        schema.remove("format");
    };
    let mut held = schemars::generate::SchemaSettings::draft2020_12()
        .with_transform(schemars::transform::RecursiveTransform(bare))
        .into_generator();
    held.subschema_for::<PluginAnswer>();
    held.subschema_for::<IndicatorAnswer>();
    held.take_definitions(true)
}

/// Whether `name` matches `[a-z0-9-]{1,64}`.
#[must_use]
pub fn valid_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Whether `name` is a safe column identifier (`[a-z0-9_]{1,64}`).
fn valid_column_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Validates `said`: one line of 1 to 200 characters.
///
/// # Errors
/// Describes why `said` is outside the bounds.
pub fn valid_said(said: &str) -> Result<(), String> {
    let chars = said.chars().count();
    if chars == 0 || said.trim().is_empty() {
        return Err("`said` must be 1 to 200 characters".into());
    }
    if chars > MAX_SAID {
        return Err(format!("`said` is {chars} characters, at most {MAX_SAID}"));
    }
    if said
        .chars()
        .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
    {
        return Err("`said` must be one line with no control characters".into());
    }
    Ok(())
}

impl PluginAnswer {
    /// Validates structural bounds independent of the plugin manifest.
    ///
    /// # Errors
    /// Describes the first failing rule.
    pub fn validate(&self) -> Result<(), String> {
        if self.product.is_empty() {
            return Err("`product` must not be empty".into());
        }
        valid_said(&self.said)?;
        if let (Some(from), Some(to)) = (self.from, self.to)
            && from >= to
        {
            return Err(format!("`from` {from} is not before `to` {to}"));
        }
        if self.tol.is_some_and(|t| t < Decimal::ZERO) {
            return Err("`tol` must be 0 or more".into());
        }
        if self.rows.is_empty() {
            return Err("`rows` must hold at least one row".into());
        }
        for (i, row) in self.rows.iter().enumerate() {
            if row.is_empty() {
                return Err(format!("row {i} names no column"));
            }
            for (name, value) in row {
                if let Some(why) = figures(value).iter().find_map(clipped) {
                    return Err(format!("row {i}: `{name}`: {why}"));
                }
            }
        }
        Ok(())
    }
}

impl IndicatorAnswer {
    /// Validates structural bounds independent of the indicator manifest.
    ///
    /// # Errors
    /// Describes the first failing rule.
    pub fn validate(&self) -> Result<(), String> {
        if !valid_name(&self.name) {
            return Err(format!(
                "case name `{}` must match [a-z0-9-]{{1,64}}",
                self.name
            ));
        }
        valid_said(&self.said)?;
        if self.tol.is_some_and(|t| t < Decimal::ZERO) {
            return Err("`tol` must be 0 or more".into());
        }
        if self.bars.is_empty() {
            return Err("`bars` must hold at least one bar".into());
        }
        if self.bars.windows(2).any(|w| w[1].0 <= w[0].0) {
            return Err("`bars` must be strictly ascending by timestamp".into());
        }
        if (self.bars.first().into_iter().chain(self.bars.last()))
            .any(|bar| jiff::Timestamp::from_second(bar.0).is_err())
        {
            return Err("a bar's time is UTC seconds".into());
        }
        if self.values.is_empty() {
            return Err("`values` must hold at least one expected value".into());
        }
        Ok(())
    }
}

/// Holds an indicator's cases to their count, their size, distinct names and each one's own bounds.
///
/// # Errors
/// Describes the first failing rule.
pub fn validate_indicator(cases: &[IndicatorAnswer]) -> Result<(), String> {
    if cases.len() > MAX_CASES {
        return Err(format!(
            "at most {MAX_CASES} expected cases; found {}",
            cases.len()
        ));
    }
    if indicator_file(cases).len() > MAX_INDICATOR_BYTES {
        return Err(format!(
            "`expected` is past {} KiB",
            MAX_INDICATOR_BYTES >> 10
        ));
    }
    let mut names = HashSet::new();
    for case in cases {
        case.validate()
            .map_err(|why| format!("{}: {why}", case.name))?;
        if !names.insert(&case.name) {
            return Err(format!("two cases are named {}", case.name));
        }
    }
    Ok(())
}

/// Validates every named column and value shape in `answer` against `decl`, each row naming its instant where `decl` has one.
///
/// # Errors
/// Describes the first unknown column, unknown word, incompatible expected value, or row of no instant.
pub fn validate_plugin_against(answer: &PluginAnswer, decl: &ProductDecl) -> Result<(), String> {
    for key in answer.words.keys() {
        if !decl.words.iter().any(|w| w.name == *key) {
            return Err(format!("unknown word `{key}` on product `{}`", decl.name));
        }
    }
    let cols: HashMap<&str, &ColumnDecl> =
        decl.columns.iter().map(|c| (c.name.as_str(), c)).collect();
    let instants: Vec<&str> = (INSTANTS.into_iter())
        .filter_map(|(name, _)| cols.contains_key(name).then_some(name))
        .collect();
    for (i, row) in answer.rows.iter().enumerate() {
        for (col_name, value) in row {
            let Some(col) = cols.get(col_name.as_str()) else {
                return Err(format!(
                    "unknown column `{col_name}` on product `{}`",
                    decl.name
                ));
            };
            if value.is_null() {
                if !col.nullable {
                    return Err(format!("row {i}: column `{col_name}` is not nullable"));
                }
                continue;
            }
            if instants.contains(&col_name.as_str()) && value.as_i64().is_none() {
                return Err(format!(
                    "row {i}: `{col_name}` is an instant: write it as an integer, not {value}"
                ));
            }
            if !expected_value_fits(col.r#type, value) {
                return Err(format!(
                    "row {i}: column `{col_name}` expected value does not match {}",
                    col.r#type.as_str()
                ));
            }
        }
        let named = |name: &&str| row.get(*name).is_some_and(|at| !at.is_null());
        if !instants.is_empty() && !instants.iter().any(named) {
            return Err(format!(
                "row {i} names no `{}`: say the instant it is of, or any row's would pass",
                instants.join("` or `")
            ));
        }
    }
    Ok(())
}

fn expected_value_fits(kind: ColumnType, value: &Value) -> bool {
    let numeric = |v: &Value| value_decimal(v).is_some();
    let list = |item: &dyn Fn(&Value) -> bool| value.as_array().is_some_and(|a| a.iter().all(item));
    match kind {
        ColumnType::String => value.is_string(),
        ColumnType::Date => value
            .as_str()
            .is_some_and(|s| jiff::civil::Date::from_str(s).is_ok()),
        ColumnType::Bool => value.is_boolean(),
        ColumnType::Int | ColumnType::Float | ColumnType::Decimal => numeric(value),
        ColumnType::ListInt | ColumnType::ListFloat | ColumnType::ListDecimal => list(&numeric),
    }
}

fn parse_decimal(s: &str) -> Option<Decimal> {
    Decimal::from_str(s)
        .or_else(|_| Decimal::from_scientific(s))
        .ok()
}

fn value_decimal(v: &Value) -> Option<Decimal> {
    match v {
        Value::Number(n) => parse_decimal(&n.to_string()),
        Value::String(s) => parse_decimal(s),
        _ => None,
    }
}

/// Half a unit of the finest fractional digit; 0 when only whole numbers were given.
fn column_slack(finest: u32) -> f64 {
    if finest == 0 {
        0.0
    } else {
        0.5 * 10_f64.powi(-(finest as i32))
    }
}

/// Formats a UTC timestamp: `YYYY-MM-DD` at UTC midnight, else RFC 3339.
#[must_use]
pub fn format_instant(ts: i64, is_ms: bool) -> String {
    if is_ms {
        if let Ok(t) = jiff::Timestamp::from_millisecond(ts) {
            return if ts.rem_euclid(86_400_000) == 0 {
                t.strftime("%Y-%m-%d").to_string()
            } else {
                t.to_string()
            };
        }
    } else if let Ok(t) = jiff::Timestamp::from_second(ts) {
        return if ts.rem_euclid(86_400) == 0 {
            t.strftime("%Y-%m-%d").to_string()
        } else {
            t.to_string()
        };
    }
    ts.to_string()
}

fn fmt_value(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => {
            if let Some(d) = parse_decimal(s) {
                d.to_string()
            } else {
                serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
            }
        }
        other => other.to_string(),
    }
}

fn fmt_opt_decimal(d: Option<Decimal>) -> String {
    match d {
        Some(d) => d.to_string(),
        None => "null".into(),
    }
}

/// Safe scalar formatting for [`moved`]: numbers, valid decimals, bools and null only.
/// Returns `None` for arbitrary strings or compound values so agent prose is never quoted.
fn fmt_safe_scalar(v: &Value) -> Option<String> {
    match v {
        Value::Null => Some("null".into()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Number(n) => Some(n.to_string()),
        Value::String(s) => parse_decimal(s).map(|d| d.to_string()),
        Value::Array(_) | Value::Object(_) => None,
    }
}

/// The most fractional digits given in each column of `rows` holding numbers, or lists of them, alone.
fn finest(rows: &[BTreeMap<String, Value>]) -> BTreeMap<&str, u32> {
    let mut columns: BTreeMap<&str, Option<u32>> = BTreeMap::new();
    for (name, value) in rows.iter().flatten() {
        let held = columns.entry(name).or_insert(Some(0));
        for item in figures(value).iter().filter(|item| !item.is_null()) {
            *held = (held.zip(value_decimal(item))).map(|(finest, d)| finest.max(d.scale()));
        }
    }
    (columns.into_iter())
        .filter_map(|(name, finest)| Some((name, finest?)))
        .collect()
}

/// The most fractional digits given in `values`.
fn finest_value(values: &[ExpectedValue]) -> u32 {
    let given = values.iter().filter_map(|v| v.value);
    given.map(|value| value.scale()).max().unwrap_or(0)
}

/// `got` against `expected`: within `tol`, unset half a unit of the `finest` digit.
fn number_agrees(got: f64, expected: Decimal, tol: Option<Decimal>, finest: u32) -> bool {
    let least = if expected.is_zero() { ZERO_SLACK } else { 0.0 };
    agree(
        got,
        px::to_f64(expected),
        tol.map(px::to_f64),
        column_slack(finest).max(least),
    )
}

fn scalar_agrees(
    kind: ColumnType,
    exp: &Value,
    got: &Value,
    tol: Option<Decimal>,
    finest: u32,
) -> bool {
    if exp.is_null() {
        return got.is_null();
    }
    if got.is_null() {
        return false;
    }
    match kind {
        ColumnType::String | ColumnType::Date => {
            exp.as_str().zip(got.as_str()).is_some_and(|(e, g)| e == g)
        }
        ColumnType::Bool => exp
            .as_bool()
            .zip(got.as_bool())
            .is_some_and(|(e, g)| e == g),
        ColumnType::Int | ColumnType::Decimal => {
            let Some((e, g)) = value_decimal(exp).zip(value_decimal(got)) else {
                return false;
            };
            match tol {
                Some(tol) => e.checked_sub(g).is_some_and(|off| off.abs() <= tol),
                None if finest == 0 && !e.is_zero() => e == g,
                None => number_agrees(px::to_f64(g), e, None, finest),
            }
        }
        ColumnType::Float => {
            let Some((e, g)) = value_decimal(exp).zip(got.as_f64()) else {
                return false;
            };
            if !g.is_finite() {
                return false;
            }
            number_agrees(g, e, tol, finest)
        }
        ColumnType::ListInt | ColumnType::ListFloat | ColumnType::ListDecimal => {
            let item_kind = match kind {
                ColumnType::ListInt => ColumnType::Int,
                ColumnType::ListFloat => ColumnType::Float,
                ColumnType::ListDecimal => ColumnType::Decimal,
                _ => unreachable!(),
            };
            let Some((e, g)) = exp.as_array().zip(got.as_array()) else {
                return false;
            };
            e.len() == g.len()
                && e.iter()
                    .zip(g.iter())
                    .all(|(ev, gv)| scalar_agrees(item_kind, ev, gv, tol, finest))
        }
    }
}

/// Compares `got_rows` against `answer` under `decl`'s schema.
///
/// # Errors
/// Refusal detail `<case>: <diffs> (<by>: <said>)`, without the leading `expected: ` step prefix.
pub fn compare_plugin(
    case: &str,
    answer: &PluginAnswer,
    decl: &ProductDecl,
    got_rows: &[Value],
) -> Result<(), String> {
    let cols: HashMap<&str, ColumnType> = decl
        .columns
        .iter()
        .map(|c| (c.name.as_str(), c.r#type))
        .collect();
    let scales = finest(&answer.rows);

    let mut listed = Vec::new();
    let mut total_diffs = 0usize;
    let mut push_diff = |msg: String| {
        total_diffs += 1;
        if listed.len() < MAX_LISTED_CELLS {
            listed.push(msg);
        }
    };

    for (row_idx, exp_row) in answer.rows.iter().enumerate() {
        let instants: Vec<(&str, bool, i64)> = (INSTANTS.into_iter())
            .filter(|(name, _)| cols.contains_key(name))
            .filter_map(|(name, ms)| Some((name, ms, exp_row.get(name)?.as_i64()?)))
            .collect();
        let of = |row: &&Value| {
            (instants.iter())
                .all(|&(name, _, at)| row.get(name).and_then(Value::as_i64) == Some(at))
        };
        let candidates: Vec<&Value> = got_rows.iter().filter(of).collect();
        let place = match instants.first() {
            Some(&(_, ms, at)) => format!("at {}", format_instant(at, ms)),
            None => format!("row {row_idx}"),
        };

        if candidates.is_empty() {
            let first_col = exp_row
                .iter()
                .find(|(name, _)| instants.iter().all(|(instant, ..)| name != instant));
            match first_col {
                Some((col, val)) => push_diff(format!(
                    "`{col}` {place} expected {}, got no row",
                    fmt_value(val)
                )),
                None => push_diff(format!("{place} expected a row, got no row")),
            }
            continue;
        }

        let mut best: Option<Vec<(&str, &Value, Value)>> = None;
        for cand in &candidates {
            let mut diffs = Vec::new();
            for (col, exp_val) in exp_row {
                let Some(&kind) = cols.get(col.as_str()) else {
                    continue;
                };
                let got_val = cand.get(col).cloned().unwrap_or(Value::Null);
                let finest = scales.get(col.as_str()).copied().unwrap_or(0);
                if !scalar_agrees(kind, exp_val, &got_val, answer.tol, finest) {
                    diffs.push((col.as_str(), exp_val, got_val));
                }
            }
            if diffs.is_empty() {
                best = Some(Vec::new());
                break;
            }
            if best.as_ref().is_none_or(|prev| diffs.len() < prev.len()) {
                best = Some(diffs);
            }
        }

        if let Some(diffs) = best {
            for (col, exp_val, got_val) in diffs {
                push_diff(format!(
                    "`{col}` {place} expected {}, got {}",
                    fmt_value(exp_val),
                    fmt_value(&got_val)
                ));
            }
        }
    }

    if total_diffs == 0 {
        return Ok(());
    }
    if total_diffs > MAX_LISTED_CELLS {
        listed.push(format!("and {} more", total_diffs - MAX_LISTED_CELLS));
    }
    Err(format!(
        "{case}: {} ({}: {})",
        listed.join("; "),
        answer.by.label(),
        answer.said
    ))
}

/// Compares `got` plot values over `opens` against `answer`.
///
/// # Errors
/// Refusal detail `<case>: <diffs> (<by>: <said>)`, without the leading `invariant expected: ` prefix.
pub fn compare_indicator(
    answer: &IndicatorAnswer,
    opens: &[i64],
    got: &[f64],
    dated: bool,
) -> Result<(), String> {
    let key = |at: i64| if dated { at.div_euclid(86_400) } else { at };
    let bars: HashMap<i64, usize> = opens
        .iter()
        .enumerate()
        .map(|(i, &open)| (key(open), i))
        .collect();
    let finest = finest_value(&answer.values);

    let mut listed = Vec::new();
    let mut total_diffs = 0usize;
    let mut push_diff = |msg: String| {
        total_diffs += 1;
        if listed.len() < MAX_LISTED_CELLS {
            listed.push(msg);
        }
    };

    for ExpectedValue { at, value } in &answer.values {
        let place = format!("at {}", format_instant(*at, false));
        let Some(&idx) = bars.get(&key(*at)) else {
            push_diff(format!(
                "{place} expected {}, got no bar",
                fmt_opt_decimal(*value)
            ));
            continue;
        };
        let actual = got.get(idx).copied().unwrap_or(f64::NAN);
        match value {
            None => {
                if actual.is_finite() {
                    push_diff(format!("{place} expected null, got {actual}"));
                }
            }
            Some(exp) => {
                if !actual.is_finite() {
                    push_diff(format!("{place} expected {exp}, got na"));
                } else if !number_agrees(actual, *exp, answer.tol, finest) {
                    push_diff(format!("{place} expected {exp}, got {actual}"));
                }
            }
        }
    }

    if total_diffs == 0 {
        return Ok(());
    }
    if total_diffs > MAX_LISTED_CELLS {
        listed.push(format!("and {} more", total_diffs - MAX_LISTED_CELLS));
    }
    Err(format!(
        "{}: {} ({}: {})",
        answer.name,
        listed.join("; "),
        answer.by.label(),
        answer.said
    ))
}

/// One kernel-written sentence per changed or dropped case, the trader's first,
/// then those worked by hand. Added cases are not listed.
/// Never quotes `said` or string values so agent text cannot speak as Taji.
#[must_use]
pub fn moved<C: Case>(before: &[C], after: &[C]) -> Vec<String> {
    let mut before: Vec<&C> = before.iter().collect();
    before.sort_by(|a, b| (a.by(), a.name()).cmp(&(b.by(), b.name())));
    (before.into_iter())
        .filter_map(|old| {
            let clauses = match after.iter().find(|new| new.name() == old.name()) {
                Some(new) => old.diff(new),
                None => vec!["case was dropped".into()],
            };
            let shown = if valid_name(old.name()) {
                old.name()
            } else {
                "a case"
            };
            (!clauses.is_empty())
                .then(|| format!("{shown} ({}): {}", old.by().label(), clauses.join("; ")))
        })
        .collect()
}

/// How closely an answer is held where its case states no `tol`.
fn closely(finest: u32) -> String {
    match finest {
        0 => "exact".into(),
        n => format!("to 0.{:0>1$}", 5, n as usize + 1),
    }
}

/// `held to 0.05, was exact`: with no `tol`, the digits an answer is spelled in hold it.
fn diff_finest(old: u32, new: u32) -> Option<String> {
    (old != new).then(|| format!("held {}, was {}", closely(new), closely(old)))
}

/// `rows`, a clause each, the first [`MAX_MOVED_ROWS`] told and the rest counted.
fn cut(mut rows: Vec<String>) -> Vec<String> {
    let more = rows.len().saturating_sub(MAX_MOVED_ROWS);
    if more > 0 {
        rows.truncate(MAX_MOVED_ROWS);
        let noun = if more == 1 { "row" } else { "rows" };
        rows.push(format!("and {more} more {noun}"));
    }
    rows
}

fn diff_tol(old: Option<Decimal>, new: Option<Decimal>, out: &mut Vec<String>) {
    if old == new {
        return;
    }
    match (old, new) {
        (None, Some(n)) => out.push(format!("tolerance set to {n}")),
        (Some(o), None) => out.push(format!("tolerance removed (was {o})")),
        (Some(o), Some(n)) => out.push(format!("tolerance was {o}, now {n}")),
        (None, None) => {}
    }
}

fn diff_by(old: By, new: By, out: &mut Vec<String>) {
    if old != new {
        out.push(format!("basis is now {}", new.label()));
    }
}

fn fmt_window(from: Option<i64>, to: Option<i64>) -> String {
    let f = from.map_or_else(|| "open".into(), |t| format_instant(t, false));
    let t = to.map_or_else(|| "open".into(), |t| format_instant(t, false));
    format!("{f}..{t}")
}

fn safe_col_label(col: &str) -> String {
    if valid_column_name(col) {
        format!("`{col}`")
    } else {
        "a column".into()
    }
}

/// What moved in one row, `None` where nothing did.
fn diff_row_maps(
    old_row: &BTreeMap<String, Value>,
    new_row: &BTreeMap<String, Value>,
    place: &str,
    skip_col: Option<&str>,
) -> Option<String> {
    let mut out = Vec::new();
    for (col, old_val) in old_row {
        if skip_col == Some(col.as_str()) {
            continue;
        }
        let col_label = safe_col_label(col);
        match new_row.get(col) {
            None => out.push(format!("{col_label} {place} was dropped")),
            Some(new_val) if new_val != old_val => {
                match (fmt_safe_scalar(old_val), fmt_safe_scalar(new_val)) {
                    (Some(o), Some(n)) => out.push(format!("{col_label} {place} was {o}, now {n}")),
                    _ => out.push(format!("{col_label} {place} changed")),
                }
            }
            Some(_) => {}
        }
    }
    for col in new_row.keys() {
        if skip_col == Some(col.as_str()) || old_row.contains_key(col) {
            continue;
        }
        let col_label = safe_col_label(col);
        out.push(format!("{col_label} {place} was added"));
    }
    (!out.is_empty()).then(|| out.join("; "))
}

fn detect_instant_col(
    a: &[BTreeMap<String, Value>],
    b: &[BTreeMap<String, Value>],
) -> Option<(&'static str, bool)> {
    let has = |col: &str| {
        a.iter()
            .chain(b.iter())
            .any(|r| r.get(col).and_then(Value::as_i64).is_some())
    };
    if has("ts_ms") {
        Some(("ts_ms", true))
    } else if has("ts_utc") {
        Some(("ts_utc", false))
    } else {
        None
    }
}

fn unique_by_instant<'a>(
    rows: &'a [BTreeMap<String, Value>],
    icol: &str,
) -> Option<BTreeMap<i64, &'a BTreeMap<String, Value>>> {
    let mut map = BTreeMap::new();
    for row in rows {
        let ts = row.get(icol).and_then(Value::as_i64)?;
        if map.insert(ts, row).is_some() {
            return None;
        }
    }
    Some(map)
}

/// Each row that moved, a clause each: those changed or dropped, then those added.
fn diff_plugin_rows(
    old_rows: &[BTreeMap<String, Value>],
    new_rows: &[BTreeMap<String, Value>],
) -> Vec<String> {
    let mut out = Vec::new();
    if let Some((icol, is_ms)) = detect_instant_col(old_rows, new_rows)
        && let (Some(old_map), Some(new_map)) = (
            unique_by_instant(old_rows, icol),
            unique_by_instant(new_rows, icol),
        )
    {
        for (&ts, old_row) in &old_map {
            let place = format!("at {}", format_instant(ts, is_ms));
            match new_map.get(&ts) {
                Some(new_row) => out.extend(diff_row_maps(old_row, new_row, &place, Some(icol))),
                None => out.push(format!("row {place} was dropped")),
            }
        }
        for &ts in new_map.keys() {
            if !old_map.contains_key(&ts) {
                let place = format!("at {}", format_instant(ts, is_ms));
                out.push(format!("row {place} was added"));
            }
        }
        return out;
    }

    let common = old_rows.len().min(new_rows.len());
    for i in 0..common {
        out.extend(diff_row_maps(
            &old_rows[i],
            &new_rows[i],
            &format!("row {i}"),
            None,
        ));
    }
    for i in common..old_rows.len() {
        out.push(format!("row {i} was dropped"));
    }
    for i in common..new_rows.len() {
        out.push(format!("row {i} was added"));
    }
    out
}

impl Case for PluginCase {
    fn name(&self) -> &str {
        &self.name
    }

    fn by(&self) -> By {
        self.answer.by
    }

    fn diff(&self, new: &Self) -> Vec<String> {
        let mut out = Vec::new();
        let (old, now) = (&self.answer, &new.answer);
        diff_tol(old.tol, now.tol, &mut out);
        if old.tol.is_none() && now.tol.is_none() {
            let after = finest(&now.rows);
            out.extend(finest(&old.rows).into_iter().filter_map(|(name, held)| {
                let clause = diff_finest(held, *after.get(name)?)?;
                Some(format!("{} {clause}", safe_col_label(name)))
            }));
        }
        diff_by(old.by, now.by, &mut out);
        out.extend(cut(diff_plugin_rows(&old.rows, &now.rows)));
        if old.said != now.said {
            out.push("its words changed".into());
        }
        if old.product != now.product {
            out.push("product changed".into());
        }
        if old.symbol != now.symbol {
            out.push("symbol changed".into());
        }
        if old.words != now.words {
            out.push("query words changed".into());
        }
        if (old.from, old.to) != (now.from, now.to) {
            out.push(format!(
                "window was {}, now {}",
                fmt_window(old.from, old.to),
                fmt_window(now.from, now.to)
            ));
        }
        if self.bodies != new.bodies || self.fixtures != new.fixtures {
            out.push("inputs changed".into());
        }
        out
    }
}

/// Each value that moved, a clause each: those changed or dropped, then those added.
fn diff_values(old: &[ExpectedValue], new: &[ExpectedValue]) -> Vec<String> {
    let by_bar = |values: &[ExpectedValue]| -> BTreeMap<i64, Option<Decimal>> {
        values.iter().map(|v| (v.at, v.value)).collect()
    };
    let (old, new) = (by_bar(old), by_bar(new));
    let mut out = Vec::new();
    for (&at, &old_val) in &old {
        let place = format!("at {}", format_instant(at, false));
        match new.get(&at) {
            None => out.push(format!("{place} was dropped")),
            Some(&new_val) if new_val != old_val => out.push(format!(
                "{place} was {}, now {}",
                fmt_opt_decimal(old_val),
                fmt_opt_decimal(new_val)
            )),
            Some(_) => {}
        }
    }
    for &at in new.keys().filter(|at| !old.contains_key(at)) {
        out.push(format!("at {} was added", format_instant(at, false)));
    }
    out
}

impl Case for IndicatorAnswer {
    fn name(&self) -> &str {
        &self.name
    }

    fn by(&self) -> By {
        self.by
    }

    fn diff(&self, new: &Self) -> Vec<String> {
        let mut out = Vec::new();
        diff_tol(self.tol, new.tol, &mut out);
        if self.tol.is_none() && new.tol.is_none() {
            out.extend(diff_finest(
                finest_value(&self.values),
                finest_value(&new.values),
            ));
        }
        diff_by(self.by, new.by, &mut out);
        out.extend(cut(diff_values(&self.values, &new.values)));
        if self.said != new.said {
            out.push("its words changed".into());
        }
        if self.params != new.params {
            out.push("parameters changed".into());
        }
        if self.symbol != new.symbol {
            out.push("symbol changed".into());
        }
        if self.timeframe != new.timeframe {
            out.push("timeframe changed".into());
        }
        if self.plot != new.plot {
            out.push("plot changed".into());
        }
        if self.bars != new.bars {
            out.push("inputs changed".into());
        }
        out
    }
}

fn read_bodies_tree(
    dir: &Path,
    prefix: &str,
    out: &mut BTreeMap<String, String>,
) -> Result<(), String> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        let rel = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let kind = entry
            .file_type()
            .map_err(|e| format!("{}: {e}", entry.path().display()))?;
        if kind.is_dir() {
            read_bodies_tree(&entry.path(), &rel, out)?;
        } else if kind.is_file() {
            let text =
                std::fs::read_to_string(entry.path()).map_err(|e| format!("bodies/{rel}: {e}"))?;
            out.insert(rel, text);
        } else {
            return Err(format!("bodies/{rel}: not a regular file"));
        }
    }
    Ok(())
}

fn load_one_case(case_dir: &Path, name: &str) -> Result<PluginCase, String> {
    let mut entries: Vec<_> = std::fs::read_dir(case_dir)
        .map_err(|e| format!("expected/{name}: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("expected/{name}: {e}"))?;
    entries.sort_by_key(std::fs::DirEntry::file_name);

    let mut has_answer = false;
    let mut bodies = BTreeMap::new();
    let mut fixtures = BTreeMap::new();

    for entry in entries {
        let entry_name = entry.file_name().to_string_lossy().into_owned();
        let kind = entry
            .file_type()
            .map_err(|e| format!("expected/{name}/{entry_name}: {e}"))?;
        match entry_name.as_str() {
            "answer.json" => {
                if !kind.is_file() {
                    return Err(format!("expected/{name}/answer.json: not a file"));
                }
                has_answer = true;
            }
            "bodies" => {
                if !kind.is_dir() {
                    return Err(format!("expected/{name}/bodies: not a directory"));
                }
                read_bodies_tree(&entry.path(), "", &mut bodies)
                    .map_err(|why| format!("{name}: {why}"))?;
            }
            "fixtures" => {
                if !kind.is_dir() {
                    return Err(format!("expected/{name}/fixtures: not a directory"));
                }
                let mut fentries: Vec<_> = std::fs::read_dir(entry.path())
                    .map_err(|e| format!("expected/{name}/fixtures: {e}"))?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|e| format!("expected/{name}/fixtures: {e}"))?;
                fentries.sort_by_key(std::fs::DirEntry::file_name);
                for fentry in fentries {
                    let fname = fentry.file_name().to_string_lossy().into_owned();
                    let fkind = fentry
                        .file_type()
                        .map_err(|e| format!("expected/{name}/fixtures/{fname}: {e}"))?;
                    if !fkind.is_file() {
                        return Err(format!("{name}: fixtures/{fname}: must be a .jsonl file"));
                    }
                    let Some(product) = fname.strip_suffix(".jsonl") else {
                        return Err(format!("{name}: fixtures/{fname}: must end in .jsonl"));
                    };
                    if product.is_empty() {
                        return Err(format!("{name}: fixtures/{fname}: missing product name"));
                    }
                    let text = std::fs::read_to_string(fentry.path())
                        .map_err(|e| format!("{name}: fixtures/{fname}: {e}"))?;
                    fixtures.insert(product.to_string(), text);
                }
            }
            other => {
                return Err(format!(
                    "{name}: unexpected entry `{other}` in expected/{name} (allowed: answer.json, bodies/, fixtures/)"
                ));
            }
        }
    }

    if !has_answer {
        return Err(format!("{name}: missing answer.json"));
    }
    let answer_text = std::fs::read_to_string(case_dir.join("answer.json"))
        .map_err(|e| format!("{name}: answer.json: {e}"))?;
    let answer: PluginAnswer =
        serde_json::from_str(&answer_text).map_err(|e| format!("{name}: answer.json: {e}"))?;
    answer
        .validate()
        .map_err(|why| format!("{name}: answer.json: {why}"))?;

    Ok(PluginCase {
        name: name.to_string(),
        answer,
        bodies,
        fixtures,
    })
}

/// Loads all cases under `<dir>/expected/`; returns `Ok(Vec::new())` if `expected/` is absent.
///
/// # Errors
/// Describes any invalid directory layout, case name, count past [`MAX_CASES`], or malformed file.
pub fn load_plugin_dir(dir: &Path) -> Result<Vec<PluginCase>, String> {
    let root = dir.join("expected");
    if !root.exists() {
        return Ok(Vec::new());
    }
    if !root.is_dir() {
        return Err("`expected` must be a directory of cases".into());
    }
    let mut entries: Vec<_> = std::fs::read_dir(&root)
        .map_err(|e| format!("expected: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("expected: {e}"))?;
    entries.sort_by_key(std::fs::DirEntry::file_name);

    let mut cases = Vec::new();
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        let kind = entry
            .file_type()
            .map_err(|e| format!("expected/{name}: {e}"))?;
        if !kind.is_dir() {
            return Err(format!(
                "expected/{name}: expected a case directory, not a file"
            ));
        }
        if !valid_name(&name) {
            return Err(format!(
                "expected/{name}: case name must match [a-z0-9-]{{1,64}}"
            ));
        }
        cases.push(load_one_case(&entry.path(), &name)?);
        if cases.len() > MAX_CASES {
            return Err(format!("at most {MAX_CASES} expected cases; found more"));
        }
    }
    Ok(cases)
}

/// An indicator version's `<N>.expected.json`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IndicatorFile {
    expected: Vec<IndicatorAnswer>,
}

/// The text of the file [`load_indicator_file`] reads `cases` back from.
#[must_use]
pub fn indicator_file(cases: &[IndicatorAnswer]) -> String {
    serde_json::json!({ "expected": cases }).to_string()
}

/// Loads an indicator version's cases from `path`; returns `Ok(Vec::new())` if it is absent.
///
/// # Errors
/// Describes a file that does not read, does not parse or is past a bound of [`validate_indicator`].
pub fn load_indicator_file(path: &Path) -> Result<Vec<IndicatorAnswer>, String> {
    let text = match std::fs::read_to_string(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        read => read.map_err(|e| format!("{}: {e}", path.display()))?,
    };
    let IndicatorFile { expected } =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    validate_indicator(&expected).map_err(|why| format!("{}: {why}", path.display()))?;
    Ok(expected)
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use taji_plugin::{ColumnDecl, ColumnType, ProductDecl};

    use super::*;

    fn decl(cols: &[(&str, ColumnType, bool)]) -> ProductDecl {
        ProductDecl {
            name: "interest".into(),
            description: "Synthetic short interest.".into(),
            shape: None,
            store: false,
            piece_s: None,
            reach_s: None,
            model: None,
            words: Vec::new(),
            columns: cols
                .iter()
                .map(|&(name, r#type, nullable)| ColumnDecl {
                    name: name.into(),
                    r#type,
                    nullable,
                    unit: None,
                    estimated: false,
                    doc: None,
                    fold: None,
                })
                .collect(),
            needs: Vec::new(),
            figures: None,
        }
    }

    fn plugin_answer(rows: Value, tol: Option<&str>) -> PluginAnswer {
        serde_json::from_value(json!({
            "product": "interest",
            "symbol": "equity:TOY",
            "words": {},
            "from": 1_768_435_200,
            "to": 1_769_904_000,
            "by": "trader",
            "said": "1,500 short on 30 January",
            "tol": tol,
            "rows": rows,
        }))
        .expect("plugin answer")
    }

    /// Bars closing at 10, 12 and 14, held to their two-bar means on the plot `v`.
    fn two_bar_mean() -> IndicatorAnswer {
        let mut case = crate::customs::tests::two_bar_mean();
        case["plot"] = json!("v");
        serde_json::from_value(case).expect("a case")
    }

    #[test]
    fn an_answer_is_held_in_one_row_to_its_finest_digit_or_its_tol() {
        let d = decl(&[
            ("ts_utc", ColumnType::Int, false),
            ("score", ColumnType::Float, false),
            ("px", ColumnType::Decimal, false),
            ("count", ColumnType::Int, false),
            ("a", ColumnType::Int, false),
            ("b", ColumnType::Int, false),
            ("extra", ColumnType::String, false),
        ]);
        let whole = json!([{"ts_utc": 1_769_731_200, "score": 1, "count": 1500}]);
        // The finest digit of the two is 0.01, half of it 0.005.
        let fine = json!([
            {"ts_utc": 1_769_644_800, "score": "31.4"},
            {"ts_utc": 1_769_731_200, "score": "31.42"}
        ]);
        let both = json!([{"ts_utc": 1_769_731_200, "a": 1, "b": 2}]);
        for (case, rows, tol, got, differs) in [
            (
                "a whole number",
                &whole,
                None,
                json!([{"ts_utc": 1_769_731_200, "score": 1.0, "count": 1500}]),
                None,
            ),
            (
                "1 never accepts 1.4",
                &whole,
                None,
                json!([{"ts_utc": 1_769_731_200, "score": 1.4, "count": 1500}]),
                Some("`score` at 2026-01-30 expected 1, got 1.4"),
            ),
            (
                "half a unit of the finest digit",
                &fine,
                None,
                json!([
                    {"ts_utc": 1_769_644_800, "score": 31.404},
                    {"ts_utc": 1_769_731_200, "score": 31.425}
                ]),
                None,
            ),
            (
                "0.006 off at two digits",
                &fine,
                None,
                json!([
                    {"ts_utc": 1_769_644_800, "score": 31.406},
                    {"ts_utc": 1_769_731_200, "score": 31.42}
                ]),
                Some("`score` at 2026-01-29 expected 31.4, got 31.406"),
            ),
            (
                "a tol over the finest digit",
                &json!([{"ts_utc": 1_769_731_200, "score": "31.42"}]),
                Some("0.5"),
                json!([{"ts_utc": 1_769_731_200, "score": 31.9}]),
                None,
            ),
            (
                "2 past a tol of 1, less than a float's own steps there",
                &json!([{"ts_utc": 1_769_731_200, "count": "4500000000000000"}]),
                Some("1"),
                json!([{"ts_utc": 1_769_731_200, "count": 4_500_000_000_000_002_i64}]),
                Some("`count` at 2026-01-30 expected 4500000000000000, got 4500000000000002"),
            ),
            (
                "two rows of the instant, each right in one column",
                &both,
                None,
                json!([
                    {"ts_utc": 1_769_731_200, "a": 1, "b": 99, "extra": "x"},
                    {"ts_utc": 1_769_731_200, "a": 99, "b": 2, "extra": "y"}
                ]),
                Some("`b` at 2026-01-30 expected 2, got 99"),
            ),
            (
                "one right in both, beside other rows and an unnamed column",
                &both,
                None,
                json!([
                    {"ts_utc": 1_769_644_800, "a": 0, "b": 0, "extra": "other"},
                    {"ts_utc": 1_769_731_200, "a": 1, "b": 99, "extra": "wrong"},
                    {"ts_utc": 1_769_731_200, "a": 1, "b": 2, "extra": "ignored"}
                ]),
                None,
            ),
        ] {
            let answer = plugin_answer(rows.clone(), tol);
            let held = compare_plugin(case, &answer, &d, got.as_array().unwrap());
            let said = "(the trader said so: 1,500 short on 30 January)";
            let differs = differs.map(|differs| format!("{case}: {differs} {said}"));
            assert_eq!(held.err(), differs, "{case}");
        }

        // One figure, in a plugin's row and on an indicator's bar. A share of 0 is nothing:
        // float rounding passes with no `tol`, and no more than that.
        let base = two_bar_mean();
        let dust = std::hint::black_box(0.1_f64) + 0.2 - 0.3;
        for (tol, expected, got, agrees) in [
            (None, "1", 1.0, true),
            (None, "1", 1.4, false),
            (None, "0", dust, true),
            (None, "0", 1e-6, false),
            (Some("0"), "0", dust, false),
            (None, "1.50", 1.504, true),
            (None, "1.50", 1.54, false),
            // Exactly `tol` off, whatever a float makes of either.
            (Some("0.01"), "1.50", 1.51, true),
            (Some("0.1"), "100.10", 100.2, true),
            (Some("0.01"), "1.50", 1.5101, false),
        ] {
            let case = format!("{expected} within {tol:?}, got {got}");
            for column in ["score", "px"] {
                let answer =
                    plugin_answer(json!([{"ts_utc": 1_769_731_200, column: expected}]), tol);
                let row = json!({"ts_utc": 1_769_731_200, column: got});
                let held = compare_plugin("figure", &answer, &d, &[row]);
                assert_eq!(held.is_ok(), agrees, "{column} {case}: {held:?}");
            }
            let mut answer = base.clone();
            answer.tol = tol.and_then(parse_decimal);
            answer.values = vec![ExpectedValue {
                at: 1_767_623_400,
                value: parse_decimal(expected),
            }];
            let held = compare_indicator(&answer, &[1_767_623_400], &[got], false);
            assert_eq!(held.is_ok(), agrees, "{case}: {held:?}");
        }

        // An instant is matched whole whatever the `tol`, by the name of its two that a row gives.
        let stamped = decl(&[
            ("ts_ms", ColumnType::Int, false),
            ("ts_utc", ColumnType::Int, false),
            ("cap", ColumnType::Decimal, false),
        ]);
        let cap = "4500000000000";
        let year_before =
            json!({"ts_ms": 1_738_195_200_000_i64, "ts_utc": 1_738_195_200, "cap": cap});
        for instant in [
            json!({"ts_utc": 1_769_731_200, "cap": cap}),
            json!({"ts_ms": 1_769_731_200_000_i64, "cap": cap}),
        ] {
            let answer = plugin_answer(json!([instant]), Some("1000000000000"));
            let held = compare_plugin("cap", &answer, &stamped, std::slice::from_ref(&year_before));
            assert_eq!(
                held.err().as_deref(),
                Some(
                    "cap: `cap` at 2026-01-30 expected 4500000000000, got no row (the trader said so: 1,500 short on 30 January)"
                ),
                "{instant}"
            );
        }

        // An expected null is na, and no figure.
        let opens = [1_767_623_400, 1_767_624_300, 1_767_625_200];
        for (got, differs) in [
            ([f64::NAN, 11.0, 13.0], None),
            (
                [0.0, 11.0, 13.5],
                Some(
                    "two-bar-mean: at 2026-01-05T14:30:00Z expected null, got 0; at 2026-01-05T15:00:00Z expected 13, got 13.5 (worked by hand: (10+12)/2, (12+14)/2)",
                ),
            ),
        ] {
            let held = compare_indicator(&base, &opens, &got, false);
            assert_eq!(held.err().as_deref(), differs, "{got:?}");
        }
    }

    #[test]
    fn moved_tells_each_change_the_traders_first_and_quotes_no_agent_text() {
        let case = |name: &str, rows: Value, tol: Option<&str>, body: &str| PluginCase {
            name: name.into(),
            answer: plugin_answer(rows, tol),
            bodies: BTreeMap::from([("short_interest.csv".into(), body.into())]),
            fixtures: BTreeMap::new(),
        };
        let row = |v: Value| json!([{"ts_utc": 1_769_731_200, "short_interest": v}]);
        // Every string of its own is the agent's, down to its file's name.
        let prose = |when: &str| {
            let note = json!([{"ts_utc": 1_769_731_200, "note": format!("SECRET_{when}_VAL")}]);
            let mut prose = case("prose-check", note, None, "");
            prose.answer.said = format!("SECRET_SAID_{when}");
            prose.answer.words = BTreeMap::from([("mode".into(), format!("SECRET_WORD_{when}"))]);
            prose.bodies =
                BTreeMap::from([("SECRET_FILE.csv".into(), format!("SECRET_BODY_{when}"))]);
            prose
        };
        let was = "a,b\n1,2\n";
        let mut before: Vec<PluginCase> = [
            "added-row",
            "dropped",
            "input",
            "respelt",
            "said",
            "tol",
            "value",
        ]
        .map(|name| case(name, row(json!(100)), None, was))
        .into();
        before.push(case("tolerated", row(json!(100)), Some("5"), was));
        before.push(prose("OLD"));
        let mut said = case("said", row(json!(100)), None, was);
        said.answer.said = "another sentence".into();
        let added = json!([
            {"ts_utc": 1_769_731_200, "short_interest": 100},
            {"ts_utc": 1_769_817_600, "short_interest": "0.5"}
        ]);
        let after = [
            case("value", row(json!(3000)), None, was),
            case("input", row(json!(100)), None, "a,b\n1,9\n"),
            case("tol", row(json!("100.0")), Some("0.5"), was),
            case("added-row", added, None, was),
            case("respelt", row(json!("100.00")), None, was),
            case("tolerated", row(json!("100.00")), Some("5"), was),
            said,
            prose("NEW"),
            // An added case is not told.
            case("added", row(json!(50)), None, was),
        ];
        let told = moved(&before, &after);
        assert_eq!(
            told,
            [
                "added-row (the trader said so): `short_interest` held to 0.05, was exact; row at 2026-01-31 was added",
                "dropped (the trader said so): case was dropped",
                "input (the trader said so): inputs changed",
                "prose-check (the trader said so): `note` at 2026-01-30 changed; its words changed; query words changed; inputs changed",
                "respelt (the trader said so): `short_interest` held to 0.005, was exact; `short_interest` at 2026-01-30 was 100, now 100.00",
                "said (the trader said so): its words changed",
                "tol (the trader said so): tolerance set to 0.5; `short_interest` at 2026-01-30 was 100, now 100.0",
                "tolerated (the trader said so): `short_interest` at 2026-01-30 was 100, now 100.00",
                "value (the trader said so): `short_interest` at 2026-01-30 was 100, now 3000",
            ]
        );

        let base = two_bar_mean();
        let mut respelt = base.clone();
        respelt.values[1].value = parse_decimal("11.0");
        let mut changed = base.clone();
        changed.by = By::Last;
        changed.params.insert("length".into(), json!(3));
        changed.values[1].value = Some(Decimal::from(12));
        changed.said = "AGENT_PROSE_MUST_NOT_APPEAR".into();
        for (was, now, clauses) in [
            (&base, &respelt, "held to 0.05, was exact"),
            (&respelt, &base, "held exact, was to 0.05"),
            (
                &base,
                &changed,
                "basis is now only what the last version answered; at 2026-01-05T14:45:00Z was 11, now 12; its words changed; parameters changed",
            ),
        ] {
            let told = format!("two-bar-mean (worked by hand): {clauses}");
            assert_eq!(
                moved(std::slice::from_ref(was), std::slice::from_ref(now)),
                [told]
            );
        }

        // Every case is told, the trader's first, and ten rows of each.
        let case = |name: String, by: &str, tol: Option<&str>, days: i64, value: i64| {
            let values: Vec<Value> = (0..days)
                .map(|day| json!({"at": day * 86_400, "value": value}))
                .collect();
            serde_json::from_value::<IndicatorAnswer>(json!({
                "name": name, "symbol": "equity:TOY", "timeframe": "15m",
                "bars": [[1_767_623_400, 10, 10, 10, 10, 100]],
                "by": by, "said": "11 at 9:30", "tol": tol, "values": values,
            }))
            .unwrap()
        };
        let cases = |value: i64, tol: Option<&str>, days: i64| -> Vec<IndicatorAnswer> {
            (0..12)
                .map(|i| case(format!("a{i:02}"), "last", None, 1, value))
                .chain([
                    case("y-hand".into(), "hand", None, 11, value),
                    case("z-trader".into(), "trader", tol, days, 1),
                ])
                .collect()
        };
        let told = moved(&cases(1, None, 1), &cases(2, Some("1000"), 23));
        assert_eq!(told.len(), 14, "{told:?}");
        for (at, begins, ends) in [
            (
                0,
                "z-trader (the trader said so): tolerance set to 1000; at 1970-01-02 was added; ",
                "; at 1970-01-11 was added; and 12 more rows",
            ),
            (
                1,
                "y-hand (worked by hand): ",
                "; at 1970-01-10 was 1, now 2; and 1 more row",
            ),
        ] {
            let told = &told[at];
            assert!(told.starts_with(begins) && told.ends_with(ends), "{told}");
        }
        assert_eq!(
            told[13],
            "a11 (only what the last version answered): at 1970-01-01 was 1, now 2"
        );
    }

    /// Refused in a write and, naming it, in a version's file, as is a file that
    /// does not parse.
    #[test]
    fn a_case_nothing_can_be_held_to_is_refused_saying_why() {
        let unknown = json!({
            "product": "interest",
            "by": "trader",
            "said": "ok",
            "extra_field": 1,
            "rows": [{"ts_utc": 1_769_731_200}]
        });
        let why = serde_json::from_value::<PluginAnswer>(unknown).unwrap_err();
        assert!(
            (why.to_string()).starts_with("unknown field `extra_field`"),
            "{why}"
        );
        for (name, valid) in [
            ("", false),
            ("Bad_Name", false),
            (&"a".repeat(65), false),
            ("two-prints-2", true),
        ] {
            assert_eq!(valid_name(name), valid, "{name:?}");
        }
        for (said, why) in [
            ("", Some("`said` must be 1 to 200 characters")),
            (
                "line1\nline2",
                Some("`said` must be one line with no control characters"),
            ),
            (
                &"x".repeat(201),
                Some("`said` is 201 characters, at most 200"),
            ),
            ("1,500 short on 30 January", None),
        ] {
            assert_eq!(valid_said(said).err().as_deref(), why, "{said:?}");
        }

        // A row of no instant is held against every row answered, so another day's would pass for it.
        let timed = decl(&[
            ("ts_utc", ColumnType::Int, true),
            ("v", ColumnType::Int, false),
        ]);
        let untimed = decl(&[("v", ColumnType::Int, false)]);
        for (decl, rows, why) in [
            (&timed, json!([{"ts_utc": 86_400, "v": 1}]), None),
            (
                &timed,
                json!([{"v": 1}]),
                Some("row 0 names no `ts_utc`: say the instant it is of, or any row's would pass"),
            ),
            (
                &timed,
                json!([{"ts_utc": 86_400, "v": 1}, {"ts_utc": null, "v": 1}]),
                Some("row 1 names no `ts_utc`: say the instant it is of, or any row's would pass"),
            ),
            (
                &timed,
                json!([{"ts_utc": "86400", "v": 1}]),
                Some("row 0: `ts_utc` is an instant: write it as an integer, not \"86400\""),
            ),
            (&untimed, json!([{"v": 1}]), None),
        ] {
            let held = validate_plugin_against(&plugin_answer(rows.clone(), None), decl);
            assert_eq!(held.err().as_deref(), why, "{rows}");
        }

        // JSON drops a fraction's last 0, and with it how closely the answer is held.
        let drops = "is a JSON number: write a figure with a fraction as text (\"1.50\"), so its last digit is kept";
        for (figure, why) in [
            (json!("1.50"), None),
            (json!(2), None),
            (json!(1.50), Some(format!("1.5 {drops}"))),
            (json!(2.0), Some(format!("2.0 {drops}"))),
        ] {
            for v in [figure.clone(), json!([1, figure])] {
                let answer = plugin_answer(json!([{"ts_utc": 86_400, "v": v}]), None);
                let why = why.as_ref().map(|why| format!("row 0: `v`: {why}"));
                assert_eq!(answer.validate().err(), why, "{v}");
            }
            let value = json!({"at": 0, "value": figure});
            let read = serde_json::from_value::<ExpectedValue>(value);
            assert_eq!(read.err().map(|why| why.to_string()), why, "{figure}");
        }

        let case = |name: &str, times: &[i64]| -> IndicatorAnswer {
            let bars: Vec<Value> = times.iter().map(|t| json!([t, 1, 1, 1, 1, 1])).collect();
            serde_json::from_value(json!({
                "name": name, "symbol": "equity:TOY", "timeframe": "15m", "bars": bars,
                "by": "hand", "said": "one", "values": [{"at": times[0], "value": 1}]
            }))
            .unwrap()
        };
        let named = |n: usize| -> Vec<_> { (0..n).map(|i| case(&format!("c{i}"), &[0])).collect() };
        let long: Vec<i64> = (0..8_000).map(|i| 1_767_623_400 + i * 900).collect();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("1.expected.json");
        for (cases, why) in [
            (vec![two_bar_mean()], None),
            (named(MAX_CASES), None),
            (
                named(MAX_CASES + 1),
                Some("at most 16 expected cases; found 17"),
            ),
            (
                vec![case("a", &[0]), case("a", &[0])],
                Some("two cases are named a"),
            ),
            (vec![case("a", &long)], Some("`expected` is past 256 KiB")),
            (
                vec![case("ms", &[1_767_623_400_000])],
                Some("ms: a bar's time is UTC seconds"),
            ),
        ] {
            assert_eq!(validate_indicator(&cases).err().as_deref(), why);
            std::fs::write(&file, indicator_file(&cases)).unwrap();
            let held = match why {
                None => Ok(cases),
                Some(why) => Err(format!("{}: {why}", file.display())),
            };
            assert!(crate::desks_dir::expected(dir.path(), 1) == held, "{why:?}");
        }
        std::fs::write(&file, "[]").unwrap();
        let why = crate::desks_dir::expected(dir.path(), 1).unwrap_err();
        assert!(why.starts_with(&format!("{}: ", file.display())), "{why}");
        assert_eq!(crate::desks_dir::expected(dir.path(), 2), Ok(Vec::new()));
    }
}
