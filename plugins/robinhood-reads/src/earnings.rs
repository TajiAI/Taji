//! `get_earnings_results`' and `get_earnings_calendar`'s one row shape, one decoder.

//! Keys measured 2026-09-21 off a connected client, values read off the tool's
//! `outputSchema`.

use jiff::civil::Date;
use rust_decimal::Decimal;
use serde_json::Value;

use crate::frame::{McpError, data_of, rows_of, text};

/// When the company reports. `null` on the row per the tool's `outputSchema`; not
/// seen null in the measured answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EarningsReport {
    pub date: Date,
    /// `"am"`, `"pm"`, or absent when the vendor has no session for the date.
    pub timing: Option<String>,
    /// False means the date is tentative.
    pub verified: bool,
}

/// One company-quarter. `eps_actual` is `None` exactly when the quarter has not
/// been reported yet — the trailing 8 include the upcoming one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EarningsRow {
    pub symbol: String,
    pub year: i32,
    pub quarter: u8,
    pub eps_estimate: Option<Decimal>,
    pub eps_actual: Option<Decimal>,
    pub report: Option<EarningsReport>,
}

/// The rows the venue answered, and the symbols it could not resolve (present
/// only on a miss).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EarningsAnswer {
    pub rows: Vec<EarningsRow>,
    pub not_found: Vec<String>,
}

/// One tool result -> its rows. Fails CLOSED: an absent key, an EPS that is not
/// decimal text, or a date the calendar does not admit is a [`McpError::Shape`]
/// naming it, never a default.
pub fn decode_earnings(body: &Value) -> Result<EarningsAnswer, McpError> {
    // One decoder for two tools, so the message names the shape rather than a
    // tool the caller may not have asked for.
    const TOOL: &str = "earnings";
    let data = data_of(TOOL, body)?;
    let rows = rows_of(TOOL, &data, "results")?
        .iter()
        .map(row)
        .collect::<Result<Vec<_>, McpError>>()?;
    let not_found = match data.get("not_found") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(names)) => names
            .iter()
            .map(|name| {
                name.as_str().map(str::to_string).ok_or_else(|| {
                    McpError::Shape(format!("{TOOL}: not_found {name} is not a symbol"))
                })
            })
            .collect::<Result<Vec<_>, McpError>>()?,
        Some(other) => {
            return Err(McpError::Shape(format!(
                "{TOOL}: not_found is not a list: {other}"
            )));
        }
    };
    Ok(EarningsAnswer { rows, not_found })
}

fn row(row: &Value) -> Result<EarningsRow, McpError> {
    const TOOL: &str = "earnings";
    let eps = row
        .get("eps")
        .ok_or_else(|| McpError::Shape(format!("{TOOL}: no eps")))?;
    Ok(EarningsRow {
        symbol: text(TOOL, row, "symbol")?,
        year: whole(row, "year")?,
        quarter: whole(row, "quarter")?,
        eps_estimate: eps_of(eps, "estimate")?,
        eps_actual: eps_of(eps, "actual")?,
        report: report_of(row)?,
    })
}

/// `year` and `quarter`, the only numbers the vendor sends unquoted.
fn whole<T: TryFrom<i64>>(row: &Value, key: &str) -> Result<T, McpError> {
    row.get(key)
        .and_then(Value::as_i64)
        .and_then(|n| T::try_from(n).ok())
        .ok_or_else(|| McpError::Shape(format!("earnings: no {key}")))
}

/// `eps.<key>`: decimal TEXT or null. A NUMBER is refused — accepting one would be
/// this decoder deciding the vendor changed its mind about float precision.
fn eps_of(eps: &Value, key: &str) -> Result<Option<Decimal>, McpError> {
    match eps.get(key) {
        Some(Value::Null) => Ok(None),
        Some(Value::String(raw)) => raw.parse::<Decimal>().map(Some).map_err(|e| {
            McpError::Shape(format!("earnings: eps.{key} {raw:?} is not a Decimal: {e}"))
        }),
        Some(other) => Err(McpError::Shape(format!(
            "earnings: eps.{key} is not decimal text: {other}"
        ))),
        None => Err(McpError::Shape(format!("earnings: no eps.{key}"))),
    }
}

/// `report`: the object, or null per the `outputSchema`. Absent is a refusal.
fn report_of(row: &Value) -> Result<Option<EarningsReport>, McpError> {
    const TOOL: &str = "earnings";
    match row.get("report") {
        Some(Value::Null) => Ok(None),
        Some(report @ Value::Object(_)) => {
            let raw = report
                .get("date")
                .and_then(Value::as_str)
                .ok_or_else(|| McpError::Shape(format!("{TOOL}: no report.date")))?;
            Ok(Some(EarningsReport {
                date: raw
                    .parse::<Date>()
                    .map_err(|e| McpError::Shape(format!("{TOOL}: report.date {raw:?}: {e}")))?,
                timing: match report.get("timing") {
                    Some(Value::Null) => None,
                    Some(Value::String(t)) => Some(t.clone()),
                    Some(other) => {
                        return Err(McpError::Shape(format!(
                            "{TOOL}: report.timing is not a session: {other}"
                        )));
                    }
                    None => return Err(McpError::Shape(format!("{TOOL}: no report.timing"))),
                },
                verified: report
                    .get("verified")
                    .and_then(Value::as_bool)
                    .ok_or_else(|| McpError::Shape(format!("{TOOL}: no report.verified")))?,
            }))
        }
        Some(other) => Err(McpError::Shape(format!(
            "{TOOL}: report is not an object: {other}"
        ))),
        None => Err(McpError::Shape(format!("{TOOL}: no report"))),
    }
}
