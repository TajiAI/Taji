//! Decode an Arrow IPC stream into JSON rows for `get` with `rows: true` (a
//! `scan`'s batches too), and map each hub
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
use percent_encoding::percent_decode_str;
use serde_json::{Map, Number, Value};
use taji_plugin::vendor::brokerage::Subject;

/// An Arrow IPC stream as JSON: [`decode`]'s answer.
pub struct Decoded {
    pub rows: Vec<Value>,
    /// The schema metadata's `spot`, a decimal string.
    pub spot: Option<String>,
    /// The schema metadata's depth `scope` object.
    pub scope: Option<Value>,
    /// The schema metadata's `cursor`: the page is clamped.
    pub cursor: Option<String>,
    pub tape: Tape,
}

/// Whose rows an answer's are: its schema metadata's `provider`, the one
/// item's, and `sampled`, `"true"` where that provider's tape is a conflated
/// sample of the item's, and `delay_s`, how late the item's delayed feed runs.
#[derive(Default)]
pub struct Tape {
    pub provider: Option<String>,
    pub sampled: bool,
    pub delay_s: Option<i64>,
}

impl Tape {
    /// Puts `provider`, `delay_s` and, only where true, `sampled` in `answer`, a JSON object.
    pub fn stamp(&self, answer: &mut Value) {
        if let Some(provider) = &self.provider {
            answer["provider"] = Value::String(provider.clone());
        }
        if self.sampled {
            answer["sampled"] = Value::Bool(true);
        }
        if let Some(delay_s) = self.delay_s {
            answer["delay_s"] = delay_s.into();
        }
    }
}

/// Decode an Arrow IPC stream into JSON row objects and what its schema metadata states.
pub fn decode(bytes: &[u8]) -> Result<Decoded, String> {
    let mut rows = Vec::new();
    let decoded = read(bytes, |batch| append_batch(batch, &mut rows))?;
    Ok(Decoded { rows, ..decoded })
}

/// [`decode`], its `rows` (left empty) written instead as the JSON array `serde_json` writes of
/// them, byte for byte, with no row held as a `Value`.
pub(crate) fn decode_written(bytes: &[u8]) -> Result<(Decoded, Vec<u8>), String> {
    let mut out = Vec::with_capacity(bytes.len() * 2);
    out.push(b'[');
    let decoded = read(bytes, |batch| write_batch(batch, &mut out))?;
    out.push(b']');
    Ok((decoded, out))
}

/// The stream's schema metadata, `rows` empty, each batch handed to `each` in order.
fn read(
    bytes: &[u8],
    mut each: impl FnMut(&RecordBatch) -> Result<(), String>,
) -> Result<Decoded, String> {
    let reader = StreamReader::try_new(bytes, None)
        .map_err(|e| format!("the read answered invalid Arrow IPC: {e}"))?;
    let metadata = reader.schema().metadata().clone();
    let spot = sole(metadata.get("spot").map(String::as_str));
    let tape = Tape {
        provider: sole(metadata.get("provider").map(String::as_str)),
        sampled: metadata.get("sampled").is_some_and(|said| said == "true"),
        delay_s: sole_seconds(metadata.get("delay_s").map(String::as_str)),
    };
    let scope = (metadata.get("scope")).and_then(|raw| serde_json::from_str(raw).ok());
    let cursor = metadata.get("cursor").cloned();
    for batch in reader {
        let batch = batch.map_err(|e| format!("the read answered a broken Arrow batch: {e}"))?;
        each(&batch)?;
    }
    Ok(Decoded {
        rows: Vec::new(),
        spot,
        scope,
        cursor,
        tape,
    })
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

/// The items a `get` query's `symbols` names; none where it names none or one
/// does not parse.
pub(crate) fn items(query: &str) -> Vec<Subject> {
    (query.split('&').filter_map(|pair| pair.split_once('=')))
        .find(|(key, _)| *key == "symbols")
        .and_then(|(_, raw)| {
            (percent_decode_str(raw).decode_utf8_lossy().split(','))
                .map(str::parse)
                .collect::<Result<_, _>>()
                .ok()
        })
        .unwrap_or_default()
}

/// When a `get` answer received at `now` was knowable: at its `at`, the
/// answer's instant (one to come is now, as the kernel cuts it), else at `now`.
pub(crate) fn knowable(at: Option<i64>, now: i64) -> i64 {
    at.map_or(now, |at| at.min(now))
}

/// Whether a product's rows are each their own event or a state a later row replaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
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
    pub kind: RowKind,
    /// Whether a plugin can open a `stream` of the product.
    pub streams: bool,
    /// Nanoseconds in one tick of an `Int64` column of either name.
    int_ns: i64,
}

