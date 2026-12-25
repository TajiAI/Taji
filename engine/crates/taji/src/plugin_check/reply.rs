//! A fixture's batch as the kernel's reply to `GET /get/<product>`: the
//! product's Arrow schema ([`taji_trading::hub::answer_schema`]), each row's
//! cells in the JSON form `taji_host::rows::decode` reads back, its `spot`
//! (keyed by item, as a chains page states it) and `scope` in the schema's
//! metadata, one IPC stream as the kernel encodes it.

use std::sync::Arc;

use arrow::array::{
    ArrayRef, BooleanArray, GenericListArray, LargeStringArray, OffsetSizeTrait, PrimitiveArray,
    StringArray, StructArray,
};
use arrow::buffer::{NullBuffer, OffsetBuffer};
use arrow::datatypes::{
    ArrowPrimitiveType, ArrowTimestampType, DataType, Date32Type, Decimal128Type, Field, Fields,
    Float64Type, Int8Type, Int16Type, Int32Type, Int64Type, TimeUnit, TimestampMicrosecondType,
    TimestampMillisecondType, TimestampNanosecondType, TimestampSecondType, UInt8Type, UInt16Type,
    UInt32Type, UInt64Type,
};
use arrow::record_batch::RecordBatch;
use serde_json::{Value, json};
use taji_brokerage::DataProduct;

use super::Batch;

/// `batch` (none, no row) of `product` on `item` as the kernel's Arrow IPC
/// reply.
///
/// # Errors
/// [`record`]'s.
pub(super) fn ipc(product: &str, item: &str, batch: Option<&Batch>) -> Result<Vec<u8>, String> {
    record(product, item, batch).map(|batch| taji_brokerage::read::encode_ipc(&batch))
}

/// `batch` (none, no row) of `product` on `item` in the kernel's schema.
///
/// # Errors
/// No schema for `product`, or a row off it (a key no column of it, a
/// non-null column missing, a cell off its column's type), in words.
pub(super) fn record(
    product: &str,
    item: &str,
    batch: Option<&Batch>,
) -> Result<RecordBatch, String> {
    let schema = DataProduct::of_wire(product)
        .and_then(taji_trading::hub::answer_schema)
        .ok_or_else(|| {
            format!(
                "taji plugin check has no Arrow schema for `{product}`, so it answers a get of it only with `rows: true`"
            )
        })?;
    let rows = batch.map_or(&[][..], |b| b.rows.as_slice());
    let fields = schema.fields();
    let mut cells: Vec<Vec<Option<&Value>>> = vec![Vec::with_capacity(rows.len()); fields.len()];
    for (i, row) in rows.iter().enumerate() {
        let row = row
            .as_object()
            .ok_or_else(|| format!("row {i} is not an object"))?;
        if let Some(key) = row.keys().find(|k| fields.find(k).is_none()) {
            return Err(format!("row {i}: `{key}` is no column of `{product}`"));
        }
        for (field, column) in fields.iter().zip(&mut cells) {
            let cell = row.get(field.name()).filter(|v| !v.is_null());
            if cell.is_none() && !field.is_nullable() {
                return Err(format!("row {i}: `{}` is missing", field.name()));
            }
            column.push(cell);
        }
    }
    let columns = (fields.iter().zip(&cells))
        .map(|(field, cells)| array(field, cells))
        .collect::<Result<Vec<_>, _>>()?;
    let mut metadata = schema.metadata().clone();
    if let Some(spot) = batch.and_then(|b| b.spot.as_ref()) {
        metadata.insert("spot".to_string(), json!({ item: spot }).to_string());
    }
    if let Some(scope) = batch.and_then(|b| b.scope.as_ref()) {
        metadata.insert("scope".to_string(), json!(scope).to_string());
    }
    let schema = Arc::new(schema.as_ref().clone().with_metadata(metadata));
    RecordBatch::try_new(schema, columns).map_err(|e| e.to_string())
}

