//! A feature product's rows folded to a coarser time step: a `Slice` holds the
//! base rows of one slice of its [`Grid`] (the UTC grid of `every`, a chart's
//! intraday bars, or spans of uneven length) and frames them by its [`Fold`], each
//! frame stamped at the slice start, its `span_ms` (where the product has one) the
//! slice's length, and carrying `forming`, true while the slice may still take a row.
//!
//! - `Cells`: one row, each price's value the max over the rows (max composes,
//!   so a fold of folds equals the fold of the rows). A column the step's `sum`
//!   names is summed instead: per price for a list, over the rows for a scalar;
//!   a null adds nothing, and a price or scalar no row states stays null (sum
//!   composes too). So a slice holding 512 rows replaces them by their fold and
//!   goes on: a frame reads fewer than 512 rows however long its slice. A list
//!   every row holds null stays null.
//!
//!   With [`Figured`], a frame's prices are merged to the row height (the
//!   asked row snapped to whole ticks, or the tick, or the smallest gap between
//!   two traded prices) and the footprint's figure columns the schema has are
//!   filled from its summed `buy`, `sell` and `value` by `footprint::figures`.
//!   `max_delta` and `min_delta`, the running delta's extremes after each row,
//!   are the slice's own state: no fold of its rows holds them.
//! - `Last`: the slice's last row (`values`, `profile`), a scalar the step's
//!   `sum` names summed over the rows as `Cells` sums it.
//! - `Sum`: a row per distinct (`price`, `side` where declared), `size` summed,
//!   every other column the group's last row's, ordered by price then side
//!   (`marks`). It is served once, closed: [`Slice::open`] yields none.
//!
//! A frame's kernel stamps are over the rows whose values it holds (a `Cells` slice's, a `Sum`
//! group's, a `Last` slice's last or, summing, all): the newest `knowable_utc`, `recorded` only
//! if every one was, `stated` if any was.
//!
//! [`running`] serves a series' summed scalars as their running totals down its frames.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Add;
use std::sync::Arc;

use arrow::array::{
    Array, ArrayRef, AsArray, BooleanArray, Decimal128Array, Float64Array, Int64Array, ListArray,
    PrimitiveArray, RecordBatch,
};
use arrow::buffer::OffsetBuffer;
use arrow::compute::concat_batches;
use arrow::datatypes::{
    ArrowPrimitiveType, DataType, Decimal128Type, Field, Float64Type, Int64Type, Schema, SchemaRef,
};
use rust_decimal::Decimal;
use taji_indicators::drawings::VALUE_AREA;
use taji_indicators::footprint::{Ask, Figures, figures};

/// How a slice's rows become frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fold {
    Cells,
    Last,
    Sum,
}

/// Where a row's slice starts, epoch ms, and how long a slice is.
#[derive(Clone)]
pub enum Grid {
    /// The UTC grid of `every` ms.
    Every(i64),
    /// A chart's intraday bars: `start` maps a row's instant (ms) to its bar's start (ms), `None`
    /// for a row no bar counts.
    Bars {
        span_ms: i64,
        start: Arc<dyn Fn(i64) -> Option<i64> + Send + Sync>,
    },
    /// Slices of uneven length (a session, a range): `bounds` maps an instant (ms) to its
    /// slice's `[start, end)`, `None` for an instant in none.
    Spans {
        bounds: Arc<dyn Fn(i64) -> Option<(i64, i64)> + Send + Sync>,
    },
}

impl Grid {
    /// How long a slice is, ms; for `Spans`, a day, a bound of their length.
    #[must_use]
    pub fn span_ms(&self) -> i64 {
        match self {
            Self::Every(every) => *every,
            Self::Bars { span_ms, .. } => *span_ms,
            Self::Spans { .. } => 86_400_000,
        }
    }

    /// The end, epoch ms, of the slice starting at `start`, a start [`Grid::start`] gave.
    #[must_use]
    pub fn end(&self, start: i64) -> i64 {
        match self {
            Self::Spans { bounds } => bounds(start).expect("a span holds its start").1,
            _ => start + self.span_ms(),
        }
    }

    /// The start, epoch ms, of the slice holding instant `ms`; `None` where no slice counts it.
    #[must_use]
    pub fn start(&self, ms: i64) -> Option<i64> {
        match self {
            Self::Every(every) => Some(ms.div_euclid(*every) * every),
            Self::Bars { start, .. } => start(ms),
            Self::Spans { bounds } => bounds(ms).map(|(start, _)| start),
        }
    }
}

/// What a `Cells` slice's footprint figures are computed at: the product's figure words and the
/// item's tick at a price.
#[derive(Clone)]
pub struct Figured {
    /// The row height asked; 0: none asked.
    pub row: Decimal,
    pub tick: Arc<dyn Fn(Decimal) -> Option<Decimal> + Send + Sync>,
    pub imbalance: f64,
    /// 0: the slice's mean cell.
    pub imbalance_min: f64,
    pub stack: usize,
}

/// How a product's rows fold: the grid, the shape's fold, the columns summed (`cells`), and the
/// figures a `Cells` slice fills.
#[derive(Clone)]
pub struct Step {
    pub grid: Grid,
    pub fold: Fold,
    pub sum: Arc<[String]>,
    pub figures: Option<Figured>,
}

/// The members a `Cells` slice holds before it folds them into one.
const FOLD_AT: usize = 512;

/// The most rows a frame of a footprint holds.
const MOST_ROWS: i128 = 1000;

/// A `Sum` group's summed `size` and its members.
type Group<'a> = (f64, Vec<&'a RecordBatch>);

/// A slice's delta (Σ `buy` − Σ `sell`) since it opened, and its extremes after each row.
#[derive(Clone, Copy, Default)]
struct Running {
    now: f64,
    max: f64,
    min: f64,
}

/// One slice of a [`Step`]'s grid: its base rows, each a one-row batch.
pub struct Slice {
    step: Step,
    members: Vec<RecordBatch>,
    /// The first member's columns: a fold's own differ, its list items nullable.
    columns: Option<SchemaRef>,
    /// The open slice's start, epoch ms; `None` before a row or [`Slice::open_from`].
    start: Option<i64>,
    /// Kept only with [`Step::figures`].
    delta: Running,
}

impl Slice {
    #[must_use]
    pub fn new(step: Step) -> Self {
        Self {
            step,
            members: Vec::new(),
            columns: None,
            start: None,
            delta: Running::default(),
        }
    }

    /// The open slice is `start`'s, holding no row yet: a row of an earlier slice is late.
    pub fn open_from(&mut self, start: i64) {
        self.start = Some(start);
    }

    /// The starts of the slices earlier than the open one that `rows` hold, ascending, each once.
    ///
    /// # Errors
    /// A row has no int `ts_utc`.
    pub fn late(&self, rows: &RecordBatch) -> Result<Vec<i64>, String> {
        let Some(open) = self.start else {
            return Ok(Vec::new());
        };
        let late: BTreeSet<i64> = (self.starts(rows)?.into_iter().flatten())
            .filter(|&start| start < open)
            .collect();
        Ok(late.into_iter().collect())
    }

    /// Each row's slice start, epoch ms, by its `ts_ms`, else its `ts_utc`'s second; `None` for a
    /// row the grid counts in no slice.
    fn starts(&self, rows: &RecordBatch) -> Result<Vec<Option<i64>>, String> {
        let ts = int(rows, "ts_utc")?;
        let ts_ms = rows
            .column_by_name("ts_ms")
            .map(|c| c.as_primitive::<Int64Type>());
        Ok((0..rows.num_rows())
            .map(|i| {
                let instant = ts_ms.map_or_else(|| ts.value(i) * 1000, |t| t.value(i));
                self.step.grid.start(instant)
            })
            .collect())
    }

    /// `rows`, base rows of one item ascending by instant: the columns they
    /// closed, final. A row on a different `step` than the open slice's closes
    /// it too; a row of an earlier slice ([`Slice::late`]) or of none is skipped.
    ///
    /// # Errors
    /// A column the fold needs is missing or mistyped, a `price` is null, or (`Cells`) a
    /// list column's length differs from its row's `price`.
    pub fn take(&mut self, rows: &RecordBatch) -> Result<Option<RecordBatch>, String> {
        if rows.num_rows() == 0 {
            return Ok(None);
        }
        self.check(rows)?;
        if let Some(held) = &self.columns
            && held.fields() != rows.schema().fields()
        {
            return Err("a row's columns differ from the open slice's".to_owned());
        }
        let step = rows.column_by_name("step");
        let mut closed = Vec::new();
        for (i, start) in self.starts(rows)?.into_iter().enumerate() {
            let Some(start) = start else {
                continue;
            };
            if self.start.is_some_and(|open| start < open) {
                continue;
            }
            if let Some(held) = self.members.first() {
                let regrid = self.step.fold == Fold::Cells
                    && step.is_some_and(|step| {
                        let held = held.column_by_name("step").expect("one schema");
                        held.to_data() != step.slice(i, 1).to_data()
                    });
                if Some(start) > self.start || regrid {
                    closed.push(self.frame(false));
                    self.clear();
                }
            }
            self.start = Some(start);
            let row = rows.slice(i, 1);
            if self.step.figures.is_some() {
                let d = &mut self.delta;
                d.now += listed_sum(&row, "buy") - listed_sum(&row, "sell");
                (d.max, d.min) = (d.max.max(d.now), d.min.min(d.now));
            }
            self.columns.get_or_insert_with(|| row.schema());
            self.members.push(row);
            if self.step.fold == Fold::Cells && self.members.len() == FOLD_AT {
                self.fold_members();
            }
        }
        if closed.is_empty() {
            return Ok(None);
        }
        let schema = closed[0].schema();
        Ok(Some(
            concat_batches(&schema, &closed).expect("framed columns of one schema"),
        ))
    }

    /// The members replaced by their fold, one row of their columns but `forming`.
    fn fold_members(&mut self) {
        let frame = self.cells(false, None);
        let kept: Vec<usize> = (0..frame.num_columns() - 1).collect();
        self.members = vec![
            frame
                .project(&kept)
                .expect("a fold keeps its members' columns"),
        ];
    }

    /// The open column, `forming` true; `None` holding no row, and for `Sum`, whose
    /// slice is served once, closed.
    #[must_use]
    pub fn open(&self) -> Option<RecordBatch> {
        (self.step.fold != Fold::Sum && !self.members.is_empty()).then(|| self.frame(true))
    }

    /// The end, epoch ms, of the open slice; `None` holding no row.
    #[must_use]
    pub fn end(&self) -> Option<i64> {
        (!self.members.is_empty())
            .then(|| (self.step.grid).end(self.start.expect("a held row opened its slice")))
    }