/// Each hub product, its rows' instant column, the column saying when Taji had the row, its
/// kind, then whether it streams, in the order a refusal lists them.
/// `Timestamp(Microsecond, _)` columns are microseconds, hub `Int64` ones nanoseconds.
pub const STAMPS: &[(&str, &str, &str, RowKind, bool)] = &[
    ("bars", "start_dt", "knowable", RowKind::Events, false),
    (
        "chains",
        "snapshot_dt",
        "snapshot_dt",
        RowKind::Snapshot,
        true,
    ),
    ("depth", "ts_event", "ts_init", RowKind::Snapshot, true),
    ("quotes", "ts", "ts_init", RowKind::Events, false),
    ("trades", "ts_event", "ts_init", RowKind::Events, true),
];

/// Any plugin's `<id>.<name>` product: epoch seconds, as its `history` declares them.
const OWN: Stamp = Stamp {
    instant: "ts_utc",
    knowable: "knowable_utc",
    kind: RowKind::Events,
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

/// `raw` itself, or the one value of a JSON object keyed by item.
fn sole(raw: Option<&str>) -> Option<String> {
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

/// [`sole`] for whole seconds: a number, or the one number of a JSON object keyed by item.
fn sole_seconds(raw: Option<&str>) -> Option<i64> {
    match serde_json::from_str::<Value>(raw?).ok()? {
        Value::Object(map) if map.len() == 1 => map.values().next()?.as_i64(),
        said => said.as_i64(),
    }
}

/// `batch`'s rows as JSON objects keyed by column, appended to `out`.
///
/// # Errors
/// A column of a type no row decodes.
pub(crate) fn append_batch(batch: &RecordBatch, out: &mut Vec<Value>) -> Result<(), String> {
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

/// `batch`'s rows appended to `out`, a JSON array open after `[` or a row, each as
/// [`append_batch`]'s object serializes: its keys in name order, the last of a repeated name kept.
fn write_batch(batch: &RecordBatch, out: &mut Vec<u8>) -> Result<(), String> {
    let schema = batch.schema();
    let mut named: BTreeMap<&str, usize> = BTreeMap::new();
    for (i, field) in schema.fields().iter().enumerate() {
        named.insert(field.name(), i);
    }
    let keys: Vec<(Vec<u8>, &dyn Array)> = (named.into_iter())
        .map(|(name, i)| {
            let mut key = serde_json::to_vec(name).map_err(|e| e.to_string())?;
            key.push(b':');
            Ok((key, batch.column(i).as_ref()))
        })
        .collect::<Result<_, String>>()?;
    for row in 0..batch.num_rows() {
        if out.last() != Some(&b'[') {
            out.push(b',');
        }
        out.push(b'{');
        for (n, (key, col)) in keys.iter().enumerate() {
            if n > 0 {
                out.push(b',');
            }
            out.extend_from_slice(key);
            write_cell(*col, row, out)?;
        }
        out.push(b'}');
    }
    Ok(())
}

/// [`cell`]'s value as `serde_json` writes it; a scalar written without a `Value` between.
fn write_cell(array: &dyn Array, row: usize, out: &mut Vec<u8>) -> Result<(), String> {
    let int = |out: &mut Vec<u8>, v: i128| out.extend_from_slice(v.to_string().as_bytes());
    if array.is_null(row) {
        out.extend_from_slice(b"null");
        return Ok(());
    }
    match array.data_type() {
        DataType::Int8 => int(out, array.as_primitive::<Int8Type>().value(row).into()),
        DataType::Int16 => int(out, array.as_primitive::<Int16Type>().value(row).into()),
        DataType::Int32 => int(out, array.as_primitive::<Int32Type>().value(row).into()),
        DataType::Int64 => int(out, array.as_primitive::<Int64Type>().value(row).into()),
        DataType::UInt8 => int(out, array.as_primitive::<UInt8Type>().value(row).into()),
        DataType::UInt16 => int(out, array.as_primitive::<UInt16Type>().value(row).into()),
        DataType::UInt32 => int(out, array.as_primitive::<UInt32Type>().value(row).into()),
        DataType::UInt64 => int(out, array.as_primitive::<UInt64Type>().value(row).into()),
        // Digits, a sign and a point: nothing to escape.
        DataType::Decimal128(_, scale) => {
            let raw = array.as_primitive::<Decimal128Type>().value(row);
            out.push(b'"');
            out.extend_from_slice(format_decimal(raw, *scale).as_bytes());
            out.push(b'"');
        }
        DataType::Utf8 => serde_json::to_writer(&mut *out, array.as_string::<i32>().value(row))
            .map_err(|e| e.to_string())?,
        DataType::Boolean => {
            out.extend_from_slice(if array.as_boolean().value(row) {
                b"true"
            } else {
                b"false"
            });
        }
        _ => serde_json::to_writer(&mut *out, &cell(array, row)?).map_err(|e| e.to_string())?,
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
            ("ts", "ts_init", RowKind::Events)
        );
        let chains = stamp("chains").unwrap();
        assert_eq!(
            (chains.instant, chains.knowable, chains.kind),
            ("snapshot_dt", "snapshot_dt", RowKind::Snapshot)
        );
        assert_eq!(stamp("bars").unwrap().knowable, "knowable");
        assert_eq!(stamp("trades").unwrap().instant, "ts_event");
        assert_eq!(stamp("depth").unwrap().kind, RowKind::Snapshot);
        let own = stamp("taji-gex.levels").unwrap();
        assert_eq!((own.instant, own.knowable), ("ts_utc", "knowable_utc"));
        assert_eq!(stamp("statistics"), None);
        assert!(STAMPS.iter().all(|(product, ..)| !product.contains('.')));
    }

    #[test]
    fn an_answers_inputs_are_its_instants_in_ms_each_with_its_newest_knowable_in_s() {
        let charset = format!("{IPC}; charset=x");
        let dt = MS * 1_000 + 1;
        for (case, product, content_type, columns, pairs) in [
            (
                "a snapshot, its instant floored to ms and its knowable rounded up to s",
                "chains",
                IPC,
                vec![("snapshot_dt", utc(vec![Some(dt), Some(dt)]))],
                vec![(MS, 1_700_000_001)],
            ),
            (
                "a snapshot on the second, its content type with a charset",
                "chains",
                &charset,
                vec![("snapshot_dt", utc(vec![Some(1_700_000_000_000_000)]))],
                vec![(1_700_000_000_000, 1_700_000_000)],
            ),
            (
                "an instant twice keeps its newest knowable, and pairs ascend",
                "quotes",
                IPC,
                vec![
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
                ],
                vec![(0, 1), (MS, 1_700_000_003)],
            ),
            (
                "bars, by their own columns",
                "bars",
                IPC,
                vec![
                    ("start_dt", utc(vec![Some(1_700_000_040_000_000)])),
                    ("knowable", utc(vec![Some(1_700_000_100_000_001)])),
                ],
                vec![(1_700_000_040_000, 1_700_000_101)],
            ),
            (
                "depth, by its own columns",
                "depth",
                IPC,
                vec![
                    ("ts_event", int(vec![Some(1_700_000_000_123_456_789)])),
                    ("ts_init", int(vec![Some(1_700_000_000_223_456_789)])),
                ],
                vec![(1_700_000_000_123, 1_700_000_001)],
            ),
            (
                "a null instant takes its row's knowable",
                "trades",
                IPC,
                vec![
                    ("ts_event", int(vec![None, Some(1_700_000_000_000_000_000)])),
                    (
                        "ts_init",
                        int(vec![
                            Some(1_700_000_005_900_000_000),
                            Some(1_700_000_000_000_000_000),
                        ]),
                    ),
                ],
                vec![
                    (1_700_000_000_000, 1_700_000_000),
                    (1_700_000_005_900, 1_700_000_006),
                ],
            ),
            (
                "a plugin product's rows, epoch seconds",
                "taji-gex.levels",
                IPC,
                vec![
                    ("ts_utc", int(vec![Some(1_700_000_000), None])),
                    (
                        "knowable_utc",
                        int(vec![Some(1_700_000_002), Some(1_700_000_061)]),
                    ),
                    ("net", int(vec![Some(1), Some(2)])),
                ],
                vec![
                    (1_700_000_000_000, 1_700_000_002),
                    (1_700_000_061_000, 1_700_000_061),
                ],
            ),
            (
                "an empty answer is mapped, to none",
                "chains",
                IPC,
                vec![("snapshot_dt", utc(vec![]))],
                vec![],
            ),
        ] {
            assert_eq!(
                inputs(product, content_type, &ipc(columns)),
                Some(pairs),
                "{case}"
            );
        }
    }

    #[test]
    fn an_unmappable_answer_is_none() {
        let good = ipc(vec![("snapshot_dt", utc(vec![Some(1_000_000)]))]);
        assert!(inputs("chains", IPC, &good).is_some());
        for (case, product, content_type, body) in [
            ("off the table", "statistics", IPC, good.clone()),
            ("not Arrow", "chains", "application/json", good),
            ("not an IPC stream", "chains", IPC, b"{}".to_vec()),
            (
                "missing column",
                "chains",
                IPC,
                ipc(vec![("other", utc(vec![Some(1)]))]),
            ),
            (
                "a string column",
                "chains",
                IPC,
                ipc(vec![(
                    "snapshot_dt",
                    (DataType::Utf8, Arc::new(StringArray::from(vec!["x"]))),
                )]),
            ),
            (
                "wrong type on an empty batch",
                "quotes",
                IPC,
                ipc(vec![
                    ("ts", utc(vec![])),
                    (
                        "ts_init",
                        (
                            DataType::Utf8,
                            Arc::new(StringArray::from(Vec::<&str>::new())),
                        ),
                    ),
                ]),
            ),
            (
                "a null knowable",
                "trades",
                IPC,
                ipc(vec![
                    ("ts_event", int(vec![Some(1)])),
                    ("ts_init", int(vec![None])),
                ]),
            ),
            (
                "a null instant and knowable",
                "quotes",
                IPC,
                ipc(vec![("ts", utc(vec![None])), ("ts_init", int(vec![None]))]),
            ),
        ] {
            assert_eq!(inputs(product, content_type, &body), None, "{case}");
        }
    }

    /// What a `get` answer's schema metadata states reaches its answer: a depth scope beside
    /// the spot, its one item's provider, `sampled` where the kernel says so, and a delayed
    /// chains page's `delay_s`, keyed by its one underlying.
    #[test]
    fn decode_reads_what_an_answers_metadata_states() {
        let stated = |metadata: &[(&str, &str)]| {
            decode(&ipc_with(vec![("ts_event", int(vec![Some(1)]))], metadata)).unwrap()
        };
        let scoped = stated(&[("scope", r#"{"levels":10,"venues":["XNAS"]}"#)]);
        assert_eq!(scoped.spot, None);
        assert_eq!(
            scoped.scope,
            Some(serde_json::json!({ "levels": 10, "venues": ["XNAS"] }))
        );
        assert_eq!(stated(&[]).scope, None, "none stated");
        for (case, metadata, stamped) in [
            (
                "a provider keyed by its item",
                vec![("provider", r#"{"crypto:BTC-USD":"coinbase"}"#)],
                serde_json::json!({ "provider": "coinbase" }),
            ),
            (
                "a sampled tape",
                vec![("provider", "robinhood-agentic"), ("sampled", "true")],
                serde_json::json!({ "provider": "robinhood-agentic", "sampled": true }),
            ),
            (
                "a delayed page",
                vec![("delay_s", r#"{"index:$SPX":900}"#)],
                serde_json::json!({ "delay_s": 900 }),
            ),
            ("none stated", vec![], serde_json::json!({})),
        ] {
            let mut ok = serde_json::json!({});
            stated(&metadata).tape.stamp(&mut ok);
            assert_eq!(ok, stamped, "{case}");
        }
    }

    #[test]
    fn sole_reads_direct_or_single_entry_object() {
        assert_eq!(sole(None), None);
        assert_eq!(sole(Some("")), None);
        assert_eq!(sole(Some("501.25")), Some("501.25".into()));
        assert_eq!(
            sole(Some(r#"{"equity:SPY":"501.25"}"#)),
            Some("501.25".into())
        );
        assert_eq!(sole(Some("{}")), None);
        assert_eq!(
            sole(Some(r#"{"equity:SPY":"501.25","equity:QQQ":"400"}"#)),
            None
        );
    }

    /// The rows [`decode_written`] writes are the bytes `serde_json` writes of [`decode`]'s, every
    /// column kind, a repeated name, a null, an escape and a second batch among them.
    #[test]
    fn written_rows_are_the_bytes_of_the_decoded_rows() {
        use arrow::array::{
            BooleanArray, Decimal128Array, Float64Array, Int32Array, ListArray, UInt8Array,
        };
        use arrow::datatypes::Int64Type;
        let decimal = Decimal128Array::from(vec![Some(501_2500000000), None, Some(-5)])
            .with_precision_and_scale(38, 10)
            .unwrap();
        let list = ListArray::from_iter_primitive::<Int64Type, _, _>(vec![
            Some(vec![Some(1), None]),
            None,
            Some(vec![]),
        ]);
        let text = StringArray::from(vec![Some("a \"quoted\" \\ line\n\u{1}é"), None, Some("")]);
        let columns = || {
            vec![
                ("zeta", int(vec![Some(-3), None, Some(i64::MAX)])),
                (
                    "price",
                    (
                        decimal.data_type().clone(),
                        Arc::new(decimal.clone()) as ArrayRef,
                    ),
                ),
                ("text", (DataType::Utf8, Arc::new(text.clone()) as ArrayRef)),
                (
                    "ok",
                    (
                        DataType::Boolean,
                        Arc::new(BooleanArray::from(vec![Some(true), Some(false), None]))
                            as ArrayRef,
                    ),
                ),
                (
                    "f",
                    (
                        DataType::Float64,
                        Arc::new(Float64Array::from(vec![
                            Some(0.1),
                            Some(f64::NAN),
                            Some(-2.0),
                        ])) as ArrayRef,
                    ),
                ),
                (
                    "small",
                    (
                        DataType::Int32,
                        Arc::new(Int32Array::from(vec![Some(i32::MIN), Some(0), None])) as ArrayRef,
                    ),
                ),
                (
                    "u",
                    (
                        DataType::UInt8,
                        Arc::new(UInt8Array::from(vec![Some(255), None, Some(0)])) as ArrayRef,
                    ),
                ),
                ("at", utc(vec![Some(MS * 1_000), None, Some(-1)])),
                (
                    "legs",
                    (list.data_type().clone(), Arc::new(list.clone()) as ArrayRef),
                ),
                ("zeta", int(vec![Some(7), Some(8), None])),
            ]
        };
        let one = ipc(columns());
        // Two batches of one stream.
        let schema = StreamReader::try_new(&one[..], None).unwrap().schema();
        let batch = StreamReader::try_new(&one[..], None)
            .unwrap()
            .next()
            .unwrap()
            .unwrap();
        let mut two = Vec::new();
        let mut writer = StreamWriter::try_new(&mut two, &schema).unwrap();
        writer.write(&batch).unwrap();
        writer.write(&batch).unwrap();
        writer.finish().unwrap();
        let empty = ipc(vec![("zeta", int(Vec::new()))]);
        for stream in [one, two, empty] {
            let (_, written) = decode_written(&stream).unwrap();
            let rows = decode(&stream).unwrap().rows;
            assert_eq!(
                String::from_utf8(written).unwrap(),
                serde_json::to_string(&rows).unwrap()
            );
        }
    }
}