/// `field`'s column of `cells` (none, null).
fn array(field: &Field, cells: &[Option<&Value>]) -> Result<ArrayRef, String> {
    let (name, dt) = (field.name(), field.data_type());
    let off = |v: &Value| format!("`{name}` holds {v}, not {dt}");
    Ok(match dt {
        DataType::Int8 => Arc::new(of::<Int8Type>(cells, &off, |v| {
            v.as_i64()?.try_into().ok()
        })?),
        DataType::Int16 => Arc::new(of::<Int16Type>(cells, &off, |v| {
            v.as_i64()?.try_into().ok()
        })?),
        DataType::Int32 => Arc::new(of::<Int32Type>(cells, &off, |v| {
            v.as_i64()?.try_into().ok()
        })?),
        DataType::Int64 => Arc::new(of::<Int64Type>(cells, &off, Value::as_i64)?),
        DataType::UInt8 => Arc::new(of::<UInt8Type>(cells, &off, |v| {
            v.as_u64()?.try_into().ok()
        })?),
        DataType::UInt16 => Arc::new(of::<UInt16Type>(cells, &off, |v| {
            v.as_u64()?.try_into().ok()
        })?),
        DataType::UInt32 => Arc::new(of::<UInt32Type>(cells, &off, |v| {
            v.as_u64()?.try_into().ok()
        })?),
        DataType::UInt64 => Arc::new(of::<UInt64Type>(cells, &off, Value::as_u64)?),
        DataType::Float64 => Arc::new(of::<Float64Type>(cells, &off, Value::as_f64)?),
        DataType::Decimal128(precision, scale) => {
            let scale_u32 = u32::try_from(*scale).map_err(|_| format!("`{name}`: {dt}"))?;
            let mantissa = |v: &Value| {
                let exact: rust_decimal::Decimal = v.as_str()?.parse().ok()?;
                let mut scaled = exact;
                scaled.rescale(scale_u32);
                (scaled == exact).then(|| scaled.mantissa())
            };
            let values = of::<Decimal128Type>(cells, &off, mantissa)?;
            Arc::new(
                values
                    .with_precision_and_scale(*precision, *scale)
                    .map_err(|e| format!("`{name}`: {e}"))?,
            )
        }
        DataType::Date32 => Arc::new(of::<Date32Type>(cells, &off, |v| {
            let day = chrono::NaiveDate::parse_from_str(v.as_str()?, "%Y-%m-%d").ok()?;
            Some(Date32Type::from_naive_date(day))
        })?),
        DataType::Timestamp(unit, tz) => {
            let tz = tz.clone();
            match unit {
                TimeUnit::Second => stamps::<TimestampSecondType>(cells, &off, tz, |us| {
                    (us % 1_000_000 == 0).then_some(us / 1_000_000)
                })?,
                TimeUnit::Millisecond => {
                    stamps::<TimestampMillisecondType>(cells, &off, tz, |us| {
                        (us % 1_000 == 0).then_some(us / 1_000)
                    })?
                }
                TimeUnit::Microsecond => stamps::<TimestampMicrosecondType>(cells, &off, tz, Some)?,
                TimeUnit::Nanosecond => {
                    stamps::<TimestampNanosecondType>(cells, &off, tz, |us| us.checked_mul(1_000))?
                }
            }
        }
        DataType::Utf8 => Arc::new(StringArray::from(texts(cells, &off)?)),
        DataType::LargeUtf8 => Arc::new(LargeStringArray::from(texts(cells, &off)?)),
        DataType::Boolean => Arc::new(BooleanArray::from(
            (cells.iter())
                .map(|c| c.map(|v| v.as_bool().ok_or_else(|| off(v))).transpose())
                .collect::<Result<Vec<_>, _>>()?,
        )),
        DataType::List(item) => list::<i32>(item, cells, &off)?,
        DataType::LargeList(item) => list::<i64>(item, cells, &off)?,
        DataType::Struct(fields) => structs(fields, cells, &off)?,
        _ => {
            return Err(format!(
                "`{name}` is a {dt} column, which taji plugin check encodes no reply of"
            ));
        }
    })
}

/// `cells` through `read`, each it cannot read refused as `off` says.
fn of<T: ArrowPrimitiveType>(
    cells: &[Option<&Value>],
    off: &dyn Fn(&Value) -> String,
    read: impl Fn(&Value) -> Option<T::Native>,
) -> Result<PrimitiveArray<T>, String> {
    let values = (cells.iter())
        .map(|c| c.map(|v| read(v).ok_or_else(|| off(v))).transpose())
        .collect::<Result<Vec<_>, _>>()?;
    Ok(values.into_iter().collect())
}

/// Epoch microseconds in `T`'s unit through `unit`, at `tz`.
fn stamps<T: ArrowTimestampType>(
    cells: &[Option<&Value>],
    off: &dyn Fn(&Value) -> String,
    tz: Option<Arc<str>>,
    unit: impl Fn(i64) -> Option<i64>,
) -> Result<ArrayRef, String> {
    let values = of::<T>(cells, off, |v| unit(v.as_i64()?))?;
    Ok(Arc::new(values.with_timezone_opt(tz)))
}

fn texts<'a>(
    cells: &[Option<&'a Value>],
    off: &dyn Fn(&Value) -> String,
) -> Result<Vec<Option<&'a str>>, String> {
    (cells.iter())
        .map(|c| c.map(|v| v.as_str().ok_or_else(|| off(v))).transpose())
        .collect()
}

/// Each cell a JSON array of `item`s.
fn list<O: OffsetSizeTrait>(
    item: &Arc<Field>,
    cells: &[Option<&Value>],
    off: &dyn Fn(&Value) -> String,
) -> Result<ArrayRef, String> {
    let (mut offsets, mut values, mut valid) = (vec![O::usize_as(0)], Vec::new(), Vec::new());
    for cell in cells {
        if let Some(v) = cell {
            let items = v.as_array().ok_or_else(|| off(v))?;
            values.extend(items.iter().map(|x| Some(x).filter(|x| !x.is_null())));
        }
        valid.push(cell.is_some());
        offsets.push(O::from_usize(values.len()).ok_or("more list items than its offsets hold")?);
    }
    let values = array(item, &values)?;
    let nulls = Some(NullBuffer::from(valid));
    GenericListArray::<O>::try_new(
        item.clone(),
        OffsetBuffer::new(offsets.into()),
        values,
        nulls,
    )
    .map(|a| Arc::new(a) as ArrayRef)
    .map_err(|e| e.to_string())
}

/// Each cell a JSON object of `fields`.
fn structs(
    fields: &Fields,
    cells: &[Option<&Value>],
    off: &dyn Fn(&Value) -> String,
) -> Result<ArrayRef, String> {
    for v in cells.iter().flatten() {
        let object = v.as_object().ok_or_else(|| off(v))?;
        if object.keys().any(|k| fields.find(k).is_none()) {
            return Err(off(v));
        }
    }
    let children = (fields.iter())
        .map(|field| {
            let cells: Vec<Option<&Value>> = (cells.iter())
                .map(|c| c.and_then(|v| v.get(field.name())).filter(|v| !v.is_null()))
                .collect();
            array(field, &cells)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let nulls = Some(NullBuffer::from(
        cells.iter().map(Option::is_some).collect::<Vec<_>>(),
    ));
    StructArray::try_new(fields.clone(), children, nulls)
        .map(|a| Arc::new(a) as ArrayRef)
        .map_err(|e| e.to_string())
}
