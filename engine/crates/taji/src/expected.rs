//! Expected answers kept with a written plugin or indicator: types, validation,
//! value comparison (reusing [`crate::indicators::compare::agree`]), and
//! kernel-written change sentences ([`moved`]) that never quote agent text.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::path::Path;
use std::str::FromStr;

use rust_decimal::Decimal;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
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
/// Most change sentences listed by [`moved`] before `"and N more"`.
pub const MAX_MOVED: usize = 10;
/// Most bytes in an indicator's `expected` JSON payload (256 KiB).
pub const MAX_INDICATOR_BYTES: usize = 256 << 10;

/// Who vouches for an expected answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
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

/// One plugin case's `answer.json`.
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
    /// Expected rows; unnamed rows and columns are not judged.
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
    /// Expected numeric value, or `null` for na.
    pub value: Option<Decimal>,
}

/// One expected-answer case for a written indicator.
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
#[derive(Debug, Clone, PartialEq)]
pub enum Case {
    Plugin(PluginCase),
    Indicator(IndicatorAnswer),
}

impl Case {
    fn name(&self) -> &str {
        match self {
            Self::Plugin(c) => &c.name,
            Self::Indicator(c) => &c.name,
        }
    }

    fn by(&self) -> By {
        match self {
            Self::Plugin(c) => c.answer.by,
            Self::Indicator(c) => c.by,
        }
    }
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

/// Validates every named column and value shape in `answer` against `decl`.
///
/// # Errors
/// Describes the first unknown column, unknown word, or incompatible expected value.
pub fn validate_plugin_against(answer: &PluginAnswer, decl: &ProductDecl) -> Result<(), String> {
    for key in answer.words.keys() {
        if !decl.words.iter().any(|w| w.name == *key) {
            return Err(format!("unknown word `{key}` on product `{}`", decl.name));
        }
    }
    let cols: HashMap<&str, &ColumnDecl> =
        decl.columns.iter().map(|c| (c.name.as_str(), c)).collect();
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
            if !expected_value_fits(col.r#type, value) {
                return Err(format!(
                    "row {i}: column `{col_name}` expected value does not match {}",
                    col.r#type.as_str()
                ));
            }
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

fn column_finest_scales(answer: &PluginAnswer, decl: &ProductDecl) -> HashMap<String, u32> {
    let mut scales = HashMap::new();
    for col in &decl.columns {
        let mut finest = 0u32;
        for row in &answer.rows {
            let Some(val) = row.get(&col.name) else {
                continue;
            };
            match col.r#type {
                ColumnType::Int | ColumnType::Float | ColumnType::Decimal => {
                    if let Some(d) = value_decimal(val) {
                        finest = finest.max(d.scale());
                    }
                }
                ColumnType::ListInt | ColumnType::ListFloat | ColumnType::ListDecimal => {
                    if let Some(arr) = val.as_array() {
                        for item in arr {
                            if let Some(d) = value_decimal(item) {
                                finest = finest.max(d.scale());
                            }
                        }
                    }
                }
                ColumnType::String | ColumnType::Bool | ColumnType::Date => {}
            }
        }
        scales.insert(col.name.clone(), finest);
    }
    scales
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
            if tol.is_none() && finest == 0 {
                e == g
            } else {
                agree(
                    px::to_f64(g),
                    px::to_f64(e),
                    tol.map(px::to_f64),
                    column_slack(finest),
                )
            }
        }
        ColumnType::Float => {
            let Some((e, g)) = value_decimal(exp).zip(got.as_f64()) else {
                return false;
            };
            if !g.is_finite() {
                return false;
            }
            agree(g, px::to_f64(e), tol.map(px::to_f64), column_slack(finest))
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
    let scales = column_finest_scales(answer, decl);
    let instant_col: Option<(&str, bool)> = if decl.columns.iter().any(|c| c.name == "ts_ms") {
        Some(("ts_ms", true))
    } else if decl.columns.iter().any(|c| c.name == "ts_utc") {
        Some(("ts_utc", false))
    } else {
        None
    };

    let mut listed = Vec::new();
    let mut total_diffs = 0usize;
    let mut push_diff = |msg: String| {
        total_diffs += 1;
        if listed.len() < MAX_LISTED_CELLS {
            listed.push(msg);
        }
    };

    for (row_idx, exp_row) in answer.rows.iter().enumerate() {
        let (candidates, place): (Vec<&Value>, String) = match instant_col.and_then(|(icol, ms)| {
            exp_row
                .get(icol)
                .and_then(Value::as_i64)
                .map(|at| (icol, ms, at))
        }) {
            Some((icol, is_ms, at)) => {
                let matching = got_rows
                    .iter()
                    .filter(|r| r.get(icol).and_then(Value::as_i64) == Some(at))
                    .collect();
                (matching, format!("at {}", format_instant(at, is_ms)))
            }
            None => (got_rows.iter().collect(), format!("row {row_idx}")),
        };

        if candidates.is_empty() {
            let first_col = exp_row
                .iter()
                .find(|(k, _)| instant_col.is_none_or(|(icol, _)| k.as_str() != icol));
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
                let finest = scales.get(col).copied().unwrap_or(0);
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
    let finest = answer
        .values
        .iter()
        .filter_map(|v| v.value.as_ref().map(Decimal::scale))
        .max()
        .unwrap_or(0);
    let slack = column_slack(finest);
    let tol = answer.tol.map(px::to_f64);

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
                } else if !agree(actual, px::to_f64(*exp), tol, slack) {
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

/// One kernel-written sentence per changed or dropped case, covering value,
/// `tol`, `by`, params, window and inputs. Added cases are not listed.
/// Never quotes `said` or string values so agent text cannot speak as Taji.
#[must_use]
pub fn moved(before: &[Case], after: &[Case]) -> Vec<String> {
    let before_map: BTreeMap<&str, &Case> = before.iter().map(|c| (c.name(), c)).collect();
    let after_map: BTreeMap<&str, &Case> = after.iter().map(|c| (c.name(), c)).collect();

    let mut sentences = Vec::new();
    for (name, old) in &before_map {
        let shown = if valid_name(name) { *name } else { "a case" };
        let by = old.by().label();
        let Some(new) = after_map.get(name) else {
            sentences.push(format!("{shown} ({by}): case was dropped"));
            continue;
        };
        let clauses = match (old, new) {
            (Case::Plugin(a), Case::Plugin(b)) => diff_plugin_case(a, b),
            (Case::Indicator(a), Case::Indicator(b)) => diff_indicator_case(a, b),
            _ => vec!["case changed".into()],
        };
        if !clauses.is_empty() {
            sentences.push(format!("{shown} ({by}): {}", clauses.join("; ")));
        }
    }

    if sentences.len() > MAX_MOVED {
        let more = sentences.len() - MAX_MOVED;
        sentences.truncate(MAX_MOVED);
        sentences.push(format!("and {more} more"));
    }
    sentences
}

/// [`moved`] over plugin cases.
#[must_use]
pub fn moved_plugin(before: &[PluginCase], after: &[PluginCase]) -> Vec<String> {
    let b: Vec<Case> = before.iter().cloned().map(Case::Plugin).collect();
    let a: Vec<Case> = after.iter().cloned().map(Case::Plugin).collect();
    moved(&b, &a)
}

/// [`moved`] over indicator cases.
#[must_use]
pub fn moved_indicator(before: &[IndicatorAnswer], after: &[IndicatorAnswer]) -> Vec<String> {
    let b: Vec<Case> = before.iter().cloned().map(Case::Indicator).collect();
    let a: Vec<Case> = after.iter().cloned().map(Case::Indicator).collect();
    moved(&b, &a)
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

fn diff_row_maps(
    old_row: &BTreeMap<String, Value>,
    new_row: &BTreeMap<String, Value>,
    place: &str,
    skip_col: Option<&str>,
    out: &mut Vec<String>,
) {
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

fn diff_plugin_rows(
    old_rows: &[BTreeMap<String, Value>],
    new_rows: &[BTreeMap<String, Value>],
    out: &mut Vec<String>,
) {
    if old_rows == new_rows {
        return;
    }
    if let Some((icol, is_ms)) = detect_instant_col(old_rows, new_rows)
        && let (Some(old_map), Some(new_map)) = (
            unique_by_instant(old_rows, icol),
            unique_by_instant(new_rows, icol),
        )
    {
        for (&ts, old_row) in &old_map {
            let place = format!("at {}", format_instant(ts, is_ms));
            match new_map.get(&ts) {
                Some(new_row) => diff_row_maps(old_row, new_row, &place, Some(icol), out),
                None => out.push(format!("row {place} was dropped")),
            }
        }
        for &ts in new_map.keys() {
            if !old_map.contains_key(&ts) {
                let place = format!("at {}", format_instant(ts, is_ms));
                out.push(format!("row {place} was added"));
            }
        }
        return;
    }

    let common = old_rows.len().min(new_rows.len());
    for i in 0..common {
        if old_rows[i] != new_rows[i] {
            diff_row_maps(&old_rows[i], &new_rows[i], &format!("row {i}"), None, out);
        }
    }
    for i in common..old_rows.len() {
        out.push(format!("row {i} was dropped"));
    }
    for i in common..new_rows.len() {
        out.push(format!("row {i} was added"));
    }
}

fn diff_plugin_case(old: &PluginCase, new: &PluginCase) -> Vec<String> {
    let mut out = Vec::new();
    diff_plugin_rows(&old.answer.rows, &new.answer.rows, &mut out);
    diff_tol(old.answer.tol, new.answer.tol, &mut out);
    diff_by(old.answer.by, new.answer.by, &mut out);
    if old.answer.product != new.answer.product {
        out.push("product changed".into());
    }
    if old.answer.symbol != new.answer.symbol {
        out.push("symbol changed".into());
    }
    if old.answer.words != new.answer.words {
        out.push("query words changed".into());
    }
    if (old.answer.from, old.answer.to) != (new.answer.from, new.answer.to) {
        out.push(format!(
            "window was {}, now {}",
            fmt_window(old.answer.from, old.answer.to),
            fmt_window(new.answer.from, new.answer.to)
        ));
    }
    if old.bodies != new.bodies || old.fixtures != new.fixtures {
        out.push("inputs changed".into());
    }
    out
}

fn diff_indicator_case(old: &IndicatorAnswer, new: &IndicatorAnswer) -> Vec<String> {
    let mut out = Vec::new();
    if old.values != new.values {
        let old_map: BTreeMap<i64, Option<Decimal>> =
            old.values.iter().map(|v| (v.at, v.value)).collect();
        let new_map: BTreeMap<i64, Option<Decimal>> =
            new.values.iter().map(|v| (v.at, v.value)).collect();
        for (&at, &old_val) in &old_map {
            let place = format!("at {}", format_instant(at, false));
            match new_map.get(&at) {
                None => out.push(format!("{place} was dropped")),
                Some(&new_val) if new_val != old_val => out.push(format!(
                    "{place} was {}, now {}",
                    fmt_opt_decimal(old_val),
                    fmt_opt_decimal(new_val)
                )),
                Some(_) => {}
            }
        }
        for &at in new_map.keys() {
            if !old_map.contains_key(&at) {
                out.push(format!("at {} was added", format_instant(at, false)));
            }
        }
    }
    diff_tol(old.tol, new.tol, &mut out);
    diff_by(old.by, new.by, &mut out);
    if old.params != new.params {
        out.push("parameters changed".into());
    }
    if old.symbol != new.symbol {
        out.push("symbol changed".into());
    }
    if old.timeframe != new.timeframe {
        out.push("timeframe changed".into());
    }
    if old.plot != new.plot {
        out.push("plot changed".into());
    }
    if old.bars != new.bars {
        out.push("inputs changed".into());
    }
    out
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
    validate_indicator(&expected)?;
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

    #[test]
    fn a_whole_number_is_held_exactly() {
        let d = decl(&[
            ("ts_utc", ColumnType::Int, false),
            ("score", ColumnType::Float, false),
            ("count", ColumnType::Int, false),
        ]);
        let ans = plugin_answer(
            json!([{"ts_utc": 1_769_731_200, "score": 1, "count": 1500}]),
            None,
        );
        assert!(
            compare_plugin(
                "whole",
                &ans,
                &d,
                &[json!({"ts_utc": 1_769_731_200, "score": 1.0, "count": 1500})],
            )
            .is_ok()
        );
        let err = compare_plugin(
            "whole",
            &ans,
            &d,
            &[json!({"ts_utc": 1_769_731_200, "score": 1.4, "count": 1500})],
        )
        .expect_err("1 must never accept 1.4");
        assert!(
            err.contains("`score` at 2026-01-30 expected 1, got 1.4"),
            "{err}"
        );

        let ind: IndicatorAnswer = serde_json::from_value(json!({
            "name": "whole-ind",
            "params": {},
            "symbol": "equity:TOY",
            "timeframe": "15m",
            "bars": [[1_767_623_400, 10, 10, 10, 10, 100]],
            "by": "hand",
            "said": "exact one",
            "values": [{"at": 1_767_623_400, "value": 1}]
        }))
        .unwrap();
        assert!(compare_indicator(&ind, &[1_767_623_400], &[1.0], false).is_ok());
        assert!(compare_indicator(&ind, &[1_767_623_400], &[1.4], false).is_err());
    }

    #[test]
    fn half_a_unit_of_the_finest_digit_agrees() {
        let d = decl(&[
            ("ts_utc", ColumnType::Int, false),
            ("score", ColumnType::Float, false),
        ]);
        // Two rows: 31.4 beside 31.42 -> finest digit is 0.01 -> half unit is 0.005.
        let ans = plugin_answer(
            json!([
                {"ts_utc": 1_769_644_800, "score": 31.4},
                {"ts_utc": 1_769_731_200, "score": 31.42}
            ]),
            None,
        );
        assert!(
            compare_plugin(
                "fine",
                &ans,
                &d,
                &[
                    json!({"ts_utc": 1_769_644_800, "score": 31.404}),
                    json!({"ts_utc": 1_769_731_200, "score": 31.425}),
                ],
            )
            .is_ok()
        );
        let err = compare_plugin(
            "fine",
            &ans,
            &d,
            &[
                json!({"ts_utc": 1_769_644_800, "score": 31.406}),
                json!({"ts_utc": 1_769_731_200, "score": 31.42}),
            ],
        )
        .expect_err("0.006 off should fail at scale 2");
        assert!(err.contains("expected 31.4, got 31.406"), "{err}");

        // Explicit tol overrides finest digit.
        let loose = plugin_answer(
            json!([{"ts_utc": 1_769_731_200, "score": 31.42}]),
            Some("0.5"),
        );
        assert!(
            compare_plugin(
                "loose",
                &loose,
                &d,
                &[json!({"ts_utc": 1_769_731_200, "score": 31.9})],
            )
            .is_ok()
        );
    }

    #[test]
    fn one_candidate_row_must_agree_on_every_named_column() {
        let d = decl(&[
            ("ts_utc", ColumnType::Int, false),
            ("a", ColumnType::Int, false),
            ("b", ColumnType::Int, false),
            ("extra", ColumnType::String, false),
        ]);
        let ans = plugin_answer(json!([{"ts_utc": 1_769_731_200, "a": 1, "b": 2}]), None);
        // Two rows at the same instant: first matches `a`, second matches `b`, neither matches both.
        let split = [
            json!({"ts_utc": 1_769_731_200, "a": 1, "b": 99, "extra": "x"}),
            json!({"ts_utc": 1_769_731_200, "a": 99, "b": 2, "extra": "y"}),
        ];
        assert!(compare_plugin("multi", &ans, &d, &split).is_err());

        // When one candidate agrees on every named column, extra rows and unnamed columns are ignored.
        let matched = [
            json!({"ts_utc": 1_769_644_800, "a": 0, "b": 0, "extra": "other"}),
            json!({"ts_utc": 1_769_731_200, "a": 1, "b": 99, "extra": "wrong"}),
            json!({"ts_utc": 1_769_731_200, "a": 1, "b": 2, "extra": "ignored"}),
        ];
        assert!(compare_plugin("multi", &ans, &d, &matched).is_ok());
    }

    #[test]
    fn moved_tells_a_value_an_input_a_tolerance_and_a_drop() {
        let base_case = |name: &str, val: i64, tol: Option<&str>, body: &str| {
            Case::Plugin(PluginCase {
                name: name.into(),
                answer: plugin_answer(
                    json!([{"ts_utc": 1_769_731_200, "short_interest": val}]),
                    tol,
                ),
                bodies: BTreeMap::from([("short_interest.csv".into(), body.into())]),
                fixtures: BTreeMap::new(),
            })
        };
        let before = vec![
            base_case("two-prints", 1500, None, "a,b\n1,2\n"),
            base_case("input-case", 100, None, "a,b\n1,2\n"),
            base_case("tol-case", 100, None, "a,b\n1,2\n"),
            base_case("dropped-case", 100, None, "a,b\n1,2\n"),
        ];
        let after = vec![
            base_case("two-prints", 3000, None, "a,b\n1,2\n"),
            base_case("input-case", 100, None, "a,b\n1,9\n"),
            base_case("tol-case", 100, Some("0.5"), "a,b\n1,2\n"),
            // added-case must not be listed
            base_case("added-case", 50, None, "a,b\n1,2\n"),
        ];
        let lines = moved(&before, &after);
        assert_eq!(lines.len(), 4, "{lines:?}");
        assert!(
            lines.iter().any(|l| l
                == "two-prints (the trader said so): `short_interest` at 2026-01-30 was 1500, now 3000"),
            "{lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with("input-case (the trader said so):") && l.contains("inputs")),
            "{lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with("tol-case (the trader said so):")
                    && l.contains("tolerance")
                    && l.contains("0.5")),
            "{lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with("dropped-case (the trader said so):")
                    && l.contains("dropped")),
            "{lines:?}"
        );
        assert!(!lines.iter().any(|l| l.contains("added-case")), "{lines:?}");
    }

    #[test]
    fn moved_quotes_no_agent_text() {
        let mut before_ans = plugin_answer(
            json!([{"ts_utc": 1_769_731_200, "note": "SECRET_OLD_VAL"}]),
            None,
        );
        before_ans.said = "SECRET_SAID_BEFORE".into();
        before_ans.words = BTreeMap::from([("mode".into(), "SECRET_WORD_OLD".into())]);
        let mut after_ans = plugin_answer(
            json!([{"ts_utc": 1_769_731_200, "note": "SECRET_NEW_VAL"}]),
            None,
        );
        after_ans.said = "SECRET_SAID_AFTER".into();
        after_ans.words = BTreeMap::from([("mode".into(), "SECRET_WORD_NEW".into())]);

        let before = vec![Case::Plugin(PluginCase {
            name: "prose-check".into(),
            answer: before_ans,
            bodies: BTreeMap::from([("SECRET_FILE.csv".into(), "SECRET_BODY_OLD".into())]),
            fixtures: BTreeMap::new(),
        })];
        let after = vec![Case::Plugin(PluginCase {
            name: "prose-check".into(),
            answer: after_ans,
            bodies: BTreeMap::from([("SECRET_FILE.csv".into(), "SECRET_BODY_NEW".into())]),
            fixtures: BTreeMap::new(),
        })];
        let lines = moved(&before, &after);
        assert_eq!(lines.len(), 1, "{lines:?}");
        for forbidden in [
            "SECRET_OLD_VAL",
            "SECRET_NEW_VAL",
            "SECRET_SAID_BEFORE",
            "SECRET_SAID_AFTER",
            "SECRET_WORD_OLD",
            "SECRET_WORD_NEW",
            "SECRET_FILE",
            "SECRET_BODY_OLD",
            "SECRET_BODY_NEW",
        ] {
            assert!(
                !lines[0].contains(forbidden),
                "quoted agent text {forbidden}: {}",
                lines[0]
            );
        }
    }

    #[test]
    fn moved_caps_at_ten_sentences_and_counts_the_rest() {
        let make = |i: usize, val: i64| {
            Case::Plugin(PluginCase {
                name: format!("case-{i:02}"),
                answer: plugin_answer(
                    json!([{"ts_utc": 1_769_731_200, "short_interest": val}]),
                    None,
                ),
                bodies: BTreeMap::new(),
                fixtures: BTreeMap::new(),
            })
        };
        let before: Vec<Case> = (0..12).map(|i| make(i, 100)).collect();
        let after: Vec<Case> = (0..12).map(|i| make(i, 200)).collect();
        let lines = moved(&before, &after);
        assert_eq!(lines.len(), 11, "{lines:?}");
        assert_eq!(lines[10], "and 2 more");
    }

    #[test]
    fn indicator_cases_compare_null_values_and_report_moved() {
        let base: IndicatorAnswer = serde_json::from_value(json!({
            "name": "two-bar-mean",
            "params": {"length": 2},
            "symbol": "equity:TOY",
            "timeframe": "15m",
            "bars": [
                [1_767_623_400, 10, 10, 10, 10, 100],
                [1_767_624_300, 12, 12, 12, 12, 100],
                [1_767_625_200, 14, 14, 14, 14, 100]
            ],
            "plot": "v",
            "by": "hand",
            "said": "(10+12)/2, (12+14)/2",
            "values": [
                {"at": 1_767_623_400, "value": null},
                {"at": 1_767_624_300, "value": 11},
                {"at": 1_767_625_200, "value": 13}
            ]
        }))
        .unwrap();
        assert!(base.validate().is_ok());
        let opens = [1_767_623_400, 1_767_624_300, 1_767_625_200];
        assert!(compare_indicator(&base, &opens, &[f64::NAN, 11.0, 13.0], false).is_ok());
        let err = compare_indicator(&base, &opens, &[0.0, 11.0, 13.5], false).unwrap_err();
        assert!(err.contains("expected null, got 0"), "{err}");
        assert!(err.contains("expected 13, got 13.5"), "{err}");

        let mut changed = base.clone();
        changed.by = By::Last;
        changed.params.insert("length".into(), json!(3));
        changed.values[1].value = Some(Decimal::from(12));
        changed.said = "AGENT_PROSE_MUST_NOT_APPEAR".into();
        let lines = moved_indicator(&[base], &[changed]);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains("worked by hand"), "{lines:?}");
        assert!(lines[0].contains("was 11, now 12"), "{lines:?}");
        assert!(lines[0].contains("parameters changed"), "{lines:?}");
        assert!(
            lines[0].contains("only what the last version answered"),
            "{lines:?}"
        );
        assert!(
            !lines[0].contains("AGENT_PROSE_MUST_NOT_APPEAR"),
            "{lines:?}"
        );
    }

    #[test]
    fn validation_rejects_unknown_fields_bad_names_and_multiline_said() {
        let unknown = json!({
            "product": "interest",
            "by": "trader",
            "said": "ok",
            "extra_field": 1,
            "rows": [{"ts_utc": 1_769_731_200}]
        });
        assert!(serde_json::from_value::<PluginAnswer>(unknown).is_err());
        assert!(!valid_name(""));
        assert!(!valid_name("Bad_Name"));
        assert!(!valid_name(&"a".repeat(65)));
        assert!(valid_name("two-prints-2"));
        assert!(valid_said("").is_err());
        assert!(valid_said("line1\nline2").is_err());
        assert!(valid_said(&"x".repeat(201)).is_err());
        assert!(valid_said("1,500 short on 30 January").is_ok());
    }

    /// Cases past a bound are refused in a write, and read as none in a
    /// version's file, as is a file that does not parse.
    #[test]
    fn an_indicators_cases_past_a_bound_are_refused_and_read_as_none() {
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
            let held = if why.is_none() { cases } else { Vec::new() };
            assert!(crate::desks_dir::expected(dir.path(), 1) == held, "{why:?}");
        }
        std::fs::write(&file, "[]").unwrap();
        assert!(load_indicator_file(&file).is_err());
        assert_eq!(crate::desks_dir::expected(dir.path(), 1), []);
        assert_eq!(crate::desks_dir::expected(dir.path(), 2), []);
    }
}
