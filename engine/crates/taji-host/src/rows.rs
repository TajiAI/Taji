//! Decode an Arrow IPC stream into JSON rows for `get` with `rows: true`, and map each hub
//! product's rows to when Taji had them ([`STAMPS`], [`inputs`]).

use std::collections::BTreeMap;

use arrow::array::{Array, AsArray, Int64Array, TimestampMicrosecondArray};
use arrow::datatypes::{
    DataType, Date32Type, Decimal128Type, Float32Type, Float64Type, Int8Type, Int16Type, Int32Type,
    Int64Type, TimeUnit, TimestampMicrosecondType, TimestampMillisecondType,
    TimestampNanosecondType, TimestampSecondType, UInt8Type, UInt16Type, UInt32Type, UInt64Type,
};
use arrow::ipc::reader::StreamReader;
use arrow::record_batch::RecordBatch;
use serde_json::{Map, Number, Value};

/// An Arrow IPC stream as JSON: [`decode`]'s answer.
pub struct Decoded {
    pub rows: Vec<Value>,
    /// The schema metadata's `spot`, a decimal string.
    pub spot: Option<String>,
    /// The schema metadata's depth `scope` object.
    pub scope: Option<Value>,
}

/// Decode an Arrow IPC stream into JSON row objects and what its schema metadata states.
pub fn decode(bytes: &[u8]) -> Result<Decoded, String> {
    let reader = StreamReader::try_new(bytes, None)
        .map_err(|e| format!("the read answered invalid Arrow IPC: {e}"))?;
    let metadata = reader.schema().metadata().clone();
    let spot = spot_of(metadata.get("spot").map(String::as_str));
    let scope = (metadata.get("scope")).and_then(|raw| serde_json::from_str(raw).ok());
    let mut rows = Vec::new();
    for batch in reader {
        let batch = batch.map_err(|e| format!("the read answered a broken Arrow batch: {e}"))?;
        append_batch(&batch, &mut rows)?;
    }
    Ok(Decoded { rows, spot, scope })
}

/// A `get` query's `at`, `None` for a read at now.
///
/// # Errors
/// An `at` that is not epoch seconds, in words.
pub(crate) fn at(query: &str) -> Result<Option<i64>, String> {
    (query.split('&').filter_map(|pair| pair.split_once('=')))
        .find(|(key, _)| *key == "at")
        .map(|(_, at)| {
            at.parse::<i64>()
                .map_err(|_| format!("a plugin's get takes at as epoch seconds: {at}"))
        })
        .transpose()
}

/// When a `get` answer received at `now` was knowable: at its `at`, the
/// answer's instant (one to come is now, as the kernel cuts it), else at `now`.
pub(crate) fn knowable(at: Option<i64>, now: i64) -> i64 {
    at.map_or(now, |at| at.min(now))
}

/// Whether a product's rows are each their own event or a state a later row replaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Snapshot,
    Events,
}

/// How a product's rows are stamped: [`stamp`]'s answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    /// The column of the instant a row is at.
    pub instant: &'static str,
    /// The column of when Taji had the row.
    pub knowable: &'static str,
    pub kind: Kind,
    /// Whether a plugin can open a `stream` of the product.
    pub streams: bool,
    /// Nanoseconds in one tick of an `Int64` column of either name.
    int_ns: i64,
}

/// Each hub product, its rows' instant column, the column saying when Taji had the row, its
/// kind, then whether it streams, in the order a refusal lists them.
/// `Timestamp(Microsecond, _)` columns are microseconds, hub `Int64` ones nanoseconds.
pub const STAMPS: &[(&str, &str, &str, Kind, bool)] = &[
    ("bars", "start_dt", "knowable", Kind::Events, false),
    ("chains", "snapshot_dt", "snapshot_dt", Kind::Snapshot, true),
    ("depth", "ts_event", "ts_init", Kind::Snapshot, true),
    ("quotes", "ts", "ts_init", Kind::Events, false),
    ("trades", "ts_event", "ts_init", Kind::Events, true),
];

/// Any plugin's `<id>.<name>` product: epoch seconds, as its `history` declares them.
const OWN: Stamp = Stamp {
    instant: "ts_utc",
    knowable: "knowable_utc",
    kind: Kind::Events,
    streams: false,
    int_ns: 1_000_000_000,
};