    /// The open column closed, `forming` false.
    pub fn close(&mut self) -> Option<RecordBatch> {
        let frame = self.members.first().map(|_| self.frame(false));
        self.clear();
        frame
    }

    fn clear(&mut self) {
        self.members.clear();
        self.columns = None;
        self.delta = Running::default();
    }

    /// `rows` carry an int `ts_utc` (and `ts_ms` where present) and what the fold reads.
    fn check(&self, rows: &RecordBatch) -> Result<(), String> {
        int(rows, "ts_utc")?;
        if rows.column_by_name("ts_ms").is_some() {
            int(rows, "ts_ms")?;
        }
        match self.step.fold {
            Fold::Cells if self.step.figures.is_some() => {
                for side in ["value", "buy", "sell"] {
                    (rows.column_by_name(side))
                        .and_then(|c| c.as_list_opt::<i32>())
                        .filter(|l| l.value_type() == DataType::Float64)
                        .ok_or(format!("a footprint row needs a `{side}` list of floats"))?;
                }
                check_cells(rows)
            }
            Fold::Cells => check_cells(rows),
            Fold::Last => Ok(()),
            Fold::Sum => check_marks(rows),
        }
    }

    /// The members framed by the fold: one row, but for `Sum`'s one a group.
    fn frame(&self, forming: bool) -> RecordBatch {
        match self.step.fold {
            Fold::Cells => self.cells(forming, self.step.figures.as_ref()),
            Fold::Last => {
                let last = self.members.last().expect("a frame holds a row");
                let summed = |f: &Arc<Field>| {
                    let scalar = matches!(f.data_type(), DataType::Float64 | DataType::Int64);
                    scalar && self.step.sum.iter().any(|s| s == f.name())
                };
                let read: Vec<&RecordBatch> = if last.schema().fields().iter().any(summed) {
                    self.members.iter().collect()
                } else {
                    vec![last]
                };
                self.stamped(&read, None, forming)
            }
            Fold::Sum => self.sums(),
        }
    }

    /// The last of `read`, the members whose values it carries, stamped at the slice start,
    /// `span_ms` the step, its `size` (where given) replaced, each column of the step's `sum`
    /// summed over the members, the kernel's stamps [`stamp`]'s over `read`, and `forming` appended.
    fn stamped(&self, read: &[&RecordBatch], size: Option<f64>, forming: bool) -> RecordBatch {
        let start = self.start.expect("a held row opened its slice");
        let row = read.last().expect("a frame reads a row");
        let schema = row.schema();
        let summed = |name: &str| self.step.sum.iter().any(|s| s == name);
        let mut columns: Vec<ArrayRef> = Vec::new();
        for (i, field) in schema.fields().iter().enumerate() {
            if let Some(stamp) = stamp(field, i, read) {
                columns.push(stamp);
                continue;
            }
            columns.push(match (field.name().as_str(), field.data_type(), size) {
                ("ts_utc", DataType::Int64, _) => {
                    Arc::new(Int64Array::from(vec![start.div_euclid(1000)]))
                }
                ("ts_ms", DataType::Int64, _) => Arc::new(Int64Array::from(vec![start])),
                ("span_ms", DataType::Int64, _) => {
                    Arc::new(Int64Array::from(vec![self.step.grid.end(start) - start]))
                }
                ("size", DataType::Float64, Some(sum)) => Arc::new(Float64Array::from(vec![sum])),
                (name, DataType::Float64, _) if summed(name) => self.total::<Float64Type>(i),
                (name, DataType::Int64, _) if summed(name) => self.total::<Int64Type>(i),
                _ => row.column(i).clone(),
            });
        }
        let mut fields = schema.fields().to_vec();
        fields.push(Arc::new(Field::new("forming", DataType::Boolean, false)));
        columns.push(Arc::new(BooleanArray::from(vec![forming])));
        let schema = Schema::new_with_metadata(fields, schema.metadata().clone());
        RecordBatch::try_new(Arc::new(schema), columns).expect("a stamped row keeps its columns")
    }

    /// A row per (`price`, `side`) the members hold, ascending, `size` summed.
    fn sums(&self) -> RecordBatch {
        let mut groups: BTreeMap<(i128, Option<i64>), Group> = BTreeMap::new();
        for m in &self.members {
            let side = m
                .column_by_name("side")
                .map(|s| s.as_primitive::<Int64Type>())
                .and_then(|s| s.iter().next().flatten());
            let size = (m
                .column_by_name("size")
                .expect("checked")
                .as_primitive::<Float64Type>())
            .iter()
            .next()
            .flatten()
            .unwrap_or(0.0);
            let group = groups.entry((scalar_price(m), side)).or_default();
            group.0 += size;
            group.1.push(m);
        }
        let rows: Vec<RecordBatch> = (groups.values())
            .map(|(sum, read)| self.stamped(read, Some(*sum), false))
            .collect();
        concat_batches(&rows[0].schema(), &rows).expect("stamped rows of one schema")
    }

    /// The members folded to one row, each price's value the max, or the sum for a column of
    /// `sum`, which also sums its scalars.
    fn cells(&self, forming: bool, figured: Option<&Figured>) -> RecordBatch {
        let last = self.members.last().expect("a frame holds a row");
        let start = self.start.expect("a held row opened its slice");
        let schema = last.schema();
        let traded: Vec<i128> = self
            .members
            .iter()
            .flat_map(|m| price_of(m).values().to_vec())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let row = figured.and_then(|f| row_of(f, &traded, price_of(last).scale()));
        let mut prices: Vec<i128> = traded.iter().map(|&p| label(p, row)).collect();
        prices.dedup();
        let int = |v: i64| -> ArrayRef { Arc::new(Int64Array::from(vec![v])) };
        let read: Vec<&RecordBatch> = self.members.iter().collect();
        let mut columns: Vec<ArrayRef> = Vec::new();
        for (i, field) in schema.fields().iter().enumerate() {
            let column: ArrayRef = match (field.name().as_str(), field.data_type()) {
                _ if let Some(stamp) = stamp(field, i, &read) => stamp,
                ("ts_utc", DataType::Int64) => int(start.div_euclid(1000)),
                ("ts_ms", DataType::Int64) => int(start),
                ("span_ms", DataType::Int64) => int(self.step.grid.end(start) - start),
                ("price", DataType::List(item)) => {
                    let values = Decimal128Array::from(prices.clone())
                        .with_data_type(item.data_type().clone());
                    list(item, Arc::new(values))
                }
                (_, DataType::List(item)) if read.iter().all(|m| m.column(i).is_null(0)) => {
                    null_list(item)
                }
                (name, DataType::List(item)) => {
                    let summed = self.step.sum.iter().any(|s| s == name);
                    let at = (&prices[..], row);
                    let values: ArrayRef = match (item.data_type(), summed) {
                        (DataType::Float64, false) => self.max_at::<Float64Type>(i, at),
                        (DataType::Int64, false) => self.max_at::<Int64Type>(i, at),
                        (_, false) => self.max_at::<Decimal128Type>(i, at),
                        (DataType::Float64, true) => self.sum_at::<Float64Type>(i, at),
                        (DataType::Int64, true) => self.sum_at::<Int64Type>(i, at),
                        (_, true) => self.sum_at::<Decimal128Type>(i, at),
                    };
                    list(item, values)
                }
                (name, DataType::Float64) if self.step.sum.iter().any(|s| s == name) => {
                    self.total::<Float64Type>(i)
                }
                (name, DataType::Int64) if self.step.sum.iter().any(|s| s == name) => {
                    self.total::<Int64Type>(i)
                }
                _ => last.column(i).clone(),
            };
            columns.push(column);
        }
        if let Some(figured) = figured {
            self.figure(figured, row, &prices, &schema, &mut columns);
        }
        let mut fields: Vec<Field> = (schema.fields().iter().zip(&columns))
            .map(|(field, column)| (**field).clone().with_data_type(column.data_type().clone()))
            .collect();
        fields.push(Field::new("forming", DataType::Boolean, false));
        columns.push(Arc::new(BooleanArray::from(vec![forming])));
        let schema = Schema::new_with_metadata(fields, schema.metadata().clone());
        RecordBatch::try_new(Arc::new(schema), columns).expect("a folded row keeps its columns")
    }

    /// The footprint's figure columns of `columns` (the schema's, folded at `prices`, rows of
    /// `row`) filled: by [`figures`] over the dense rows from the lowest price to the highest,
    /// a row no member traded counting 0, and the slice's running delta.
    fn figure(
        &self,
        figured: &Figured,
        row: Option<i128>,
        prices: &[i128],
        schema: &Schema,
        columns: &mut [ArrayRef],
    ) {
        let lowest = prices.first().copied().unwrap_or_default();
        let dense_at = |p: i128| {
            row.map_or(0, |r| {
                usize::try_from((p - lowest) / r).expect("a higher row")
            })
        };
        let rows = prices.last().map_or(0, |&p| dense_at(p) + 1);
        let side = |name: &str| {
            let mut dense = vec![0.0; rows];
            let held = columns[schema.index_of(name).expect("checked")].as_list::<i32>();
            if held.is_valid(0) {
                let held = held.value(0);
                for (&p, v) in prices.iter().zip(held.as_primitive::<Float64Type>()) {
                    dense[dense_at(p)] += v.unwrap_or(0.0);
                }
            }
            dense
        };
        let ask = Ask {
            imbalance: figured.imbalance,
            min: figured.imbalance_min,
            stack: figured.stack,
            area: VALUE_AREA,
        };
        let figures = figures(&side("buy"), &side("sell"), &side("value"), &ask);
        let at_row = |k: usize| lowest + row.map_or(0, |r| r * k as i128);
        let label = |f: fn(&Figures) -> usize| figures.as_ref().map(|g| at_row(f(g)));
        let float = |f: fn(&Figures) -> f64| figures.as_ref().map(f);
        let count = |f: fn(&Figures) -> u32| figures.as_ref().map(|g| i64::from(f(g)));
        // A row's figure at each served price; flags and run lengths are whole numbers.
        let each = |f: fn(&Figures, usize) -> f64| {
            let g = figures.as_ref()?;
            Some(
                prices
                    .iter()
                    .map(|&p| f(g, dense_at(p)))
                    .collect::<Vec<f64>>(),
            )
        };
        for (field, column) in schema.fields().iter().zip(columns.iter_mut()) {
            let dtype = field.data_type();
            let dec = |v: Option<i128>| -> ArrayRef {
                Arc::new(Decimal128Array::from(vec![v]).with_data_type(dtype.clone()))
            };
            let f64s = |v: Option<f64>| -> ArrayRef { Arc::new(Float64Array::from(vec![v])) };
            let i64s = |v: Option<i64>| -> ArrayRef { Arc::new(Int64Array::from(vec![v])) };
            let listed = |item: &Arc<Field>, v: Option<Vec<f64>>| -> ArrayRef {
                match (item.data_type(), v) {
                    (_, None) => null_list(item),
                    (DataType::Int64, Some(v)) => {
                        #[allow(clippy::cast_possible_truncation)]
                        let v = v.into_iter().map(|v| v as i64);
                        list(item, Arc::new(Int64Array::from_iter_values(v)))
                    }
                    (_, Some(v)) => list(item, Arc::new(Float64Array::from(v))),
                }
            };
            *column = match (field.name().as_str(), dtype) {
                ("row", DataType::Decimal128(..)) => dec(row),
                ("poc", DataType::Decimal128(..)) => dec(label(|g| g.poc)),
                ("val", DataType::Decimal128(..)) => dec(label(|g| g.value_area[0])),
                ("vah", DataType::Decimal128(..)) => dec(label(|g| g.value_area[1])),
                ("volume", DataType::Float64) => f64s(float(|g| g.volume)),
                ("delta", DataType::Float64) => f64s(float(|g| g.delta)),
                ("max_delta", DataType::Float64) => f64s(Some(self.delta.max)),
                ("min_delta", DataType::Float64) => f64s(Some(self.delta.min)),
                ("stacks_buy", DataType::Int64) => i64s(count(|g| g.stacks_buy)),
                ("stacks_sell", DataType::Int64) => i64s(count(|g| g.stacks_sell)),
                (name, DataType::List(item))
                    if matches!(item.data_type(), DataType::Float64 | DataType::Int64) =>
                {
                    let v = match name {
                        "delta_at" => each(|g, k| g.delta_at[k]),
                        "imbalance_buy" => each(|g, k| f64::from(u8::from(g.imbalance_buy[k]))),
                        "imbalance_sell" => each(|g, k| f64::from(u8::from(g.imbalance_sell[k]))),
                        "stack_buy" => each(|g, k| f64::from(g.stack_buy[k])),
                        "stack_sell" => each(|g, k| f64::from(g.stack_sell[k])),
                        _ => continue,
                    };
                    listed(item, v)
                }
                _ => continue,
            };
        }
    }

    /// List column `col` at each of `prices`, each member's price merged to its row: the largest
    /// value any member states there.
    fn max_at<T: ArrowPrimitiveType>(
        &self,
        col: usize,
        (prices, row): (&[i128], Option<i128>),
    ) -> ArrayRef
    where
        T::Native: PartialOrd,
    {
        let mut best: Vec<Option<T::Native>> = vec![None; prices.len()];
        for m in &self.members {
            if m.column(col).is_null(0) {
                continue;
            }
            let held = m.column(col).as_list::<i32>().value(0);
            let held = held.as_primitive::<T>();
            for (price, value) in price_of(m).values().iter().zip(held.iter()) {
                let at = prices
                    .binary_search(&label(*price, row))
                    .expect("a price of the union");
                if let Some(v) = value
                    && best[at].is_none_or(|b| v > b)
                {
                    best[at] = Some(v);
                }
            }
        }
        let dtype = self.members[0].column(col).as_list::<i32>().value_type();
        Arc::new(PrimitiveArray::<T>::from_iter(best).with_data_type(dtype))
    }

    /// List column `col` at each of `prices`, each member's price merged to its row: the sum of
    /// what the members state there.
    fn sum_at<T: ArrowPrimitiveType>(
        &self,
        col: usize,
        (prices, row): (&[i128], Option<i128>),
    ) -> ArrayRef
    where
        T::Native: Add<Output = T::Native>,
    {
        let mut sum: Vec<Option<T::Native>> = vec![None; prices.len()];
        for m in &self.members {
            if m.column(col).is_null(0) {
                continue;
            }
            let held = m.column(col).as_list::<i32>().value(0);
            let held = held.as_primitive::<T>();
            for (price, value) in price_of(m).values().iter().zip(held.iter()) {
                let at = prices
                    .binary_search(&label(*price, row))
                    .expect("a price of the union");
                if let Some(v) = value {
                    sum[at] = Some(sum[at].map_or(v, |s| s + v));
                }
            }
        }
        let dtype = self.members[0].column(col).as_list::<i32>().value_type();
        Arc::new(PrimitiveArray::<T>::from_iter(sum).with_data_type(dtype))
    }

    /// Scalar column `col` summed over the members; null where none states it.
    fn total<T: ArrowPrimitiveType>(&self, col: usize) -> ArrayRef
    where
        T::Native: Add<Output = T::Native>,
    {
        let sum = (self.members.iter())
            .filter_map(|m| m.column(col).as_primitive::<T>().iter().next()?)
            .reduce(|a, b| a + b);
        Arc::new(PrimitiveArray::<T>::from_iter([sum]))
    }
}

/// Whether `schema`'s columns `sum` names can run ([`running`]): each one present an int or float.
///
/// # Errors
/// The first that is not: a list sums per price, which runs no single total.
pub fn runs(schema: &Schema, sum: &[String]) -> Result<(), String> {
    for name in sum {
        match schema.field_with_name(name).map(Field::data_type) {
            Ok(DataType::Float64 | DataType::Int64) | Err(_) => {}
            Ok(_) => {
                return Err(format!(
                    "`{name}` is no int or float: a running total is a scalar's"
                ));
            }
        }
    }
    Ok(())
}

/// `frames`, one item's folded rows ascending, each column `sum` names served as its running
/// total from the first frame stamped at or after `from` (seconds); a null adds nothing, a frame
/// before any value stays null, and a frame before `from` keeps its own.
///
/// # Errors
/// As [`runs`].
pub fn running(frames: &RecordBatch, sum: &[String], from: i64) -> Result<RecordBatch, String> {
    let schema = frames.schema();
    runs(&schema, sum)?;
    let skip = int(frames, "ts_utc")?
        .values()
        .partition_point(|&t| t < from);
    let columns = (schema.fields().iter().zip(frames.columns()))
        .map(|(field, column)| match field.data_type() {
            _ if !sum.contains(field.name()) => column.clone(),
            DataType::Float64 => run::<Float64Type>(column, skip),
            _ => run::<Int64Type>(column, skip),
        })
        .collect();
    RecordBatch::try_new(schema, columns).map_err(|e| e.to_string())
}

/// `column`'s running total from row `skip`, the rows before it as they are.
fn run<T: ArrowPrimitiveType>(column: &ArrayRef, skip: usize) -> ArrayRef
where
    T::Native: Add<Output = T::Native>,
{
    let mut total = None;
    let values = (column.as_primitive::<T>().iter().enumerate()).map(|(i, v)| {
        if i < skip {
            return v;
        }
        if let Some(v) = v {
            total = Some(total.map_or(v, |t| t + v));
        }
        total
    });
    Arc::new(PrimitiveArray::<T>::from_iter(values))
}

/// The kernel's stamp `field` (column `col`) of a frame carrying `read`'s values, which
/// leaves none of them out: the newest `knowable_utc`, `recorded` only if every one was,
/// `stated` if any was; `None` for any other column.
fn stamp(field: &Field, col: usize, read: &[&RecordBatch]) -> Option<ArrayRef> {
    let each = || read.iter().map(|m| m.column(col));
    Some(match (field.name().as_str(), field.data_type()) {
        ("knowable_utc", DataType::Int64) => {
            let newest = each().filter_map(|c| c.as_primitive::<Int64Type>().iter().next()?);
            Arc::new(Int64Array::from(vec![newest.max()]))
        }
        ("recorded", DataType::Boolean) => {
            let flags = each().filter_map(|c| c.as_boolean().iter().next()?);
            Arc::new(BooleanArray::from(vec![flags.reduce(|a, b| a && b)]))
        }
        ("stated", DataType::Boolean) => {
            let flags = each().filter_map(|c| c.as_boolean().iter().next()?);
            Arc::new(BooleanArray::from(vec![flags.reduce(|a, b| a || b)]))
        }
        _ => return None,
    })
}

/// The row height of a slice traded at `traded` (mantissas at `scale` places): the asked
/// row snapped to whole ticks of the lowest price's tick, as asked where no tick is known; none
/// asked, the tick, else the smallest gap; `None` with neither (one price, no tick). Where that
/// makes more than [`MOST_ROWS`] rows, the least 1, 2 or 5 × 10ⁿ ticks (where no tick is known,
/// 10⁻ˢᶜᵃˡᵉ) that makes no more.
fn row_of(figured: &Figured, traded: &[i128], scale: i8) -> Option<i128> {
    let scale = u32::try_from(scale).expect("a price's scale is positive");
    let mantissa = |mut d: Decimal| {
        d.rescale(scale);
        d.mantissa()
    };
    let lowest = Decimal::from_i128_with_scale(*traded.first()?, scale);
    let tick = (figured.tick)(lowest).map(mantissa);
    let row = match (mantissa(figured.row), tick) {
        (asked, Some(tick)) if asked > 0 => ((2 * asked + tick) / (2 * tick)).max(1) * tick,
        (asked, None) if asked > 0 => asked,
        (_, Some(tick)) => tick,
        (_, None) => traded.windows(2).map(|w| w[1] - w[0]).min()?,
    };
    let (lowest, highest) = (traded[0], traded[traded.len() - 1]);
    let fits = |row: i128| highest.div_euclid(row) - lowest.div_euclid(row) < MOST_ROWS;
    if fits(row) {
        return Some(row);
    }
    (0..)
        .flat_map(|n| [1, 2, 5].map(|k| k * 10_i128.pow(n) * tick.unwrap_or(1)))
        .find(|&wider| wider > row && fits(wider))
}

/// The low edge of `price`'s row of height `row`; `price` itself with no row.
fn label(price: i128, row: Option<i128>) -> i128 {
    row.map_or(price, |row| price.div_euclid(row) * row)
}

/// A one-row batch's list column `name` summed, a null adding nothing.
fn listed_sum(row: &RecordBatch, name: &str) -> f64 {
    let held = row.column_by_name(name).expect("checked").as_list::<i32>();
    if held.is_null(0) {
        return 0.0;
    }
    held.value(0)
        .as_primitive::<Float64Type>()
        .iter()
        .flatten()
        .sum()
}

/// A one-row null list column on `item`'s name, its items nullable as [`list`]'s.
fn null_list(item: &Arc<Field>) -> ArrayRef {
    let item = Arc::new(Field::new(item.name(), item.data_type().clone(), true));
    Arc::new(ListArray::new_null(item, 1))
}

/// A one-row list column of `values`, on `item`'s name; its items nullable whatever this row
/// holds, so every frame of a product has one schema.
fn list(item: &Arc<Field>, values: ArrayRef) -> ArrayRef {
    let item = Arc::new(Field::new(item.name(), values.data_type().clone(), true));
    let offsets = OffsetBuffer::from_lengths([values.len()]);
    Arc::new(ListArray::try_new(item, offsets, values, None).expect("a one-row list"))
}