/// `product`'s row of [`STAMPS`], the default for a plugin's; `None` for any other.
#[must_use]
pub fn stamp(product: &str) -> Option<Stamp> {
    if product.contains('.') {
        return Some(OWN);
    }
    let &(_, instant, knowable, kind, streams) =
        STAMPS.iter().find(|(name, ..)| *name == product)?;
    Some(Stamp {
        instant,
        knowable,
        kind,
        streams,
        int_ns: 1,
    })
}

/// The products a plugin can `stream`.
pub(crate) fn streamed() -> impl Iterator<Item = &'static str> {
    (STAMPS.iter())
        .filter(|&&(.., streams)| streams)
        .map(|&(product, ..)| product)
}

/// One column's cells as nanoseconds, `None` where null.
enum Ticks<'a> {
    Micros(&'a TimestampMicrosecondArray),
    Int(&'a Int64Array, i64),
}

impl<'a> Ticks<'a> {
    /// `None` where `name` is missing or neither `Timestamp(Microsecond, _)` nor `Int64`.
    fn of(batch: &'a RecordBatch, name: &str, int_ns: i64) -> Option<Self> {
        let col = batch.column_by_name(name)?;
        match col.data_type() {
            DataType::Timestamp(TimeUnit::Microsecond, _) => {
                Some(Self::Micros(col.as_primitive::<TimestampMicrosecondType>()))
            }
            DataType::Int64 => Some(Self::Int(col.as_primitive::<Int64Type>(), int_ns)),
            _ => None,
        }
    }

    fn ns(&self, row: usize) -> Option<i128> {
        match self {
            Self::Micros(a) => (!a.is_null(row)).then(|| i128::from(a.value(row)) * 1_000),
            Self::Int(a, ns) => {
                (!a.is_null(row)).then(|| i128::from(a.value(row)) * i128::from(*ns))
            }
        }
    }
}

/// `body`'s rows as `(instant UTC ms, floored; knowable UTC s, rounded up)`, one pair an
/// instant (its newest knowable), ascending. A null instant takes its row's knowable.
/// `None` where `product` has no [`stamp`], the body is not Arrow IPC, either column is
/// missing or of another type, or a knowable cell is null; an empty answer is `Some([])`.
/// Knowable rounds up because the hub's `at=S` admits `knowable_us <= S * 1_000_000`.
pub(crate) fn inputs(product: &str, content_type: &str, body: &[u8]) -> Option<Vec<(i64, i64)>> {
    let stamp = stamp(product)?;
    if content_type.split(';').next()?.trim() != crate::ARROW {
        return None;
    }
    let mut pairs = BTreeMap::new();
    for batch in StreamReader::try_new(body, None).ok()? {
        let batch = batch.ok()?;
        let at = Ticks::of(&batch, stamp.instant, stamp.int_ns)?;
        let known = Ticks::of(&batch, stamp.knowable, stamp.int_ns)?;
        for row in 0..batch.num_rows() {
            let known = known.ns(row)?;
            let at = at.ns(row).unwrap_or(known);
            let second = (known + 999_999_999).div_euclid(1_000_000_000);
            let newest = pairs.entry(at.div_euclid(1_000_000)).or_insert(second);
            *newest = (*newest).max(second);
        }
    }
    pairs
        .into_iter()
        .map(|(ms, s)| Some((i64::try_from(ms).ok()?, i64::try_from(s).ok()?)))
        .collect()
}

fn spot_of(raw: Option<&str>) -> Option<String> {
    let raw = raw?;
    if raw.is_empty() {
        return None;
    }
    if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(raw) {
        return (map.len() == 1)
            .then(|| {
                map.values()
                    .next()
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
            })
            .flatten();
    }
    Some(raw.to_owned())
}

fn append_batch(batch: &RecordBatch, out: &mut Vec<Value>) -> Result<(), String> {
    let schema = batch.schema();
    let fields = schema.fields();
    let cols = batch.columns();
    out.reserve(batch.num_rows());
    for row in 0..batch.num_rows() {
        let mut obj = Map::with_capacity(fields.len());
        for (field, col) in fields.iter().zip(cols) {
            obj.insert(field.name().clone(), cell(col.as_ref(), row)?);
        }
        out.push(Value::Object(obj));
    }
    Ok(())
}

fn cell(array: &dyn Array, row: usize) -> Result<Value, String> {
    if array.is_null(row) {
        return Ok(Value::Null);
    }
    match array.data_type() {
        DataType::Int8 => Ok(array.as_primitive::<Int8Type>().value(row).into()),
        DataType::Int16 => Ok(array.as_primitive::<Int16Type>().value(row).into()),
        DataType::Int32 => Ok(array.as_primitive::<Int32Type>().value(row).into()),
        DataType::Int64 => Ok(array.as_primitive::<Int64Type>().value(row).into()),
        DataType::UInt8 => Ok(array.as_primitive::<UInt8Type>().value(row).into()),
        DataType::UInt16 => Ok(array.as_primitive::<UInt16Type>().value(row).into()),
        DataType::UInt32 => Ok(array.as_primitive::<UInt32Type>().value(row).into()),
        DataType::UInt64 => Ok(array.as_primitive::<UInt64Type>().value(row).into()),
        DataType::Float32 => Ok(Number::from_f64(f64::from(
            array.as_primitive::<Float32Type>().value(row),
        ))
        .map_or(Value::Null, Value::Number)),
        DataType::Float64 => Ok(
            Number::from_f64(array.as_primitive::<Float64Type>().value(row))
                .map_or(Value::Null, Value::Number),
        ),
        DataType::Decimal128(_, scale) => {
            let raw = array.as_primitive::<Decimal128Type>().value(row);
            Ok(Value::String(format_decimal(raw, *scale)))
        }
        DataType::Date32 => {
            let days = array.as_primitive::<Date32Type>().value(row);
            Ok(Value::String(format_date32(days)?))
        }
        DataType::Timestamp(unit, _) => {
            let us = match unit {
                TimeUnit::Second => {
                    array.as_primitive::<TimestampSecondType>().value(row) * 1_000_000
                }
                TimeUnit::Millisecond => {
                    array.as_primitive::<TimestampMillisecondType>().value(row) * 1_000
                }
                TimeUnit::Microsecond => {
                    array.as_primitive::<TimestampMicrosecondType>().value(row)
                }
                TimeUnit::Nanosecond => array
                    .as_primitive::<TimestampNanosecondType>()
                    .value(row)
                    .div_euclid(1_000),
            };
            Ok(us.into())
        }
        DataType::Utf8 => Ok(Value::String(
            array.as_string::<i32>().value(row).to_owned(),
        )),
        DataType::LargeUtf8 => Ok(Value::String(
            array.as_string::<i64>().value(row).to_owned(),
        )),
        DataType::Boolean => Ok(Value::Bool(array.as_boolean().value(row))),
        DataType::List(_) => {
            let values = array.as_list::<i32>().value(row);
            let mut items = Vec::with_capacity(values.len());
            for i in 0..values.len() {
                items.push(cell(values.as_ref(), i)?);
            }
            Ok(Value::Array(items))
        }
        DataType::LargeList(_) => {
            let values = array.as_list::<i64>().value(row);
            let mut items = Vec::with_capacity(values.len());
            for i in 0..values.len() {
                items.push(cell(values.as_ref(), i)?);
            }
            Ok(Value::Array(items))
        }
        DataType::FixedSizeList(_, _) => {
            let values = array.as_fixed_size_list().value(row);
            let mut items = Vec::with_capacity(values.len());
            for i in 0..values.len() {
                items.push(cell(values.as_ref(), i)?);
            }
            Ok(Value::Array(items))
        }
        DataType::Struct(fields) => {
            let s = array.as_struct();
            let mut obj = Map::with_capacity(fields.len());
            for (field, col) in fields.iter().zip(s.columns()) {
                obj.insert(field.name().clone(), cell(col.as_ref(), row)?);
            }
            Ok(Value::Object(obj))
        }
        other => Err(format!("unsupported Arrow column type: {other}")),
    }
}

/// Format an Arrow `Decimal128` raw value at `scale` with no exponent and
/// trailing fractional zeros trimmed.
fn format_decimal(raw: i128, scale: i8) -> String {
    if raw == 0 {
        return "0".into();
    }
    if scale == 0 {
        return raw.to_string();
    }
    if scale < 0 {
        return format!("{raw}{}", "0".repeat(usize::from(scale.unsigned_abs())));
    }
    let neg = raw < 0;
    let s = raw.unsigned_abs().to_string();
    let scale = usize::from(scale.unsigned_abs());
    let sign = if neg { "-" } else { "" };
    if s.len() <= scale {
        let padded = format!("{}{s}", "0".repeat(scale - s.len()));
        let frac = padded.trim_end_matches('0');
        format!("{sign}0.{frac}")
    } else {
        let (int_part, frac_part) = s.split_at(s.len() - scale);
        let frac = frac_part.trim_end_matches('0');
        if frac.is_empty() {
            format!("{sign}{int_part}")
        } else {
            format!("{sign}{int_part}.{frac}")
        }
    }
}

fn format_date32(days: i32) -> Result<String, String> {
    let ts = jiff::Timestamp::from_second(i64::from(days) * 86_400)
        .map_err(|e| format!("Date32 out of range ({days}): {e}"))?;
    Ok(jiff::tz::TimeZone::UTC.to_datetime(ts).date().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimal_formatting_trims_trailing_zeros_without_exponent() {
        assert_eq!(format_decimal(0, 10), "0");
        assert_eq!(format_decimal(0, 0), "0");
        assert_eq!(format_decimal(500_0000000000, 10), "500");
        assert_eq!(format_decimal(501_2500000000, 10), "501.25");
        assert_eq!(format_decimal(-501_2500000000, 10), "-501.25");
        assert_eq!(format_decimal(50_000_000, 10), "0.005");
        assert_eq!(format_decimal(-50_000_000, 10), "-0.005");
        assert_eq!(format_decimal(1, 10), "0.0000000001");
        assert_eq!(format_decimal(12, -2), "1200");
        assert_eq!(format_decimal(42, 0), "42");
    }

    #[test]
    fn date32_formats_iso_dates() {
        assert_eq!(format_date32(0).unwrap(), "1970-01-01");
        assert_eq!(format_date32(20_742).unwrap(), "2026-10-16");
        assert_eq!(format_date32(-1).unwrap(), "1969-12-31");
    }

    #[test]
    fn an_at_read_is_knowable_at_its_at_never_the_clock() {
        assert_eq!(at("symbols=index:$SPX"), Ok(None));
        assert_eq!(
            at("symbols=index:$SPX&at=1764500000"),
            Ok(Some(1_764_500_000))
        );
        assert_eq!(
            at("at=2026-11-30"),
            Err("a plugin's get takes at as epoch seconds: 2026-11-30".into())
        );
        assert_eq!(knowable(Some(1_764_500_000), 1_764_600_000), 1_764_500_000);
        assert_eq!(knowable(Some(1_764_700_000), 1_764_600_000), 1_764_600_000);
        assert_eq!(knowable(None, 1_764_600_000), 1_764_600_000);
    }

    use arrow::array::{ArrayRef, Int64Array, StringArray, TimestampMicrosecondArray};
    use arrow::datatypes::{Field, Schema};
    use arrow::ipc::writer::StreamWriter;
    use std::sync::Arc;

    const MS: i64 = 1_700_000_000_500;
    const IPC: &str = "application/vnd.apache.arrow.stream";

    fn utc(values: Vec<Option<i64>>) -> (DataType, ArrayRef) {
        let ty = DataType::Timestamp(TimeUnit::Microsecond, Some("UTC".into()));
        let array = TimestampMicrosecondArray::from(values).with_timezone("UTC");
        (ty, Arc::new(array))
    }

    fn int(values: Vec<Option<i64>>) -> (DataType, ArrayRef) {
        (DataType::Int64, Arc::new(Int64Array::from(values)))
    }

    /// An Arrow IPC stream of `columns` in one batch.
    fn ipc(columns: Vec<(&str, (DataType, ArrayRef))>) -> Vec<u8> {
        ipc_with(columns, &[])
    }

    /// [`ipc`] with schema `metadata`.
    fn ipc_with(columns: Vec<(&str, (DataType, ArrayRef))>, metadata: &[(&str, &str)]) -> Vec<u8> {
        let metadata: std::collections::HashMap<_, _> = (metadata.iter())
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        let schema = Arc::new(
            Schema::new(
                columns
                    .iter()
                    .map(|(name, (ty, _))| Field::new(*name, ty.clone(), true))
                    .collect::<Vec<_>>(),
            )
            .with_metadata(metadata),
        );
        let arrays = columns.into_iter().map(|(_, (_, a))| a).collect();
        let batch = RecordBatch::try_new(schema.clone(), arrays).unwrap();
        let mut out = Vec::new();
        let mut writer = StreamWriter::try_new(&mut out, &schema).unwrap();
        writer.write(&batch).unwrap();
        writer.finish().unwrap();
        out
    }

    #[test]
    fn the_table_is_read_by_product_with_a_default_for_a_plugins() {
        let quotes = stamp("quotes").unwrap();
        assert_eq!(
            (quotes.instant, quotes.knowable, quotes.kind),
            ("ts", "ts_init", Kind::Events)
        );
        let chains = stamp("chains").unwrap();
        assert_eq!(
            (chains.instant, chains.knowable, chains.kind),
            ("snapshot_dt", "snapshot_dt", Kind::Snapshot)
        );
        assert_eq!(stamp("bars").unwrap().knowable, "knowable");
        assert_eq!(stamp("trades").unwrap().instant, "ts_event");
        assert_eq!(stamp("depth").unwrap().kind, Kind::Snapshot);
        let own = stamp("taji-gex.levels").unwrap();
        assert_eq!((own.instant, own.knowable), ("ts_utc", "knowable_utc"));
        assert_eq!(stamp("statistics"), None);
        assert!(STAMPS.iter().all(|(product, ..)| !product.contains('.')));
    }

    #[test]
    fn a_snapshot_is_its_instant_floored_to_ms_and_knowable_rounded_up_to_s() {
        let dt = MS * 1_000 + 1;
        let body = ipc(vec![("snapshot_dt", utc(vec![Some(dt), Some(dt)]))]);
        assert_eq!(
            inputs("chains", IPC, &body),
            Some(vec![(MS, 1_700_000_001)])
        );
        let exact = ipc(vec![(
            "snapshot_dt",
            utc(vec![Some(1_700_000_000_000_000)]),
        )]);
        assert_eq!(
            inputs("chains", &format!("{IPC}; charset=x"), &exact),
            Some(vec![(1_700_000_000_000, 1_700_000_000)])
        );
    }

    #[test]
    fn an_instant_keeps_its_newest_knowable_and_pairs_ascend() {
        let body = ipc(vec![
            (
                "ts",
                utc(vec![Some(MS * 1_000 + 7), Some(MS * 1_000 + 8), Some(0)]),
            ),
            (
                "ts_init",
                int(vec![
                    Some(1_700_000_001_000_000_000),
                    Some(1_700_000_002_100_000_000),
                    Some(1_000_000_000),
                ]),
            ),
        ]);
        assert_eq!(
            inputs("quotes", IPC, &body),
            Some(vec![(0, 1), (MS, 1_700_000_003)])
        );
    }

    #[test]
    fn bars_and_depth_map_their_own_columns() {
        let bars = ipc(vec![
            ("start_dt", utc(vec![Some(1_700_000_040_000_000)])),
            ("knowable", utc(vec![Some(1_700_000_100_000_001)])),
        ]);
        assert_eq!(
            inputs("bars", IPC, &bars),
            Some(vec![(1_700_000_040_000, 1_700_000_101)])
        );
        let depth = ipc(vec![
            ("ts_event", int(vec![Some(1_700_000_000_123_456_789)])),
            ("ts_init", int(vec![Some(1_700_000_000_223_456_789)])),
        ]);
        assert_eq!(
            inputs("depth", IPC, &depth),
            Some(vec![(1_700_000_000_123, 1_700_000_001)])
        );
    }

    #[test]
    fn a_null_instant_takes_its_rows_knowable_and_a_null_knowable_is_unmapped() {
        let trades = ipc(vec![
            ("ts_event", int(vec![None, Some(1_700_000_000_000_000_000)])),
            (
                "ts_init",
                int(vec![
                    Some(1_700_000_005_900_000_000),
                    Some(1_700_000_000_000_000_000),
                ]),
            ),
        ]);
        assert_eq!(
            inputs("trades", IPC, &trades),
            Some(vec![
                (1_700_000_000_000, 1_700_000_000),
                (1_700_000_005_900, 1_700_000_006)
            ])
        );
        let no_knowable = ipc(vec![
            ("ts_event", int(vec![Some(1)])),
            ("ts_init", int(vec![None])),
        ]);
        assert_eq!(inputs("trades", IPC, &no_knowable), None);
        let both = ipc(vec![("ts", utc(vec![None])), ("ts_init", int(vec![None]))]);
        assert_eq!(inputs("quotes", IPC, &both), None);
    }

    #[test]
    fn a_plugin_products_rows_are_epoch_seconds() {
        let body = ipc(vec![
            ("ts_utc", int(vec![Some(1_700_000_000), None])),
            (
                "knowable_utc",
                int(vec![Some(1_700_000_002), Some(1_700_000_061)]),
            ),
            ("net", int(vec![Some(1), Some(2)])),
        ]);
        assert_eq!(
            inputs("taji-gex.levels", IPC, &body),
            Some(vec![
                (1_700_000_000_000, 1_700_000_002),
                (1_700_000_061_000, 1_700_000_061)
            ])
        );
    }

    #[test]
    fn an_empty_mapped_answer_has_no_inputs_but_is_mapped() {
        let body = ipc(vec![("snapshot_dt", utc(vec![]))]);
        assert_eq!(inputs("chains", IPC, &body), Some(vec![]));
    }

    #[test]
    fn an_unmappable_answer_is_none() {
        let good = ipc(vec![("snapshot_dt", utc(vec![Some(1_000_000)]))]);
        assert!(inputs("chains", IPC, &good).is_some());
        assert_eq!(inputs("statistics", IPC, &good), None, "off the table");
        assert_eq!(
            inputs("chains", "application/json", &good),
            None,
            "not Arrow"
        );
        assert_eq!(inputs("chains", IPC, b"{}"), None, "not an IPC stream");
        let missing = ipc(vec![("other", utc(vec![Some(1)]))]);
        assert_eq!(inputs("chains", IPC, &missing), None, "missing column");
        let text = ipc(vec![(
            "snapshot_dt",
            (DataType::Utf8, Arc::new(StringArray::from(vec!["x"]))),
        )]);
        assert_eq!(inputs("chains", IPC, &text), None, "a string column");
        let half = ipc(vec![
            ("ts", utc(vec![])),
            (
                "ts_init",
                (
                    DataType::Utf8,
                    Arc::new(StringArray::from(Vec::<&str>::new())),
                ),
            ),
        ]);
        assert_eq!(
            inputs("quotes", IPC, &half),
            None,
            "wrong type on an empty batch"
        );
    }

    #[test]
    fn decode_reads_the_depth_scope_beside_the_spot() {
        let column = || vec![("ts_event", int(vec![Some(1)]))];
        let scoped = ipc_with(column(), &[("scope", r#"{"levels":10,"venues":["XNAS"]}"#)]);
        let decoded = decode(&scoped).unwrap();
        assert_eq!(decoded.spot, None);
        assert_eq!(
            decoded.scope,
            Some(serde_json::json!({ "levels": 10, "venues": ["XNAS"] }))
        );
        assert_eq!(decode(&ipc(column())).unwrap().scope, None, "none stated");
    }

    #[test]
    fn spot_reads_direct_or_single_entry_object() {
        assert_eq!(spot_of(None), None);
        assert_eq!(spot_of(Some("")), None);
        assert_eq!(spot_of(Some("501.25")), Some("501.25".into()));
        assert_eq!(
            spot_of(Some(r#"{"equity:SPY":"501.25"}"#)),
            Some("501.25".into())
        );
        assert_eq!(spot_of(Some("{}")), None);
        assert_eq!(
            spot_of(Some(r#"{"equity:SPY":"501.25","equity:QQQ":"400"}"#)),
            None
        );
    }
}