fn int<'a>(batch: &'a RecordBatch, name: &str) -> Result<&'a Int64Array, String> {
    batch
        .column_by_name(name)
        .and_then(|c| c.as_primitive_opt::<Int64Type>())
        .ok_or_else(|| format!("a row needs an int `{name}`"))
}

/// A one-row batch's `price`.
fn price_of(row: &RecordBatch) -> Decimal128Array {
    row.column_by_name("price")
        .expect("checked")
        .as_list::<i32>()
        .value(0)
        .as_primitive::<Decimal128Type>()
        .clone()
}

/// A one-row `marks` batch's `price`.
fn scalar_price(row: &RecordBatch) -> i128 {
    (row.column_by_name("price")
        .expect("checked")
        .as_primitive::<Decimal128Type>())
    .value(0)
}

/// `rows` of `marks` carry a decimal `price` and a float `size`, an int `side` where declared.
fn check_marks(rows: &RecordBatch) -> Result<(), String> {
    let price = (rows.column_by_name("price"))
        .and_then(|c| c.as_primitive_opt::<Decimal128Type>())
        .ok_or("a marks row needs a decimal `price`")?;
    if price.null_count() > 0 {
        return Err("a marks row has a null `price`".to_owned());
    }
    (rows.column_by_name("size"))
        .and_then(|c| c.as_primitive_opt::<Float64Type>())
        .ok_or("a marks row needs a float `size`")?;
    if rows.column_by_name("side").is_some() {
        int(rows, "side")?;
    }
    Ok(())
}

/// `rows` of `cells` carry what the fold reads, each list null or as long as its row's `price`.
fn check_cells(rows: &RecordBatch) -> Result<(), String> {
    int(rows, "span_ms")?;
    let price = rows
        .column_by_name("price")
        .and_then(|c| c.as_list_opt::<i32>())
        .filter(|l| matches!(l.value_type(), DataType::Decimal128(..)))
        .ok_or("a cells row needs a `price` list of decimals")?;
    if price.null_count() > 0 {
        return Err("a cells row has a null `price`".to_owned());
    }
    for (field, column) in rows.schema().fields().iter().zip(rows.columns()) {
        let DataType::List(item) = field.data_type() else {
            continue;
        };
        if !matches!(
            item.data_type(),
            DataType::Float64 | DataType::Int64 | DataType::Decimal128(..)
        ) {
            return Err(format!(
                "`{}` is a list of a type the fold cannot take",
                field.name()
            ));
        }
        let held = column.as_list::<i32>();
        if (0..rows.num_rows())
            .any(|i| held.is_valid(i) && held.value_length(i) != price.value_length(i))
        {
            return Err(format!("`{}` and `price` differ in length", field.name()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use arrow::array::{Float64Builder, Int64Builder, ListBuilder, StringArray};
    use arrow::datatypes::Decimal128Type;
    use taji_brokerage::read::DEC;

    /// A base row: instant in ms, `step` (mantissa at 10 places), `(price, value, count)` cells.
    struct Row(i64, i128, Vec<(i128, f64, i64)>);

    /// `rows` as a batch with `ts_utc`, `ts_ms`, `span_ms`, `step`, `price`,
    /// `value`, `count` and the kernel's three.
    fn batch(rows: &[Row]) -> RecordBatch {
        let dec = |v: Vec<i128>| Decimal128Array::from(v).with_data_type(DEC);
        let mut price =
            ListBuilder::new(arrow::array::Decimal128Builder::new().with_data_type(DEC));
        let mut value = ListBuilder::new(Float64Builder::new());
        let mut count = ListBuilder::new(Int64Builder::new());
        for Row(_, _, cells) in rows {
            for (p, v, c) in cells {
                price.values().append_value(*p);
                value.values().append_value(*v);
                count.values().append_value(*c);
            }
            price.append(true);
            value.append(true);
            count.append(true);
        }
        let n = rows.len();
        let price = price.finish();
        let value = value.finish();
        let count = count.finish();
        let list = |a: &ListArray| {
            let item = Arc::new(Field::new("item", a.value_type(), false));
            ListArray::new(item, a.offsets().clone(), a.values().clone(), None)
        };
        let (price, value, count) = (list(&price), list(&value), list(&count));
        let schema = Schema::new(vec![
            Field::new("ts_utc", DataType::Int64, false),
            Field::new("ts_ms", DataType::Int64, false),
            Field::new("span_ms", DataType::Int64, false),
            Field::new("step", DEC, false),
            Field::new("price", price.data_type().clone(), false),
            Field::new("value", value.data_type().clone(), false),
            Field::new("count", count.data_type().clone(), false),
            Field::new("knowable_utc", DataType::Int64, false),
            Field::new("recorded", DataType::Boolean, false),
            Field::new("version", DataType::Utf8, false),
        ]);
        RecordBatch::try_new(
            Arc::new(schema),
            vec![
                Arc::new(Int64Array::from_iter_values(
                    rows.iter().map(|r| r.0.div_euclid(1000)),
                )),
                Arc::new(Int64Array::from_iter_values(rows.iter().map(|r| r.0))),
                Arc::new(Int64Array::from(vec![1000; n])),
                Arc::new(dec(rows.iter().map(|r| r.1).collect())),
                Arc::new(price),
                Arc::new(value),
                Arc::new(count),
                Arc::new(Int64Array::from_iter_values(
                    rows.iter().map(|r| r.0 / 1000 + 1),
                )),
                Arc::new(BooleanArray::from(vec![true; n])),
                Arc::new(StringArray::from(vec!["v"; n])),
            ],
        )
        .unwrap()
    }

    fn cells(frame: &RecordBatch, col: &str) -> Vec<f64> {
        let held = frame.column_by_name(col).unwrap().as_list::<i32>().value(0);
        held.as_primitive_opt::<Float64Type>().map_or_else(
            || {
                let ints = held.as_primitive::<Int64Type>();
                ints.iter().map(|v| v.unwrap() as f64).collect()
            },
            |f| f.iter().map(Option::unwrap).collect(),
        )
    }

    fn prices(frame: &RecordBatch) -> Vec<i128> {
        price_of(frame).values().to_vec()
    }

    fn at<T: ArrowPrimitiveType>(frame: &RecordBatch, col: &str) -> T::Native {
        frame
            .column_by_name(col)
            .unwrap()
            .as_primitive::<T>()
            .value(0)
    }

    fn forming(frame: &RecordBatch) -> bool {
        frame
            .column_by_name("forming")
            .unwrap()
            .as_boolean()
            .value(0)
    }

    const ONE: i128 = 10_000_000_000;

    fn every(every: i64, fold: Fold) -> Slice {
        Slice::new(Step {
            grid: Grid::Every(every),
            fold,
            sum: Arc::from([]),
            figures: None,
        })
    }

    /// A `cells` step summing `value` and `gap`.
    fn summing(grid: Grid) -> Slice {
        Slice::new(Step {
            grid,
            fold: Fold::Cells,
            sum: Arc::from(["value".to_owned(), "gap".to_owned()]),
            figures: None,
        })
    }

    /// A row's ms, `(price, value)` cells and `gap`.
    type Sized = (i64, Vec<(i128, Option<f64>)>, Option<i64>);

    /// `rows` with `ts_utc`, `ts_ms`, `span_ms`, `price`, `value`, `gap`.
    fn sized(rows: &[Sized]) -> RecordBatch {
        let mut price =
            ListBuilder::new(arrow::array::Decimal128Builder::new().with_data_type(DEC));
        let mut value = ListBuilder::new(Float64Builder::new());
        for (_, cells, _) in rows {
            for (p, v) in cells {
                price.values().append_value(*p);
                value.values().append_option(*v);
            }
            price.append(true);
            value.append(true);
        }
        let (price, value) = (price.finish(), value.finish());
        let schema = Schema::new(vec![
            Field::new("ts_utc", DataType::Int64, false),
            Field::new("ts_ms", DataType::Int64, false),
            Field::new("span_ms", DataType::Int64, false),
            Field::new("price", price.data_type().clone(), false),
            Field::new("value", value.data_type().clone(), false),
            Field::new("gap", DataType::Int64, true),
        ]);
        RecordBatch::try_new(
            Arc::new(schema),
            vec![
                Arc::new(Int64Array::from_iter_values(
                    rows.iter().map(|r| r.0.div_euclid(1000)),
                )),
                Arc::new(Int64Array::from_iter_values(rows.iter().map(|r| r.0))),
                Arc::new(Int64Array::from(vec![1000; rows.len()])),
                Arc::new(price),
                Arc::new(value),
                Arc::new(Int64Array::from_iter(rows.iter().map(|r| r.2))),
            ],
        )
        .unwrap()
    }

    fn values_at(frame: &RecordBatch, col: &str) -> Vec<Option<f64>> {
        let held = frame.column_by_name(col).unwrap().as_list::<i32>().value(0);
        held.as_primitive::<Float64Type>().iter().collect()
    }

    fn gap(frame: &RecordBatch) -> Option<i64> {
        let gap = frame
            .column_by_name("gap")
            .unwrap()
            .as_primitive::<Int64Type>();
        gap.is_valid(0).then(|| gap.value(0))
    }

    /// A summed column adds per price and over the slice, a null adding nothing, and the sum of
    /// a slice's 1-second sums is the sum of its rows.
    #[test]
    fn a_summed_column_adds_per_price_and_over_the_slice_by_its_rows_or_by_their_sums() {
        let (a, b, c) = (100 * ONE, 101 * ONE, 102 * ONE);
        // A frame's prices, their values and its gap: those closed, then the open one.
        for (case, rows, closed, open) in [
            (
                "a null in each column",
                sized(&[
                    (1_000, vec![(a, Some(1.0)), (b, None)], Some(2)),
                    (2_000, vec![(b, Some(3.0)), (c, None)], None),
                    (3_000, vec![(a, Some(4.0))], Some(1)),
                    (5_000, vec![(a, Some(2.0))], None),
                ]),
                vec![(vec![a, b, c], vec![Some(5.0), Some(3.0), None], Some(3))],
                (vec![a], vec![Some(2.0)], None),
            ),
            (
                "two rows in a second",
                sized(&[
                    (1_000, vec![(ONE, Some(1.0)), (2 * ONE, Some(2.0))], Some(1)),
                    (1_500, vec![(2 * ONE, Some(3.0))], None),
                    (2_000, vec![(ONE, None), (3 * ONE, Some(4.0))], Some(2)),
                    (4_200, vec![(3 * ONE, Some(5.0))], None),
                ]),
                vec![],
                (
                    vec![ONE, 2 * ONE, 3 * ONE],
                    vec![Some(1.0), Some(5.0), Some(9.0)],
                    Some(3),
                ),
            ),
        ] {
            let mut seconds = summing(Grid::Every(1000));
            let mut framed: Vec<RecordBatch> = seconds.take(&rows).unwrap().into_iter().collect();
            framed.extend(seconds.close());
            let sums = (framed.iter())
                .map(|frame| frame.project(&[0, 1, 2, 3, 4, 5]).unwrap())
                .collect();
            for (by, taken) in [("its rows", vec![rows]), ("their sums", sums)] {
                let read = |f: RecordBatch| (prices(&f), values_at(&f, "value"), gap(&f));
                let mut slice = summing(Grid::Every(5000));
                let ended: Vec<_> = (taken.iter())
                    .filter_map(|rows| slice.take(rows).unwrap())
                    .map(read)
                    .collect();
                assert_eq!(ended, closed, "{case}, by {by}");
                assert_eq!(slice.open().map(read).unwrap(), open, "{case}, by {by}");
            }
        }
    }

    /// A bar's or a span's slice starts and ends at its own, and a row none holds is in none.
    #[test]
    fn a_slice_of_bars_or_spans_ends_at_its_own_end_and_a_row_none_holds_is_in_none() {
        // Bars of a minute from 30 s; nothing before it counts.
        let bars = Grid::Bars {
            span_ms: 60_000,
            start: Arc::new(|ms| (ms >= 30_000).then(|| 30_000 + (ms - 30_000) / 60_000 * 60_000)),
        };
        // 13 s to 20 s is in no span.
        let bounds = |ms: i64| {
            [(0, 10_000), (10_000, 13_000), (20_000, 50_000)]
                .into_iter()
                .find(|&(start, end)| (start..end).contains(&ms))
        };
        let spans = Grid::Spans {
            bounds: Arc::new(bounds),
        };
        let one = |ms, value, gap| (ms, vec![(ONE, Some(value))], gap);
        // A frame's start (ms), span, value and gap: those closed, in order, then the open one.
        for (case, grid, rows, closed, open, end, late) in [
            (
                "bars",
                bars,
                vec![
                    one(10_000, 8.0, Some(8)),
                    one(30_000, 1.0, None),
                    one(80_000, 2.0, Some(1)),
                    one(95_000, 4.0, None),
                ],
                vec![(30_000, 60_000, vec![3.0], Some(1))],
                (90_000, 60_000, vec![4.0], None),
                150_000,
                vec![30_000],
            ),
            (
                "spans",
                spans,
                vec![
                    one(1_000, 1.0, None),
                    one(11_000, 1.0, None),
                    one(12_000, 2.0, None),
                    one(15_000, 8.0, None),
                    one(20_000, 4.0, None),
                    one(21_000, 2.0, None),
                    one(60_000, 8.0, None),
                ],
                vec![
                    (0, 10_000, vec![1.0], None),
                    (10_000, 3_000, vec![3.0], None),
                ],
                (20_000, 30_000, vec![6.0], None),
                50_000,
                vec![0, 10_000],
            ),
        ] {
            let read = |f: &RecordBatch| {
                let ms = |col| at::<Int64Type>(f, col);
                (ms("ts_ms"), ms("span_ms"), cells(f, "value"), gap(f))
            };
            let (mut slice, rows) = (summing(grid), sized(&rows));
            let ended = slice.take(&rows).unwrap().expect(case);
            let ended: Vec<_> = (0..ended.num_rows())
                .map(|i| read(&ended.slice(i, 1)))
                .collect();
            assert_eq!(ended, closed, "{case}");
            let now = slice.open().unwrap();
            assert_eq!(read(&now), open, "{case}");
            assert!(forming(&now), "{case}");
            assert_eq!(slice.end(), Some(end), "{case}");
            assert_eq!(slice.late(&rows).unwrap(), late, "{case}");
        }
    }

    #[test]
    fn a_slice_folds_the_max_per_price_over_the_union_and_closes_on_a_later_row() {
        let mut slice = every(5000, Fold::Cells);
        let rows = batch(&[
            Row(5_000, ONE, vec![(100 * ONE, 1.0, 1), (101 * ONE, 4.0, 9)]),
            Row(6_000, ONE, vec![(101 * ONE, 2.0, 5), (102 * ONE, 7.0, 2)]),
            Row(10_000, ONE, vec![(100 * ONE, 1.0, 1)]),
        ]);
        let closed = slice.take(&rows).unwrap().expect("the slice at 5 s closed");
        assert_eq!(closed.num_rows(), 1);
        assert!(!forming(&closed));
        assert_eq!(prices(&closed), [100 * ONE, 101 * ONE, 102 * ONE]);
        assert_eq!(cells(&closed, "value"), [1.0, 4.0, 7.0]);
        assert_eq!(cells(&closed, "count"), [1.0, 9.0, 2.0]);
        assert_eq!(at::<Int64Type>(&closed, "ts_utc"), 5);
        assert_eq!(at::<Int64Type>(&closed, "ts_ms"), 5000);
        assert_eq!(at::<Int64Type>(&closed, "span_ms"), 5000);
        assert_eq!(at::<Int64Type>(&closed, "knowable_utc"), 7);
        assert!(
            closed
                .column_by_name("recorded")
                .unwrap()
                .as_boolean()
                .value(0)
        );
        let open = slice.open().expect("the slice at 10 s is open");
        assert!(forming(&open));
        assert_eq!(at::<Int64Type>(&open, "ts_ms"), 10_000);
        let last = slice.close().expect("the open slice closes");
        assert!(!forming(&last));
        assert!(slice.open().is_none() && slice.close().is_none());
    }

    #[test]
    fn a_row_past_the_open_slice_or_on_another_step_closes_it() {
        let one = |ms, step, value| Row(ms, step, vec![(ONE, value, 1)]);
        // A frame's start (ms), step and values: those closed, in order, then the open one.
        let frame = |start: i64, step, value| (start, step, vec![value]);
        for (case, span, rows, with_ms, closed, open) in [
            (
                "several slices in one batch",
                1000,
                vec![
                    one(1_000, ONE, 1.0),
                    one(2_000, ONE, 2.0),
                    one(4_500, ONE, 3.0),
                    one(4_900, ONE, 5.0),
                ],
                true,
                vec![frame(1000, ONE, 1.0), frame(2000, ONE, 2.0)],
                frame(4000, ONE, 5.0),
            ),
            (
                "a millisecond either side of the grid",
                5000,
                vec![one(4_999, ONE, 1.0), one(5_000, ONE, 2.0)],
                true,
                vec![frame(0, ONE, 1.0)],
                frame(5000, ONE, 2.0),
            ),
            (
                "without ts_ms, a row sits at its second",
                2000,
                vec![one(3_000, ONE, 1.0), one(4_000, ONE, 2.0)],
                false,
                vec![frame(2000, ONE, 1.0)],
                frame(4000, ONE, 2.0),
            ),
            (
                "another step",
                5000,
                vec![one(1_000, ONE, 1.0), one(2_000, 2 * ONE, 9.0)],
                true,
                vec![frame(0, ONE, 1.0)],
                frame(0, 2 * ONE, 9.0),
            ),
        ] {
            let mut rows = batch(&rows);
            if !with_ms {
                rows = rows.project(&[0, 2, 3, 4, 5, 6, 7, 8, 9]).unwrap();
            }
            let framed = |frame: RecordBatch| {
                let start = at::<Int64Type>(&frame, "ts_utc") * 1000;
                let ts_ms = (frame.column_by_name("ts_ms"))
                    .map(|ms| ms.as_primitive::<Int64Type>().value(0));
                assert_eq!(ts_ms, with_ms.then_some(start), "{case}");
                let step = at::<Decimal128Type>(&frame, "step");
                (start, step, cells(&frame, "value"))
            };
            let mut slice = every(span, Fold::Cells);
            let frames = slice.take(&rows).unwrap().expect(case);
            let frames: Vec<_> = (0..frames.num_rows())
                .map(|i| framed(frames.slice(i, 1)))
                .collect();
            assert_eq!(frames, closed, "{case}");
            assert_eq!(slice.open().map(framed), Some(open), "{case}");
        }
    }

    #[test]
    fn a_cells_slice_holds_each_exact_price_once_however_often_a_member_is_taken() {
        let first = || Row(1_000, ONE, vec![(ONE, 3.0, 2), (2 * ONE, 1.0, 1)]);
        let second = || Row(2_000, ONE, vec![(ONE, 1.0, 1)]);
        let (a, b) = (100 * ONE + 1, 100 * ONE + 2);
        for (case, taken, at, value) in [
            (
                "each once",
                vec![first(), second()],
                [ONE, 2 * ONE],
                [3.0, 1.0],
            ),
            (
                "the first again",
                vec![first(), second(), first()],
                [ONE, 2 * ONE],
                [3.0, 1.0],
            ),
            (
                "prices a float could not tell apart",
                vec![Row(0, ONE, vec![(a, 1.0, 1), (b, 2.0, 1)])],
                [a, b],
                [1.0, 2.0],
            ),
        ] {
            let mut slice = every(5000, Fold::Cells);
            for row in taken {
                assert!(slice.take(&batch(&[row])).unwrap().is_none(), "{case}");
            }
            let open = slice.open().unwrap();
            assert_eq!(prices(&open), at, "{case}");
            assert_eq!(cells(&open, "value"), value, "{case}");
        }
    }

    #[test]
    fn a_row_before_the_open_slice_is_late_and_skipped() {
        let one = |ms, value| Row(ms, ONE, vec![(ONE, value, 1)]);
        let mut by_a_row = every(5000, Fold::Cells);
        by_a_row.take(&batch(&[one(6_000, 1.0)])).unwrap();
        let mut from_its_start = every(5000, Fold::Cells);
        from_its_start.open_from(10_000);
        for (case, mut slice, rows, late) in [
            ("opened by a row", by_a_row, vec![one(1_000, 8.0)], vec![0]),
            (
                "opened from its start",
                from_its_start,
                vec![
                    one(4_000, 8.0),
                    one(9_000, 8.0),
                    one(9_500, 8.0),
                    one(10_000, 1.0),
                ],
                vec![0, 5000],
            ),
        ] {
            let rows = batch(&rows);
            assert_eq!(slice.late(&rows).unwrap(), late, "{case}");
            assert!(slice.take(&rows).unwrap().is_none(), "{case}");
            assert_eq!(cells(&slice.open().unwrap(), "value"), [1.0], "{case}");
        }
    }

    #[test]
    fn slices_with_and_without_a_null_cell_close_in_one_take() {
        let good = batch(&[
            Row(0, ONE, vec![(ONE, 1.0, 1)]),
            Row(1_000, ONE, vec![(ONE, 2.0, 1)]),
            Row(2_000, ONE, vec![(ONE, 3.0, 1)]),
        ]);
        let value = Arc::new(ListArray::from_iter_primitive::<Float64Type, _, _>([
            Some(vec![None]),
            Some(vec![Some(2.0)]),
            Some(vec![Some(3.0)]),
        ])) as ArrayRef;
        let mut fields = good.schema().fields().to_vec();
        fields[5] = Arc::new(Field::new("value", value.data_type().clone(), false));
        let mut cols = good.columns().to_vec();
        cols[5] = value;
        let rows = RecordBatch::try_new(Arc::new(Schema::new(fields)), cols).unwrap();
        let mut slice = every(1000, Fold::Cells);
        let closed = slice.take(&rows).unwrap().expect("two slices closed");
        assert_eq!(closed.num_rows(), 2);
        assert_eq!(
            slice.open().unwrap().schema().fields()[5],
            closed.schema().fields()[5]
        );
    }

    #[test]
    fn a_row_the_fold_cannot_read_is_an_error_naming_the_column() {
        let mut slice = every(5000, Fold::Cells);
        let good = batch(&[Row(0, ONE, vec![(ONE, 1.0, 1)])]);
        let no_price = good.project(&[0, 1, 2]).unwrap();
        assert!(slice.take(&no_price).unwrap_err().contains("price"));
        let no_span = good.project(&[0, 1, 4]).unwrap();
        assert!(slice.take(&no_span).unwrap_err().contains("span_ms"));
        let no_ts = good.project(&[1, 2, 4]).unwrap();
        assert!(slice.take(&no_ts).unwrap_err().contains("ts_utc"));
        let mut cols = good.columns().to_vec();
        cols[5] = Arc::new(ListArray::from_iter_primitive::<Float64Type, _, _>([Some(
            vec![Some(1.0), Some(2.0)],
        )]));
        let long = RecordBatch::try_new(
            Arc::new(Schema::new(vec![
                Field::new("ts_utc", DataType::Int64, false),
                Field::new("ts_ms", DataType::Int64, false),
                Field::new("span_ms", DataType::Int64, false),
                Field::new("step", DEC, false),
                Field::new("price", good.column(4).data_type().clone(), false),
                Field::new("value", cols[5].data_type().clone(), false),
                Field::new("count", good.column(6).data_type().clone(), false),
                Field::new("knowable_utc", DataType::Int64, false),
                Field::new("recorded", DataType::Boolean, false),
                Field::new("version", DataType::Utf8, false),
            ])),
            cols,
        )
        .unwrap();
        assert!(slice.take(&long).unwrap_err().contains("differ in length"));
        assert!(slice.open().is_none());
    }

    /// `(ms, bid)` rows of a `values` product: `ts_utc`, `ts_ms`, `bid`.
    fn values(rows: &[(i64, f64)]) -> RecordBatch {
        let schema = Schema::new(vec![
            Field::new("ts_utc", DataType::Int64, false),
            Field::new("ts_ms", DataType::Int64, false),
            Field::new("bid", DataType::Float64, false),
        ]);
        RecordBatch::try_new(
            Arc::new(schema),
            vec![
                Arc::new(Int64Array::from_iter_values(
                    rows.iter().map(|r| r.0.div_euclid(1000)),
                )),
                Arc::new(Int64Array::from_iter_values(rows.iter().map(|r| r.0))),
                Arc::new(Float64Array::from_iter_values(rows.iter().map(|r| r.1))),
            ],
        )
        .unwrap()
    }

    #[test]
    fn a_last_slice_keeps_its_last_row_at_the_slice_start_and_the_newest_is_forming() {
        let mut slice = every(5000, Fold::Last);
        let closed = slice
            .take(&values(&[(5_300, 1.0), (6_700, 2.0), (10_200, 3.0)]))
            .unwrap()
            .expect("the slice at 5 s closed");
        assert_eq!(closed.num_rows(), 1);
        assert_eq!(at::<Float64Type>(&closed, "bid"), 2.0);
        assert_eq!(at::<Int64Type>(&closed, "ts_ms"), 5000);
        assert_eq!(at::<Int64Type>(&closed, "ts_utc"), 5);
        assert!(!forming(&closed));
        let open = slice.open().expect("the slice at 10 s is open");
        assert_eq!(at::<Float64Type>(&open, "bid"), 3.0);
        assert_eq!(at::<Int64Type>(&open, "ts_ms"), 10_000);
        assert!(forming(&open));
        assert!(!forming(&slice.close().unwrap()));
    }

    /// A second's sizes over a 5 s slice are their sum, not the last second's: a `values` step
    /// sums the columns it names (a null adding nothing), keeps the last row's others, and states
    /// the step as `span_ms`.
    #[test]
    fn a_last_slice_sums_its_summed_columns_and_spans_the_step() {
        let schema = Schema::new(vec![
            Field::new("ts_utc", DataType::Int64, false),
            Field::new("span_ms", DataType::Int64, false),
            Field::new("buy", DataType::Float64, true),
            Field::new("gap", DataType::Int64, true),
            Field::new("bid", DataType::Float64, false),
        ]);
        let rows = RecordBatch::try_new(
            Arc::new(schema),
            vec![
                Arc::new(Int64Array::from(vec![5, 6, 7, 10])),
                Arc::new(Int64Array::from(vec![1000; 4])),
                Arc::new(Float64Array::from(vec![
                    Some(1.0),
                    None,
                    Some(4.0),
                    Some(8.0),
                ])),
                Arc::new(Int64Array::from(vec![None, Some(2), Some(1), None])),
                Arc::new(Float64Array::from(vec![10.0, 11.0, 12.0, 13.0])),
            ],
        )
        .unwrap();
        let mut slice = Slice::new(Step {
            grid: Grid::Every(5000),
            fold: Fold::Last,
            sum: Arc::from(["buy".to_owned(), "gap".to_owned()]),
            figures: None,
        });
        let closed = slice.take(&rows).unwrap().expect("the slice at 5 s closed");
        assert_eq!(at::<Float64Type>(&closed, "buy"), 5.0);
        assert_eq!(at::<Int64Type>(&closed, "gap"), 3);
        assert_eq!(at::<Float64Type>(&closed, "bid"), 12.0);
        assert_eq!(at::<Int64Type>(&closed, "span_ms"), 5000);
        let open = slice.open().unwrap();
        assert_eq!(at::<Float64Type>(&open, "buy"), 8.0);
        assert_eq!(gap(&open), None);
        assert_eq!(at::<Int64Type>(&open, "span_ms"), 5000);
    }

    /// `(ms, price, size, side)` prints of a `marks` product, each with a `note` of its ms.
    fn prints(rows: &[(i64, i128, f64, Option<i64>)]) -> RecordBatch {
        let schema = Schema::new(vec![
            Field::new("ts_utc", DataType::Int64, false),
            Field::new("ts_ms", DataType::Int64, false),
            Field::new("price", DEC, false),
            Field::new("size", DataType::Float64, false),
            Field::new("side", DataType::Int64, true),
            Field::new("note", DataType::Utf8, false),
        ]);
        RecordBatch::try_new(
            Arc::new(schema),
            vec![
                Arc::new(Int64Array::from_iter_values(
                    rows.iter().map(|r| r.0.div_euclid(1000)),
                )),
                Arc::new(Int64Array::from_iter_values(rows.iter().map(|r| r.0))),
                Arc::new(
                    Decimal128Array::from_iter_values(rows.iter().map(|r| r.1)).with_data_type(DEC),
                ),
                Arc::new(Float64Array::from_iter_values(rows.iter().map(|r| r.2))),
                Arc::new(Int64Array::from_iter(rows.iter().map(|r| r.3))),
                Arc::new(StringArray::from_iter_values(
                    rows.iter().map(|r| r.0.to_string()),
                )),
            ],
        )
        .unwrap()
    }

    #[test]
    fn a_sum_slice_sums_size_per_price_and_side_and_is_never_open() {
        let mut slice = every(5000, Fold::Sum);
        let (a, b) = (100 * ONE, 101 * ONE);
        let closed = slice
            .take(&prints(&[
                (1_000, a, 2.0, Some(1)),
                (2_000, a, 3.0, Some(1)),
                (3_000, b, 1.0, Some(1)),
                (3_500, a, 4.0, Some(-1)),
                (4_000, a, 8.0, None),
                (5_000, a, 9.0, Some(1)),
            ]))
            .unwrap()
            .expect("the slice at 0 closed");
        assert_eq!(closed.num_rows(), 4);
        let col = |name: &str| closed.column_by_name(name).unwrap().clone();
        assert_eq!(
            col("price")
                .as_primitive::<Decimal128Type>()
                .values()
                .to_vec(),
            [a, a, a, b]
        );
        assert_eq!(
            col("side")
                .as_primitive::<Int64Type>()
                .iter()
                .collect::<Vec<_>>(),
            [None, Some(-1), Some(1), Some(1)]
        );
        assert_eq!(
            col("size").as_primitive::<Float64Type>().values().to_vec(),
            [8.0, 4.0, 5.0, 1.0]
        );
        assert_eq!(
            col("note").as_string::<i32>().iter().collect::<Vec<_>>(),
            [Some("4000"), Some("3500"), Some("2000"), Some("3000")]
        );
        assert_eq!(
            col("ts_ms").as_primitive::<Int64Type>().values().to_vec(),
            [0; 4]
        );
        assert!(!col("forming").as_boolean().value(0));
        assert!(slice.open().is_none());
        assert_eq!(slice.end(), Some(10_000));
        let last = slice.close().expect("the open slice closes");
        assert_eq!(at::<Float64Type>(&last, "size"), 9.0);
        assert_eq!(at::<Int64Type>(&last, "ts_ms"), 5000);
        assert!(slice.close().is_none());
        assert_eq!(slice.end(), None);
    }

    #[test]
    fn running_totals_a_series_summed_scalars_from_from_a_null_adding_nothing() {
        let frames = RecordBatch::try_new(
            Arc::new(Schema::new(vec![
                Field::new("ts_utc", DataType::Int64, false),
                Field::new("delta", DataType::Float64, true),
                Field::new("gap", DataType::Int64, true),
                Field::new("bid", DataType::Float64, true),
            ])),
            vec![
                Arc::new(Int64Array::from(vec![0, 60, 120, 180])),
                Arc::new(Float64Array::from(vec![
                    Some(9.0),
                    Some(2.0),
                    None,
                    Some(-5.0),
                ])),
                Arc::new(Int64Array::from(vec![None, None, Some(1), Some(2)])),
                Arc::new(Float64Array::from(vec![
                    Some(1.0),
                    Some(2.0),
                    Some(3.0),
                    Some(4.0),
                ])),
            ],
        )
        .unwrap();
        let sum = ["delta".to_owned(), "gap".to_owned()];
        let col = |frames: &RecordBatch, name: &str| -> Vec<Option<f64>> {
            let column =
                arrow::compute::cast(frames.column_by_name(name).unwrap(), &DataType::Float64);
            column
                .unwrap()
                .as_primitive::<Float64Type>()
                .iter()
                .collect()
        };
        let ran = running(&frames, &sum, 60).unwrap();
        assert_eq!(
            col(&ran, "delta"),
            [Some(9.0), Some(2.0), Some(2.0), Some(-3.0)]
        );
        assert_eq!(col(&ran, "gap"), [None, None, Some(1.0), Some(3.0)]);
        assert_eq!(col(&ran, "bid"), col(&frames, "bid"));
        let later = running(&frames.slice(2, 2), &sum, 120).unwrap();
        assert_eq!(col(&later, "delta"), [None, Some(-5.0)]);

        let listed = batch(&[Row(0, ONE, vec![(ONE, 1.0, 1)])]);
        assert_eq!(
            running(&listed, &["value".to_owned()], 0).unwrap_err(),
            "`value` is no int or float: a running total is a scalar's"
        );
    }

    /// `rows` with `column` appended.
    fn and(rows: &RecordBatch, name: &str, column: ArrayRef) -> RecordBatch {
        let mut fields = rows.schema().fields().to_vec();
        fields.push(Arc::new(Field::new(
            name,
            column.data_type().clone(),
            false,
        )));
        let mut columns = rows.columns().to_vec();
        columns.push(column);
        RecordBatch::try_new(Arc::new(Schema::new(fields)), columns).unwrap()
    }

    fn flag(frame: &RecordBatch, name: &str) -> Vec<bool> {
        let held = frame.column_by_name(name).unwrap().as_boolean();
        held.iter().map(Option::unwrap).collect()
    }

    /// The newest `knowable_utc`, `recorded` only if all were, `stated` if any was, over the
    /// members whose values the frame holds: every one of a `cells` slice, so one answered on the
    /// source's own time states it; a `marks` group's; a `values` slice's last, or all where it
    /// sums a column.
    #[test]
    fn a_frame_takes_the_stamps_of_the_members_it_reads() {
        let (a, b) = (100 * ONE, 101 * ONE);
        let flags = |flags: Vec<bool>| -> ArrayRef { Arc::new(BooleanArray::from(flags)) };
        let knowable = |at: Vec<i64>| -> ArrayRef { Arc::new(Int64Array::from(at)) };

        let rows = batch(&[
            Row(10_000, ONE, vec![(a, 9.0, 1)]),
            Row(50_000, ONE, vec![(b, 1.0, 1)]),
            Row(60_000, ONE, vec![(a, 1.0, 1)]),
        ]);
        let mut slice = every(60_000, Fold::Cells);
        let rows = and(&rows, "stated", flags(vec![true, false, false]));
        let cells_closed = slice.take(&rows).unwrap().unwrap();
        let cells_open = slice.open().unwrap();
        assert_eq!(cells(&cells_closed, "value"), [9.0, 1.0]);

        let rows = prints(&[
            (1_000, a, 2.0, Some(1)),
            (2_000, a, 3.0, Some(1)),
            (3_000, b, 1.0, Some(1)),
            (5_000, a, 9.0, Some(1)),
        ]);
        let rows = and(&rows, "knowable_utc", knowable(vec![9, 3, 4, 6]));
        let rows = and(&rows, "recorded", flags(vec![false, true, true, true]));
        let rows = and(&rows, "stated", flags(vec![true, false, false, false]));
        let groups = every(5000, Fold::Sum).take(&rows).unwrap().unwrap();
        assert_eq!(flag(&groups, "recorded"), [false, true]);

        let rows = values(&[(1_000, 1.0), (2_000, 2.0), (5_000, 3.0)]);
        let rows = and(&rows, "stated", flags(vec![true, false, false]));
        let rows = and(&rows, "knowable_utc", knowable(vec![4, 2, 5]));
        let last = |sum: &[&str]| {
            let mut slice = Slice::new(Step {
                grid: Grid::Every(5000),
                fold: Fold::Last,
                sum: sum.iter().map(|s| (*s).to_owned()).collect(),
                figures: None,
            });
            slice.take(&rows).unwrap().unwrap()
        };
        let (last_summed, last_alone) = (last(&["bid"]), last(&[]));
        assert_eq!(at::<Float64Type>(&last_summed, "bid"), 3.0);
        assert_eq!(at::<Float64Type>(&last_alone, "bid"), 2.0);

        for (case, frame, knowable, stated) in [
            ("a cells slice", cells_closed, vec![51], vec![true]),
            ("the next one, open", cells_open, vec![61], vec![false]),
            ("marks groups", groups, vec![9, 4], vec![true, false]),
            ("a values slice, summed", last_summed, vec![4], vec![true]),
            ("a values slice's last", last_alone, vec![2], vec![false]),
        ] {
            let at = frame.column_by_name("knowable_utc").unwrap();
            let at = at.as_primitive::<Int64Type>().values().to_vec();
            assert_eq!(at, knowable, "{case}");
            assert_eq!(flag(&frame, "stated"), stated, "{case}");
        }
    }

    /// A slice folds its members as they come, so it holds fewer than 512 and frames what
    /// they would frame held unfolded: max and sum compose.
    #[test]
    fn a_slice_of_two_thousand_rows_frames_what_they_frame_unfolded_and_takes_another() {
        let row = |i: i64| {
            let p = |k: i64| i128::from(k) * ONE;
            let half = |k: i64| (k as f64) * 0.5;
            Row(
                i * 10,
                ONE,
                vec![
                    (p(i % 7), half(i % 13), i % 5),
                    (p(20 + i * 3 % 11), half(i % 3), i % 9),
                ],
            )
        };
        let step = Step {
            grid: Grid::Every(60_000),
            fold: Fold::Cells,
            sum: Arc::from(["value".to_owned()]),
            figures: None,
        };
        let mut slice = Slice::new(step.clone());
        let rows: Vec<Row> = (0..2000).map(row).collect();
        assert!(slice.take(&batch(&rows)).unwrap().is_none());
        let unfolded = |n: i64| {
            let mut slice = Slice::new(step.clone());
            slice.start = Some(0);
            slice.members = (0..n).map(|i| batch(&[row(i)])).collect();
            slice.open().unwrap()
        };
        assert_eq!(slice.members.len(), 467);
        assert_eq!(slice.open().unwrap(), unfolded(2000));
        assert!(slice.take(&batch(&[row(2000)])).unwrap().is_none());
        assert_eq!(slice.open().unwrap(), unfolded(2001));
    }

    /// A footprint second: its ms and `(price, buy, sell)` cells, `value` their sum.
    type Second = (i64, Vec<(i128, f64, f64)>);

    /// The figure columns of the footprint and their types, lists by their item's.
    const FIGURES: [(&str, DataType, bool); 15] = [
        ("row", DEC, false),
        ("poc", DEC, false),
        ("vah", DEC, false),
        ("val", DEC, false),
        ("volume", DataType::Float64, false),
        ("delta", DataType::Float64, false),
        ("max_delta", DataType::Float64, false),
        ("min_delta", DataType::Float64, false),
        ("stacks_buy", DataType::Int64, false),
        ("stacks_sell", DataType::Int64, false),
        ("delta_at", DataType::Float64, true),
        ("imbalance_buy", DataType::Int64, true),
        ("imbalance_sell", DataType::Int64, true),
        ("stack_buy", DataType::Int64, true),
        ("stack_sell", DataType::Int64, true),
    ];

    /// `rows` as a footprint's base rows: `ts_utc`, `ts_ms`, `span_ms`, the lists `price`,
    /// `value`, `buy`, `sell`, and every figure column, null.
    fn footprint(rows: &[Second]) -> RecordBatch {
        let mut price =
            ListBuilder::new(arrow::array::Decimal128Builder::new().with_data_type(DEC));
        let mut sides: [ListBuilder<Float64Builder>; 3] =
            std::array::from_fn(|_| ListBuilder::new(Float64Builder::new()));
        for (_, cells) in rows {
            for &(p, b, s) in cells {
                price.values().append_value(p);
                for (side, v) in sides.iter_mut().zip([b + s, b, s]) {
                    side.values().append_value(v);
                }
            }
            price.append(true);
            sides.iter_mut().for_each(|side| side.append(true));
        }
        let n = rows.len();
        let int = |v: Vec<i64>| Arc::new(Int64Array::from(v)) as ArrayRef;
        let mut columns = vec![
            int(rows.iter().map(|r| r.0.div_euclid(1000)).collect()),
            int(rows.iter().map(|r| r.0).collect()),
            int(vec![1000; n]),
            Arc::new(price.finish()) as ArrayRef,
        ];
        columns.extend(sides.iter_mut().map(|s| Arc::new(s.finish()) as ArrayRef));
        for (_, dtype, listed) in &FIGURES {
            columns.push(if *listed {
                let item = Arc::new(Field::new("item", dtype.clone(), true));
                Arc::new(ListArray::new_null(item, n))
            } else {
                arrow::array::new_null_array(dtype, n)
            });
        }
        let names = [
            "ts_utc", "ts_ms", "span_ms", "price", "value", "buy", "sell",
        ];
        let names = names.into_iter().chain(FIGURES.iter().map(|f| f.0));
        let fields: Vec<Field> = (names.zip(&columns))
            .enumerate()
            .map(|(i, (name, c))| Field::new(name, c.data_type().clone(), i > 2))
            .collect();
        RecordBatch::try_new(Arc::new(Schema::new(fields)), columns).unwrap()
    }

    /// A minute's footprint slice, summing its three lists, its figures at `row` over `tick`.
    fn figured(figures: Option<(&str, Option<&str>)>) -> Slice {
        let figures = figures.map(|(row, tick)| {
            let tick: Option<Decimal> = tick.map(|t| t.parse().unwrap());
            Figured {
                row: row.parse().unwrap(),
                tick: Arc::new(move |_| tick),
                imbalance: 3.0,
                imbalance_min: 0.0,
                stack: 3,
            }
        });
        Slice::new(Step {
            grid: Grid::Every(60_000),
            fold: Fold::Cells,
            sum: ["value", "buy", "sell"].map(str::to_owned).into(),
            figures,
        })
    }

    /// A price's mantissa at 10 places.
    fn px(price: &str) -> i128 {
        let mut price: Decimal = price.parse().unwrap();
        price.rescale(10);
        price.mantissa()
    }

    fn price_at(frame: &RecordBatch, col: &str) -> Option<i128> {
        let held = frame
            .column_by_name(col)
            .unwrap()
            .as_primitive::<Decimal128Type>();
        held.is_valid(0).then(|| held.value(0))
    }

    fn float(frame: &RecordBatch, col: &str) -> Option<f64> {
        let held = frame
            .column_by_name(col)
            .unwrap()
            .as_primitive::<Float64Type>();
        held.is_valid(0).then(|| held.value(0))
    }

    fn ints(frame: &RecordBatch, col: &str) -> Vec<i64> {
        let held = frame.column_by_name(col).unwrap().as_list::<i32>().value(0);
        held.as_primitive::<Int64Type>()
            .iter()
            .map(Option::unwrap)
            .collect()
    }

    #[test]
    fn a_bar_of_seconds_serves_its_poc_value_area_and_delta() {
        let mut slice = figured(Some(("0", Some("0.01"))));
        slice
            .take(&footprint(&[
                (0, vec![(px("100.00"), 1.0, 2.0), (px("100.02"), 3.0, 0.0)]),
                (
                    1_000,
                    vec![(px("100.01"), 3.0, 1.0), (px("100.02"), 3.0, 4.0)],
                ),
                (
                    2_000,
                    vec![(px("100.03"), 0.0, 1.0), (px("100.04"), 2.0, 0.0)],
                ),
            ]))
            .unwrap();
        let open = slice.open().unwrap();
        let rows = ["100.00", "100.01", "100.02", "100.03", "100.04"].map(px);
        assert_eq!(prices(&open), rows);
        assert_eq!(price_at(&open, "row"), Some(px("0.01")));
        // Values 3, 4, 10, 1, 2: 70% of 20 is 14, the POC's 10 and the 4 below it.
        assert_eq!(price_at(&open, "poc"), Some(px("100.02")));
        assert_eq!(price_at(&open, "val"), Some(px("100.01")));
        assert_eq!(price_at(&open, "vah"), Some(px("100.02")));
        assert_eq!(float(&open, "volume"), Some(20.0));
        assert_eq!(float(&open, "delta"), Some(4.0));
        let delta_at = [-1.0, 2.0, 2.0, -1.0, 2.0].map(Some);
        assert_eq!(values_at(&open, "delta_at"), delta_at);
        // The mean cell is 2: row 2's buy 6 over row 1's sell 1, and its sell 4 over row 3's buy 0.
        assert_eq!(ints(&open, "imbalance_buy"), [0, 0, 1, 0, 0]);
        assert_eq!(ints(&open, "imbalance_sell"), [0, 0, 1, 0, 0]);
        assert_eq!(ints(&open, "stack_buy"), [0; 5]);
        assert_eq!(at::<Int64Type>(&open, "stacks_buy"), 0);
        assert_eq!(float(&open, "max_delta"), Some(4.0));
        assert_eq!(float(&open, "min_delta"), Some(0.0));
    }

    /// The asked step snapped to whole ticks, else the tick, else the smallest gap between two
    /// prices; where that makes more than 1,000 rows, the least 1, 2 or 5 × 10ⁿ ticks that does not.
    #[test]
    fn a_footprint_row_snaps_to_the_tick_and_widens_past_a_thousand_rows() {
        let quarters = vec![
            ("100.00", 1.0, 0.0),
            ("100.25", 2.0, 0.0),
            ("100.50", 0.0, 1.0),
            ("100.75", 0.0, 2.0),
            ("101.00", 4.0, 4.0),
        ];
        // Traded and served rows are `(price, buy, sell)`, then the figures at a price.
        for (case, asked, tick, traded, row, served, figures) in [
            (
                "0.6 asked is 2.4 ticks: two",
                "0.6",
                Some("0.25"),
                quarters.clone(),
                Some("0.5"),
                vec![
                    ("100.0", 3.0, 0.0),
                    ("100.5", 0.0, 3.0),
                    ("101.0", 4.0, 4.0),
                ],
                vec![],
            ),
            (
                "under a tick asked: one",
                "0.1",
                Some("0.25"),
                quarters.clone(),
                Some("0.25"),
                quarters,
                vec![],
            ),
            (
                "no tick: the smallest gap",
                "0",
                None,
                vec![("10.0", 1.0, 1.0), ("10.5", 2.0, 0.0), ("12.0", 0.0, 3.0)],
                Some("0.5"),
                vec![("10.0", 1.0, 1.0), ("10.5", 2.0, 0.0), ("12.0", 0.0, 3.0)],
                vec![("poc", "12.0")],
            ),
            (
                "no tick and one price: no row",
                "0",
                None,
                vec![("7", 1.0, 1.0)],
                None,
                vec![("7", 1.0, 1.0)],
                vec![("poc", "7"), ("val", "7"), ("vah", "7")],
            ),
            (
                "a coin's 300,000 gaps of a cent: 5",
                "0",
                None,
                vec![
                    ("60000.00", 1.0, 0.0),
                    ("60000.01", 2.0, 0.0),
                    ("63000.00", 0.0, 4.0),
                ],
                Some("5"),
                vec![("60000", 3.0, 0.0), ("63000", 0.0, 4.0)],
                vec![],
            ),
            (
                "ZN's 1,216 ticks of 1/64: two, never 0.02, which no price of it sits on",
                "0",
                Some("0.015625"),
                vec![("110", 1.0, 0.0), ("129", 0.0, 1.0)],
                Some("0.03125"),
                vec![("110", 1.0, 0.0), ("129", 0.0, 1.0)],
                vec![],
            ),
        ] {
            let traded = (traded.into_iter())
                .map(|(price, buy, sell)| (px(price), buy, sell))
                .collect();
            let mut slice = figured(Some((asked, tick)));
            slice.take(&footprint(&[(0, traded)])).unwrap();
            let open = slice.open().unwrap();
            assert_eq!(price_at(&open, "row"), row.map(px), "{case}");
            let at: Vec<i128> = served.iter().map(|r| px(r.0)).collect();
            assert_eq!(prices(&open), at, "{case}");
            let each = |f: fn(&(&str, f64, f64)) -> f64| -> Vec<Option<f64>> {
                served.iter().map(|r| Some(f(r))).collect()
            };
            assert_eq!(values_at(&open, "buy"), each(|r| r.1), "{case}");
            assert_eq!(values_at(&open, "sell"), each(|r| r.2), "{case}");
            assert_eq!(values_at(&open, "delta_at"), each(|r| r.1 - r.2), "{case}");
            for (figure, price) in figures {
                assert_eq!(price_at(&open, figure), Some(px(price)), "{case}: {figure}");
            }
            if row.is_none() {
                assert_eq!(ints(&open, "imbalance_buy"), [0], "{case}");
            }
        }
    }

    /// Past 512 rows the members are one folded row, its figure lists null: the extremes are the
    /// slice's own state, and the lists are figured off what it folded.
    #[test]
    fn past_512_rows_the_deltas_are_the_running_extremes_and_each_prices_own() {
        let (at, up) = (px("100"), px("100.01"));
        let both = vec![(at, 1.0, 0.0), (up, 0.0, 1.0)];
        for (case, first, then, [delta, max, min], buy, delta_at) in [
            (
                "bought, then sold",
                vec![(at, 1.0, 0.0)],
                vec![(at, 0.0, 2.0)],
                [-300.0, 300.0, -300.0],
                vec![300.0],
                vec![-300.0],
            ),
            (
                "a price for each side",
                both.clone(),
                both,
                [0.0; 3],
                vec![600.0, 0.0],
                vec![600.0, -600.0],
            ),
        ] {
            let second = |i: i64| (i * 10, (if i < 300 { &first } else { &then }).clone());
            let seconds: Vec<Second> = (0..600).map(second).collect();
            let mut slice = figured(Some(("0", Some("0.01"))));
            slice.take(&footprint(&seconds)).unwrap();
            let folded = slice.members[0].column_by_name("delta_at").unwrap();
            assert!(folded.is_null(0), "{case}");
            let open = slice.open().unwrap();
            assert_eq!(float(&open, "delta"), Some(delta), "{case}");
            assert_eq!(float(&open, "max_delta"), Some(max), "{case}");
            assert_eq!(float(&open, "min_delta"), Some(min), "{case}");
            assert_eq!(cells(&open, "buy"), buy, "{case}");
            assert_eq!(cells(&open, "delta_at"), delta_at, "{case}");
            let closed = slice
                .take(&footprint(&[(60_000, vec![(at, 0.0, 1.0)])]))
                .unwrap()
                .expect("the minute at 0 closed");
            assert_eq!(float(&closed, "max_delta"), Some(max), "{case}");
            let open = slice.open().unwrap();
            assert_eq!(float(&open, "max_delta"), Some(0.0), "{case}");
            assert_eq!(float(&open, "min_delta"), Some(-1.0), "{case}");
        }
    }

    #[test]
    fn a_step_without_figures_frames_as_before() {
        let mut slice = figured(None);
        slice
            .take(&footprint(&[
                (0, vec![(px("100.00"), 1.0, 2.0)]),
                (
                    1_000,
                    vec![(px("100.00"), 3.0, 0.0), (px("100.25"), 0.0, 1.0)],
                ),
            ]))
            .unwrap();
        let open = slice.open().unwrap();
        assert_eq!(prices(&open), ["100.00", "100.25"].map(px));
        assert_eq!(values_at(&open, "buy"), [Some(4.0), Some(0.0)]);
        for (figure, _, _) in &FIGURES {
            assert!(open.column_by_name(figure).unwrap().is_null(0), "{figure}");
        }
    }

    /// A list column stated on some members and null on others (`count` of non-nullable items,
    /// null on odd rows, whose prices the even rows never trade) folds past 512 rows.
    #[test]
    fn a_list_column_stated_on_some_members_folds() {
        let rows: Vec<Row> = (0..600)
            .map(|i| Row(i * 10, ONE, vec![(i128::from(i % 2) * ONE, 1.0, 1)]))
            .collect();
        let rows = batch(&rows);
        let count = rows.column_by_name("count").unwrap().as_list::<i32>();
        let odd = arrow::buffer::NullBuffer::from_iter((0..600).map(|i| i % 2 == 0));
        let (item, offsets, values, _) = count.clone().into_parts();
        let count: ArrayRef = Arc::new(ListArray::new(item, offsets, values, Some(odd)));
        let mut fields = rows.schema().fields().to_vec();
        let at = rows.schema().index_of("count").unwrap();
        fields[at] = Arc::new(Field::new("count", count.data_type().clone(), true));
        let mut columns = rows.columns().to_vec();
        columns[at] = count;
        let rows = RecordBatch::try_new(Arc::new(Schema::new(fields)), columns).unwrap();
        let mut slice = every(60_000, Fold::Cells);
        assert!(slice.take(&rows).unwrap().is_none());
        let open = slice.open().unwrap();
        assert_eq!(prices(&open), [0, ONE]);
        let held = open
            .column_by_name("count")
            .unwrap()
            .as_list::<i32>()
            .value(0);
        let held: Vec<Option<i64>> = held.as_primitive::<Int64Type>().iter().collect();
        assert_eq!(held, [Some(1), None]);
        assert!(slice.take(&rows.slice(599, 1)).is_ok());
    }
}
