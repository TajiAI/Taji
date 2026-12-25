//! Events from a product's rows: `earnings`, `economic`, `statistics` or a
//! plugin's registered product, read as of the study's end (C4) and kept
//! where `where` holds. A row is knowable at its `knowable_utc`, a tick row
//! (`statistics`) at its `ts_init` (correction 5), an earnings report from
//! before the open at that open ([`before_open`]), and enters by
//! [`stat::entry`]. `economic` is not stored, so it is paged live,
//! [`economic::MAX_DAYS`] New York days a read, once for every symbol: its
//! rows name none. A rank study's events are a stored ranked table's top rows,
//! the table computed and ranked again as of each period's first session open
//! ([`periods`], [`picks`]).

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use arrow::array::{Array, AsArray, BooleanArray, RecordBatch};
use arrow::datatypes::{DataType, Date32Type, Float64Type, TimestampMicrosecondType};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use taji_brokerage::calendar::{self, SessionCalendar};
use taji_brokerage::read::Lane as ReadLane;
use taji_brokerage::read::open_end;
use taji_brokerage::reference::{Caev, before_open};
use taji_brokerage::{DataProduct, Get, Policy, ProviderId, Subject};
use taji_trading::hub::sources::economic;
use taji_trading::hub::store::knowable;
use taji_trading::hub::{HistoryPlane, MAX_LIMIT};

use super::card::Gap;
use super::run::{self, Context, Plan};
use super::{Each, Events, FeatureOf, Hit, Level, Listed, Ranked, Spec, Threshold, Timing, stat};
use crate::data::SubscriptionKey;
use crate::desks_dir::TABLES;
use crate::table::{self, Table, Universe};
use crate::watches::Unread;

/// A product's rows for one read; the study's own reads always carry `at`.
pub type ReadRows<'a> = dyn Fn(&Get) -> Result<Vec<Served>, Unread> + 'a;

/// One column's test in a `where`: every test set must hold, and a null
/// cell holds none.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Compare {
    /// Equal to this string, number or boolean.
    #[serde(default)]
    pub eq: Option<Equals>,
    /// A number above this.
    #[serde(default)]
    pub above: Option<f64>,
    /// A number below this.
    #[serde(default)]
    pub below: Option<f64>,
    /// Within `within` of the latest row's value's size, of its sign: the
    /// latest of the rows the other tests pass,
    /// the symbol's own unless the rows name none.
    #[serde(default)]
    pub like_latest: Option<LikeLatest>,
    /// Equal to the latest row's cell, that row picked as for `like_latest`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub eq_latest: bool,
}

/// A value `eq` compares a cell with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Equals {
    Text(String),
    Num(f64),
    Bool(bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LikeLatest {
    /// A fraction of the latest value's size: 0.2 is within 20%.
    pub within: f64,
}

/// The product `word` names, where its rows can be events.
///
/// # Errors
/// Any other word.
pub fn product(word: &str) -> Result<DataProduct, String> {
    // `economic` is a core product the listing leaves out.
    let economic = (word == DataProduct::Economic.wire()).then_some(DataProduct::Economic);
    match economic.or_else(|| DataProduct::of_wire(word)) {
        Some(
            p @ (DataProduct::Earnings
            | DataProduct::Economic
            | DataProduct::Statistics
            | DataProduct::Registered(_)),
        ) => Ok(p),
        _ => Err(format!(
            "events come from earnings, economic, statistics or a plugin's product, not {word}"
        )),
    }
}

/// One row as an event.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// UTC seconds, a report's from before the open its day's open.
    pub knowable: i64,
    /// An earnings row's report day (UTC midnight) and its `timing`, where
    /// it states bmo or amc.
    pub report: Option<(i64, Timing)>,
    /// The threshold column's value.
    pub threshold: Option<f64>,
    /// The `touches` level column's value.
    pub level: Option<f64>,
    /// Its time is the source's own (a plugin product's kernel column
    /// `stated`); a row without the column is not.
    pub stated: bool,
    /// Who served it.
    pub provider: Option<ProviderId>,
    /// Each `where` and `column` feature's cell.
    cells: HashMap<String, Option<Cell>>,
}

impl Row {
    /// `column`'s number, NaN where null or no number: a `column` feature's.
    #[must_use]
    pub fn figure(&self, column: &str) -> f64 {
        match self.cells.get(column) {
            Some(Some(Cell::Num(x))) => *x,
            _ => f64::NAN,
        }
    }
}

/// One cell of a product's row, as `where` tests it.
#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    Num(f64),
    Text(String),
    Bool(bool),
}

/// The `economic` rows every symbol shares, read once, a page at a time
/// while `going`; `None` for any other events.
pub fn shared(
    spec: &Spec,
    plan: &Plan,
    cx: &Context,
    going: &dyn Fn() -> bool,
) -> Option<Result<Vec<Row>, Unread>> {
    (plan.product == Some(DataProduct::Economic)).then(|| read(spec, plan, None, cx, going))
}

/// `symbol`'s event rows: `shared`'s where the rows name no symbol, else
/// its own read; none for trigger or list events.
///
/// # Errors
/// The read's refusal, or a column the spec names that the rows lack.
pub fn rows(
    spec: &Spec,
    plan: &Plan,
    symbol: &Subject,
    shared: Option<&Result<Vec<Row>, Unread>>,
    cx: &Context,
) -> Result<Vec<Row>, Unread> {
    match (plan.product, shared) {
        (None, _) => Ok(Vec::new()),
        (Some(_), Some(shared)) => shared.clone(),
        (Some(_), None) => read(spec, plan, Some(symbol), cx, &|| true),
    }
}

fn read(
    spec: &Spec,
    plan: &Plan,
    symbol: Option<&Subject>,
    cx: &Context,
    going: &dyn Fn() -> bool,
) -> Result<Vec<Row>, Unread> {
    let (Some(product), Events::Product { filter, .. }) = (plan.product, &spec.events) else {
        return Ok(Vec::new());
    };
    let get = |from: i64, to: i64| Get {
        from: Some(from),
        at: Some(plan.to),
        limit: (product != DataProduct::Economic).then_some(MAX_LIMIT),
        ..Get::new(product, symbol.into_iter().cloned().collect(), to)
    };
    let parts = if product == DataProduct::Economic {
        windowed(plan.from, plan.to, MONTH, going, |from, to| {
            (cx.rows)(&get(from, to))
        })?
    } else {
        (cx.rows)(&get(plan.from, plan.to))?
    };
    Ok(select(decode(product, &parts, spec, plan.to)?, filter))
}

/// 30 days, a read's window: it holds at most 31 New York midnights across a
/// clock change, [`economic::MAX_DAYS`].
const MONTH: i64 = (economic::MAX_DAYS - 1) * 86_400;

/// `read`'s rows over `[from, to)`, `step` seconds a read, while `going`.
fn windowed(
    mut from: i64,
    to: i64,
    step: i64,
    going: &dyn Fn() -> bool,
    read: impl Fn(i64, i64) -> Result<Vec<Served>, Unread>,
) -> Result<Vec<Served>, Unread> {
    let mut parts = Vec::new();
    while from < to {
        if !going() {
            return Err(run::CANCELLED.to_owned().into());
        }
        let end = (from + step).min(to);
        parts.extend(read(from, end)?);
        from = end;
    }
    Ok(parts)
}

/// `column` on `symbol` at each of `ends`, as an alert on it reads it live
/// ([`crate::indicators::ProductRows::as_of`]): the newest row knowable by
/// each end. The rows are those stamped from `from` through the last end,
/// read as of it (C4), [`windowed`], each read at most [`MAX_LIMIT`] rows:
/// a month a read, a tape column's (`tape=1s`, a row a second at most)
/// [`MAX_LIMIT`] seconds.
///
/// # Errors
/// The column's check, or the read's refusal.
pub fn column(
    column: &taji_pane_layout::ProductColumn,
    symbol: &Subject,
    from: i64,
    ends: &[i64],
    rows: &ReadRows,
) -> Result<Vec<f64>, String> {
    use crate::indicators::{ProductRows, of_stat, product_column, query_words, stat_word, taped};
    let Some(&to) = ends.last() else {
        return Ok(Vec::new());
    };
    let (pick, words) = product_column(column)?;
    let product =
        DataProduct::of_wire(&column.name).ok_or_else(|| format!("no product {}", column.name))?;
    let mut words = query_words(&words);
    let stat = stat_word(product, &mut words);
    let step = if taped(&words) {
        MAX_LIMIT as i64
    } else {
        MONTH
    };
    let parts = windowed(from, open_end(to), step, &|| true, |from, end| {
        rows(&Get {
            from: Some(from),
            at: Some(to),
            limit: Some(MAX_LIMIT),
            words: words.clone(),
            ..Get::new(product, vec![symbol.clone()], end)
        })
    })?;
    let batches = parts.into_iter().map(|part| part.batch).collect();
    let rows = ProductRows::of(&of_stat(batches, stat)?, &pick.columns)?;
    Ok(ends.iter().map(|&end| pick.one(rows.as_of(end))).collect())
}

/// One part of a read: who served it, and its rows.
#[derive(Debug, Clone)]
pub struct Served {
    pub provider: Option<ProviderId>,
    pub batch: RecordBatch,
}

/// A test's rows, served by no provider.
#[cfg(test)]
impl From<RecordBatch> for Served {
    fn from(batch: RecordBatch) -> Self {
        Self {
            provider: None,
            batch,
        }
    }
}

/// `hub`'s parts for a read, on `Lane::Bulk` (correction 2), a refusal
/// naming the providers tried. A part the limit cut is refused: rows past it
/// would be missing unseen. A part of exactly the limit that says it was not
/// cut is whole. An ask naming its own limit under [`MAX_LIMIT`] asked for its
/// first rows, so the cut is its answer.
pub fn hub_served(
    hub: &dyn HistoryPlane,
    now: i64,
) -> impl Fn(&Get) -> Result<Vec<Served>, Unread> + '_ {
    move |g| {
        let policy = Policy {
            lane: ReadLane::Bulk,
            ..Policy::default()
        };
        let answer = crate::wire::data::answer(g, &policy, hub, now)
            .map_err(|refused| Unread::refused(&refused, g.product.wire()))?;
        let own_limit = g.limit.is_some_and(|limit| limit < MAX_LIMIT);
        if !own_limit && answer.parts.iter().any(|part| part.clamped) {
            return Err(format!(
                "{} holds more than {MAX_LIMIT} rows in one read: narrow from_utc and to_utc",
                g.product.wire()
            )
            .into());
        }
        Ok((answer.parts.into_iter())
            .filter_map(|part| {
                Some(Served {
                    provider: part.provider,
                    batch: part.rows.batch()?.clone(),
                })
            })
            .collect())
    }
}

/// Quotes a tail asks for: more than one, so a crossed or zero newest quote
/// leaves an older one [`quoted`] keeps.
pub const QUOTE_TAIL: usize = 5;

/// The newest [`QUOTE_TAIL`] quotes at or before `to` on `symbol`, oldest
/// first: a tail, its limit carried to the vendor. The hub never buys on a
/// read, so a metered provider's answers `fetch_first`, unbilled.
#[must_use]
pub fn quote_ask(symbol: &Subject, to: i64) -> Get {
    Get {
        limit: Some(QUOTE_TAIL),
        ..Get::new(DataProduct::Quotes, vec![symbol.clone()], to)
    }
}

/// Each split in `parts`: its ex-date's New York midnight and `ratio_from ÷
/// ratio_to`, an ex-date taken once however many providers state it.
#[must_use]
pub fn splits(parts: &[Served]) -> Vec<(i64, f64)> {
    let mut by_day = BTreeMap::new();
    for part in parts {
        let batch = &part.batch;
        let product = DataProduct::CorporateActions;
        let (Ok(caevs), Ok(from), Ok(to)) = (
            cells(batch, "caev", product),
            cells(batch, "ratio_from", product),
            cells(batch, "ratio_to", product),
        ) else {
            continue;
        };
        let Some(ex) =
            (batch.column_by_name("ex_date")).and_then(|c| c.as_primitive_opt::<Date32Type>())
        else {
            continue;
        };
        for i in 0..batch.num_rows() {
            let split = matches!(&caevs[i], Some(Cell::Text(word))
                if matches!(Caev::of_word(word), Some(Caev::Splf | Caev::Splr)));
            let midnight = (ex.is_valid(i))
                .then(|| {
                    jiff::civil::date(1970, 1, 1).checked_add(jiff::Span::new().days(ex.value(i)))
                })
                .and_then(Result::ok)
                .and_then(|day| day.in_tz("America/New_York").ok())
                .map(|at| at.timestamp().as_second());
            if let (true, Some(midnight), Some(Cell::Num(from)), Some(Cell::Num(to))) =
                (split, midnight, &from[i], &to[i])
                && *from > 0.0
                && *to > 0.0
            {
                by_day.entry(midnight).or_insert(from / to);
            }
        }
    }
    by_day.into_iter().collect()
}

/// A price quoted at `at` on the split-adjusted bars' basis: the product of
/// every split's factor ex after it. A 1-to-4 forward split shows a bar of
/// 400 before it as 100, so a price before it is multiplied by 1/4.
#[must_use]
pub fn split_basis(splits: &[(i64, f64)], at: i64) -> f64 {
    (splits.iter())
        .filter(|&&(ex, _)| ex > at)
        .map(|&(_, factor)| factor)
        .product()
}

/// The spread of `parts`' last row with `0 < bid <= ask`, and who served it.
#[must_use]
pub fn quoted(parts: &[Served]) -> Option<(super::QuotedSpread, Option<ProviderId>)> {
    parts.iter().rev().find_map(|part| {
        let column = |name: &str| cells(&part.batch, name, DataProduct::Quotes).ok();
        let (bids, asks) = (column("bid")?, column("ask")?);
        bids.iter().zip(&asks).rev().find_map(|pair| {
            let (Some(Cell::Num(bid)), Some(Cell::Num(ask))) = pair else {
                return None;
            };
            (*bid > 0.0 && bid <= ask).then(|| {
                let points = ask - bid;
                let cost = super::QuotedSpread {
                    points: Some(points),
                    ret: points / ((bid + ask) / 2.0),
                };
                (cost, part.provider)
            })
        })
    })
}

const NS: i64 = 1_000_000_000;

/// `parts`' rows knowable by `to`, oldest first. A row whose threshold
/// or level column is null is no event; a `column` feature's column that
/// holds no number is refused.
fn decode(
    product: DataProduct,
    parts: &[Served],
    spec: &Spec,
    to: i64,
) -> Result<Vec<Row>, String> {
    let Events::Product { filter, .. } = &spec.events else {
        return Ok(Vec::new());
    };
    let threshold = match &spec.threshold {
        Some(Threshold::Column { column, .. }) => Some(column.as_str()),
        _ => None,
    };
    let level = match &spec.hit {
        Some(Hit::Touches {
            level: Level::Column { column },
            ..
        }) => Some(column.as_str()),
        _ => None,
    };
    let featured: Vec<&str> = spec.reads().filter_map(FeatureOf::column).collect();
    let celled: Vec<&str> = (filter.keys().map(String::as_str))
        .chain(featured.iter().copied())
        .collect();
    let names: Vec<&str> = (celled.iter().copied())
        .chain(threshold)
        .chain(level)
        .collect();
    let mut rows = Vec::new();
    for Served { provider, batch } in parts {
        for &name in &featured {
            if (batch.column_by_name(name)).is_some_and(|c| !c.data_type().is_numeric()) {
                return Err(format!(
                    "{name} is not a number: a column feature compares a numeric column"
                ));
            }
        }
        let knowable = knowable(batch, product)?;
        let named: HashMap<&str, Vec<Option<Cell>>> = (names.iter())
            .map(|&name| Ok((name, cells(batch, name, product)?)))
            .collect::<Result<_, String>>()?;
        let num = |name: &str, i: usize| match named[name][i] {
            Some(Cell::Num(x)) => Some(x),
            _ => None,
        };
        let day = batch
            .column_by_name("report_date")
            .map(|c| c.as_primitive::<Date32Type>());
        let timing = batch
            .column_by_name("timing")
            .and_then(|c| c.as_string_opt::<i32>());
        let [.., stated] = taji_plugin::KERNELS;
        let stated = batch
            .column_by_name(stated)
            .and_then(|c| c.as_boolean_opt());
        for (i, knowable) in knowable.into_iter().enumerate() {
            let report = day.filter(|d| d.is_valid(i)).and_then(|d| {
                let timing = match timing.filter(|t| t.is_valid(i))?.value(i) {
                    "bmo" => Timing::Bmo,
                    "amc" => Timing::Amc,
                    _ => return None,
                };
                Some((i64::from(d.value(i)) * 86_400, timing))
            });
            let knowable = knowable.map(|known| match (product, report) {
                (DataProduct::Earnings, Some((day, Timing::Bmo))) => {
                    chrono::DateTime::from_timestamp(day, 0)
                        .map_or(known, |day| before_open(known, day.date_naive()))
                }
                _ => known,
            });
            // Look-ahead: a row knowable after the span's end is no event (C4).
            let Some(knowable) = knowable.filter(|&k| k <= to) else {
                continue;
            };
            let of = |column: Option<&str>| column.map(|column| num(column, i));
            let (threshold, level) = (of(threshold), of(level));
            if threshold == Some(None) || level == Some(None) {
                continue;
            }
            let (threshold, level) = (threshold.flatten(), level.flatten());
            rows.push(Row {
                knowable,
                report,
                threshold,
                level,
                stated: stated.is_some_and(|s| s.is_valid(i) && s.value(i)),
                provider: *provider,
                cells: (celled.iter())
                    .map(|&name| (name.to_owned(), named[name][i].clone()))
                    .collect(),
            });
        }
    }
    rows.sort_by_key(|row| row.knowable);
    Ok(rows)
}

/// When each of `batch`'s rows was knowable, UTC seconds: its
/// [`crate::indicators::knowable_ns`] rounded up, so nothing is early.
///
/// # Errors
/// A batch with no knowable or time column.
pub fn knowable(batch: &RecordBatch, product: DataProduct) -> Result<Vec<Option<i64>>, String> {
    let ns = crate::indicators::knowable_ns(batch)
        .map_err(|why| format!("{} rows: {why}", product.wire()))?;
    Ok((ns.into_iter())
        .map(|k| k.map(|k| k.div_euclid(NS) + i64::from(k.rem_euclid(NS) != 0)))
        .collect())
}

/// `batch`'s column `name`: a number, a boolean, else its text.
///
/// # Errors
/// A column the batch lacks, or one that does not cast.
pub fn cells(
    batch: &RecordBatch,
    name: &str,
    product: DataProduct,
) -> Result<Vec<Option<Cell>>, String> {
    let column = batch
        .column_by_name(name)
        .ok_or_else(|| format!("{} has no column {name}", product.wire()))?;
    let cast = |to: &DataType| arrow::compute::cast(column, to).map_err(|e| format!("{name}: {e}"));
    Ok(match column.data_type() {
        t if t.is_numeric() => (cast(&DataType::Float64)?
            .as_primitive::<Float64Type>()
            .iter())
        .map(|v| v.map(Cell::Num))
        .collect(),
        DataType::Boolean => (column.as_boolean().iter())
            .map(|v| v.map(Cell::Bool))
            .collect(),
        _ => (cast(&DataType::Utf8)?.as_string::<i32>().iter())
            .map(|v| v.map(|v| Cell::Text(v.to_owned())))
            .collect(),
    })
}

/// The largest whole number a double holds exactly: 2^53.
const MAX_SAFE: f64 = 9_007_199_254_740_992.0;

/// `batches`' rows as objects, each cell a number, a boolean or its text.
///
/// # Errors
/// A column that does not cast.
pub fn objects(
    batches: &[RecordBatch],
    product: DataProduct,
) -> Result<Vec<serde_json::Map<String, serde_json::Value>>, String> {
    use serde_json::Value;
    let mut out = Vec::new();
    for batch in batches {
        let columns: Vec<(String, Vec<Option<Cell>>)> = (batch.schema().fields().iter())
            .map(|field| Ok((field.name().clone(), cells(batch, field.name(), product)?)))
            .collect::<Result<_, String>>()?;
        out.extend((0..batch.num_rows()).map(|i| {
            (columns.iter())
                .map(|(name, cells)| {
                    let cell = match &cells[i] {
                        None => Value::Null,
                        // A whole number prints without a `.0`: a Unix second stays one.
                        Some(Cell::Num(x)) if x.fract() == 0.0 && x.abs() <= MAX_SAFE => {
                            Value::from(*x as i64)
                        }
                        Some(Cell::Num(x)) => {
                            serde_json::Number::from_f64(*x).map_or(Value::Null, Value::Number)
                        }
                        Some(Cell::Bool(b)) => Value::Bool(*b),
                        Some(Cell::Text(t)) => Value::String(t.clone()),
                    };
                    (name.clone(), cell)
                })
                .collect()
        }));
    }
    Ok(out)
}

/// When a rank study ranks: each period's first session open in
/// `[from, to]` on the US equity calendar, oldest first.
#[must_use]
pub fn periods(each: Each, from: i64, to: i64) -> Vec<i64> {
    let day = |utc: i64| {
        let at = jiff::Timestamp::from_second(utc).ok()?;
        Some(at.in_tz("America/New_York").ok()?.date())
    };
    let (Some(first), Some(last)) = (day(from), day(to)) else {
        return Vec::new();
    };
    let period = |date: jiff::civil::Date| match each {
        Each::Week => {
            let week = date.iso_week_date();
            (week.year(), week.week())
        }
        Each::Month => (date.year(), date.month()),
        Each::Quarter => (date.year(), (date.month() - 1) / 3),
        Each::Year => (date.year(), 0),
    };
    let mut out = Vec::new();
    let mut seen = None;
    for session in calendar::sessions(SessionCalendar::UsEquities, first, last) {
        let open = session.open.as_second();
        if (from..=to).contains(&open) && seen != Some(period(session.date)) {
            seen = Some(period(session.date));
            out.push(open);
        }
    }
    out
}

/// The ranked table `id` on the desk at `dir`, which a rank study replays.
///
/// # Errors
/// No such table, one unranked, a watchlist universe (not yet replayed), or
/// a read's rows, which a rank study cannot replay as of each period (C4).
pub fn ranking(dir: &Path, id: &str) -> Result<Table, String> {
    let named = !id.is_empty() && (id.chars()).all(|c| c.is_ascii_alphanumeric() || c == '-');
    let body = (named.then(|| std::fs::read(dir.join(TABLES).join(format!("{id}.json")))))
        .and_then(Result::ok)
        .ok_or_else(|| format!("rank {id}: no such table on this desk"))?;
    let table: Table = serde_json::from_slice(&body).map_err(|e| format!("rank {id}: {e}"))?;
    if table.rank.is_none() {
        return Err(format!("rank {id}: the table is not ranked"));
    }
    match &table.spec.universe {
        Universe::Rows(_) => {
            return Err(format!(
                "C4: rank {id}'s universe is a read's rows as they stood when it was read, not as of each period"
            ));
        }
        Universe::Watchlist { .. } => {
            return Err(format!(
                "rank {id}: a rank study does not yet replay a watchlist; name its symbols with list"
            ));
        }
        _ => {}
    }
    Ok(table)
}

/// What a rank study's periods picked ([`picks`]).
#[derive(Debug, Default)]
pub struct Picks {
    /// Listed events, a period a group.
    pub listed: Vec<Listed>,
    /// The gaps the periods' tables left, one per symbol and product.
    pub gaps: Vec<Gap>,
    /// How many periods were ranked.
    pub done: usize,
    /// Each provider whose fundamentals rows ranked a period and are not
    /// point-in-time, once.
    pub not_pit: Vec<String>,
}

/// Each period's top `ranked.top` rows of `table`'s spec, computed and ranked
/// as of that period's instant, every read cut to it ([`once_each`]) and a
/// study column's study ending there (C4), `advance` told each period ranked
/// and stopping the rest when it answers `false`. `periods` run oldest first.
///
/// # Errors
/// A period's table that does not compute or rank.
pub fn picks(
    ranked: &Ranked,
    table: &Table,
    periods: &[i64],
    cx: &Context,
    advance: &mut dyn FnMut(usize) -> bool,
) -> Result<Picks, String> {
    let rank = table.rank.clone().expect("a ranking is ranked");
    let mut picks = Picks::default();
    let Some(&last) = periods.last() else {
        return Ok(picks);
    };
    let served = once_each(cx.rows, last, cx.now);
    for &at in periods {
        let then = Context { now: at, ..*cx };
        let (mut one, not_pit) = table::table(
            table.id.clone(),
            table.spec.clone(),
            at,
            &served,
            &[],
            &then,
            &|_: &str, _: usize, _: usize| true,
        )?;
        table::ranked(&mut one, rank.clone())?;
        for gap in one.gaps {
            let known = (picks.gaps.iter())
                .any(|g| g.symbol == gap.symbol && g.need.product == gap.need.product);
            if !known {
                picks.gaps.push(gap);
            }
        }
        for provider in not_pit {
            if !picks.not_pit.contains(&provider) {
                picks.not_pit.push(provider);
            }
        }
        // Ranked rows are sorted by score, a null score last.
        let scored = (one.rows.iter()).filter(|row| row.cells.last().is_some_and(Option::is_some));
        picks
            .listed
            .extend(scored.take(ranked.top).map(|row| Listed {
                symbol: taji_brokerage::parse_item(&row.symbol).expect("a row's symbol is an item"),
                at_utc: at,
                group: Some(at.to_string()),
            }));
        picks.done += 1;
        if !advance(picks.done) {
            break;
        }
    }
    Ok(picks)
}

/// `rows` for a replay whose last period is `last`: a period's read of one
/// symbol is made once, as of `last`, and cut to the period here, so a replay
/// of N periods reads each symbol's product once, not N times. A bar is cut
/// as the hub cuts it, inside the period's `[from, to)` and whole at `to`
/// ([`kept_in`]), its bars classified once on the wide read and cut alike; a
/// product's rows go to the table whole, whose `records` keeps those
/// knowable by the period's instant, as the hub's `cut_known` does.
/// `statistics` is read per period, its `from` sliding with it; so is a read
/// of no symbol, or at no instant. A wide read refused (past [`MAX_LIMIT`]
/// rows, which one read cannot page across every product, or any other
/// refusal) leaves each period to its own read, answered as before.
fn once_each<'a>(rows: &'a ReadRows<'a>, last: i64, now: i64) -> OnceEach<'a> {
    OnceEach {
        rows,
        last,
        now,
        wide: RefCell::default(),
    }
}

/// [`once_each`]'s reads.
struct OnceEach<'a> {
    rows: &'a ReadRows<'a>,
    last: i64,
    now: i64,
    wide: RefCell<Vec<Wide>>,
}

/// One wide read, by its `Get` with no instant; its parts' bars once
/// classified.
struct Wide {
    key: Get,
    parts: Option<Vec<Served>>,
    classified: Option<Vec<table::Classified>>,
}

impl OnceEach<'_> {
    /// `g`'s wide read in `wide`, made once; `None` where `g` is read per
    /// period.
    fn held(&self, g: &Get) -> Option<usize> {
        if g.symbols.len() != 1 || g.at.is_none() || g.product == DataProduct::Statistics {
            return None;
        }
        let key = Get {
            from: None,
            to: 0,
            at: None,
            ..g.clone()
        };
        let mut wide = self.wide.borrow_mut();
        let k = (wide.iter().position(|w| w.key == key)).unwrap_or_else(|| {
            // The first period's read is the oldest: its `from` holds every later one's.
            let parts = (self.rows)(&Get {
                to: self.last,
                at: Some(self.last),
                ..g.clone()
            })
            .ok();
            wide.push(Wide {
                key,
                parts,
                classified: None,
            });
            wide.len() - 1
        });
        wide[k].parts.is_some().then_some(k)
    }
}

impl table::Reads for OnceEach<'_> {
    fn rows(&self, g: &Get) -> Result<Vec<Served>, Unread> {
        let Some(k) = self.held(g) else {
            return (self.rows)(g);
        };
        let parts = self.wide.borrow()[k].parts.clone().expect("a held read");
        if g.product != DataProduct::Bars {
            return Ok(parts);
        }
        Ok((parts.iter())
            .filter_map(|part| {
                let keep = kept_in(part, g, self.now)?;
                let batch = arrow::compute::filter_record_batch(&part.batch, &keep)
                    .expect("a mask of the batch's length");
                Some(Served {
                    provider: part.provider,
                    batch,
                })
            })
            .collect())
    }

    fn bars(&self, g: &Get, key: &SubscriptionKey) -> Result<Vec<table::Classified>, Unread> {
        let Some(k) = self.held(g) else {
            return self.rows.bars(g, key);
        };
        let mut wide = self.wide.borrow_mut();
        let Wide {
            parts, classified, ..
        } = &mut wide[k];
        let parts = parts.as_ref().expect("a held read");
        let classified = classified
            .get_or_insert_with(|| parts.iter().map(|p| table::classified(p, key)).collect());
        Ok((parts.iter().zip(classified.iter()))
            .filter_map(|(part, all)| {
                let keep = kept_in(part, g, self.now)?;
                let (bars, ends) = (all.bars.iter().zip(&all.ends).zip(keep.values()))
                    .filter_map(|((bar, end), kept)| kept.then_some((*bar, *end)))
                    .unzip();
                Some(table::Classified {
                    provider: all.provider,
                    bars,
                    ends,
                })
            })
            .collect())
    }
}

/// Which of `part`'s bars a read of `g` answers: opening inside
/// `[from, to)` and whole at `to` ([`knowable::kept`] on the knowable the
/// hub stamped each); `None` where none is.
fn kept_in(part: &Served, g: &Get, now: i64) -> Option<BooleanArray> {
    let timeframe = g.timeframe?;
    let starts = (part.batch.column_by_name("start_dt")?)
        .as_primitive::<TimestampMicrosecondType>()
        .values();
    let known = taji_brokerage::read::knowable(&part.batch);
    let keep: BooleanArray = (starts.iter().enumerate())
        .map(|(i, us)| {
            let time = us.div_euclid(1_000_000);
            let inside = g.from.is_none_or(|from| time >= from) && time < g.to;
            Some(inside && knowable::kept(timeframe, time, || known[i], g.to, now))
        })
        .collect();
    (keep.true_count() > 0).then_some(keep)
}

/// The rows `filter` passes: every test but `like_latest` and `eq_latest`
/// first, then those against the latest of them.
fn select(rows: Vec<Row>, filter: &BTreeMap<String, Compare>) -> Vec<Row> {
    passing(rows, filter, |row, column| row.cells[column].clone())
}

/// The rows (oldest first) `filter` passes, each column's cell read by
/// `cell`: every test but `like_latest` and `eq_latest` first, then those
/// against the latest of them.
pub fn passing<T>(
    rows: Vec<T>,
    filter: &BTreeMap<String, Compare>,
    cell: impl Fn(&T, &str) -> Option<Cell>,
) -> Vec<T> {
    let plain: Vec<T> = (rows.into_iter())
        .filter(|row| (filter.iter()).all(|(column, test)| holds(cell(row, column).as_ref(), test)))
        .collect();
    let latest: HashMap<&str, Option<Cell>> = (filter.keys())
        .map(|column| {
            (
                column.as_str(),
                plain.last().and_then(|row| cell(row, column)),
            )
        })
        .collect();
    (plain.into_iter())
        .filter(|row| {
            (filter.iter()).all(|(column, test)| {
                let (mine, latest) = (cell(row, column), &latest[column.as_str()]);
                let like =
                    test.like_latest
                        .is_none_or(|LikeLatest { within }| match (&mine, latest) {
                            (Some(Cell::Num(x)), Some(Cell::Num(latest))) => {
                                stat::like_latest(*x, *latest, within)
                            }
                            _ => false,
                        });
                let same = !test.eq_latest || (mine.is_some() && mine == *latest);
                like && same
            })
        })
        .collect()
}

/// Whether `cell` passes `test`'s `eq`, `above` and `below`.
fn holds(cell: Option<&Cell>, test: &Compare) -> bool {
    let num = match cell {
        Some(Cell::Num(x)) => Some(*x),
        _ => None,
    };
    let eq = test.eq.as_ref().is_none_or(|eq| match (cell, eq) {
        (Some(Cell::Text(t)), Equals::Text(s)) => t == s,
        (Some(Cell::Num(x)), Equals::Num(n)) => n == x,
        (Some(Cell::Bool(b)), Equals::Bool(v)) => b == v,
        _ => false,
    });
    eq && test.above.is_none_or(|a| num.is_some_and(|x| x > a))
        && test.below.is_none_or(|b| num.is_some_and(|x| x < b))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use chrono::NaiveDate;
    use rust_decimal::Decimal;
    use serde_json::json;
    use taji_brokerage::reference::{Stat, earnings, economic, knowable, statistics};
    use taji_chart_objects::DeskId;
    use taji_indicators::defs;
    use taji_indicators_host::IndicatorHost;
    use taji_script::Lane;
    use taji_types::{OHLCV, px};

    use super::*;
    use crate::data::SubscriptionKey;
    use crate::study::run::{self, Measured, Study};

    /// A Monday, midnight UTC.
    const MONDAY: i64 = 1_704_067_200;

    /// `n` weekday bars, each close its own.
    fn bars(n: usize) -> Vec<OHLCV> {
        (0..n)
            .map(|i| {
                let close = 100.0 + (i * i % 17) as f64;
                let d = |v: f64| px::from_f64(v).unwrap();
                OHLCV {
                    time: MONDAY + ((i / 5) * 7 + i % 5) as i64 * 86_400,
                    open: d(close),
                    high: d(close),
                    low: d(close),
                    close: d(close),
                    volume: d(1_000.0),
                    ..OHLCV::default()
                }
            })
            .collect()
    }

    fn date(utc: i64) -> NaiveDate {
        chrono::DateTime::from_timestamp(utc, 0)
            .unwrap()
            .date_naive()
    }

    /// An AAPL earnings row reported on `day` (a bar's start), date-only.
    fn earning(day: i64, timing: Option<&str>, surprise: Option<f64>) -> earnings::Row {
        earnings::Row {
            symbol: "AAPL".into(),
            item: "equity:AAPL".into(),
            knowable_utc: knowable(None, Some(date(day)), 0),
            report_date: Some(date(day)),
            timing: timing.map(Into::into),
            eps_surprise_pct: surprise.map(|s| Decimal::try_from(s).unwrap()),
            ..Default::default()
        }
    }

    fn spec(value: serde_json::Value) -> Spec {
        serde_json::from_value(value).expect("a spec")
    }

    /// `f` under a context reading `bars` for every symbol and `rows` for every read.
    fn with<T>(bars: &[OHLCV], rows: &ReadRows, f: impl FnOnce(&run::Context) -> T) -> T {
        with_implied(bars, rows, None, f)
    }

    /// [`with`], reading each earnings case's implied move off `implied`.
    fn with_implied<T>(
        bars: &[OHLCV],
        rows: &ReadRows,
        implied: Option<&run::ReadImplied>,
        f: impl FnOnce(&run::Context) -> T,
    ) -> T {
        let host = IndicatorHost::of(defs::DEFS);
        let dir = tempfile::tempdir().unwrap();
        let read = |_: &SubscriptionKey, _: i64, _: i64| Ok(bars.to_vec().into());
        f(&run::Context {
            desk: DeskId::new(),
            dir: dir.path(),
            host: &host,
            lane: Lane::shared(),
            bars: &read,
            rows,
            hold: &run::alone,
            progress: &|_, _, _| true,
            assumed: &[],
            world: &crate::plugin::readiness::World::default(),
            store: None,
            implied,
            now: bars.last().expect("bars").time + 86_400,
        })
    }

    /// A reader's answer to a quotes ask, for which these tests plant none.
    fn unquoted(g: &Get) -> Option<Result<Vec<Served>, Unread>> {
        (g.product == DataProduct::Quotes).then(|| Err("no quotes".to_owned().into()))
    }

    fn earnings_reader(rows: Vec<earnings::Row>) -> impl Fn(&Get) -> Result<Vec<Served>, Unread> {
        move |_| Ok(vec![earnings::to_batch(&rows).unwrap().into()])
    }

    /// AAPL's events under `spec`, measured.
    fn measured(spec: &Spec, cx: &run::Context) -> Measured {
        measured_against(spec, None, cx)
    }

    /// [`measured`], against a benchmark's close by bar start.
    fn measured_against(
        spec: &Spec,
        bench: Option<&HashMap<i64, f64>>,
        cx: &run::Context,
    ) -> Measured {
        let plan = run::plan(spec, cx.now).expect("plans");
        let key = plan.key(crate::it("equity:AAPL"));
        let ohlcv = (cx.bars)(&key, plan.from, plan.to).unwrap();
        let (bars, ends) = crate::indicators::classified_on(&key, &ohlcv.ohlcv);
        let rows = super::rows(spec, &plan, &key.symbol, None, cx).expect("rows");
        run::measure(spec, &plan, &key, &bars, &ends, bench, &rows, cx).expect("measures")
    }

    /// A row is entered at the first session open from the instant it is
    /// knowable, on 5-minute bars the first bar; a report from before the open
    /// on its own day's. One knowable after the span's end is no event, and
    /// every read is as of that end.
    #[test]
    fn a_row_enters_at_the_first_open_from_its_instant_and_after_the_span_scores_nothing() {
        // 2024's first half: a day's bar, or its 09:25, 09:30 and 09:35.
        let sessions = calendar::sessions(
            SessionCalendar::UsEquities,
            jiff::civil::date(2024, 1, 2),
            jiff::civil::date(2024, 7, 12),
        );
        let (mut daily, mut fives) = (Vec::new(), Vec::new());
        for session in sessions {
            let open = session.open.as_second();
            let flat = |time: i64| OHLCV { time, ..bars(1)[0] };
            daily.push(flat(open.div_euclid(86_400) * 86_400));
            fives.extend([-300, 0, 300].map(|past| flat(open + past)));
        }
        let utc = |day: &str, hour: i64| {
            let day: NaiveDate = day.parse().unwrap();
            day.and_time(chrono::NaiveTime::MIN).and_utc().timestamp() + hour * 3_600
        };
        let (bmo, amc) = (Some("bmo"), Some("amc"));
        // Each report's day, hour and own instant; the day it enters on, and
        // how far from 09:30 its 5-minute bar starts.
        for (day, timing, known, enters, past) in [
            ("2024-01-08", bmo, None, "2024-01-08", 0),
            ("2024-01-08", amc, None, "2024-01-09", -300),
            ("2024-01-08", None, None, "2024-01-09", -300),
            // A holiday, and a day closing at 13:00 before one.
            ("2024-01-15", bmo, None, "2024-01-16", -300),
            ("2024-07-03", bmo, None, "2024-07-03", 0),
            ("2024-07-03", amc, None, "2024-07-05", -300),
            // Known at 08:00, 10:00, 14:00, and 10:00 two days on.
            (
                "2024-01-08",
                bmo,
                Some(utc("2024-01-08", 13)),
                "2024-01-08",
                -300,
            ),
            (
                "2024-01-08",
                None,
                Some(utc("2024-01-08", 15)),
                "2024-01-09",
                -300,
            ),
            (
                "2024-01-08",
                bmo,
                Some(utc("2024-01-08", 19)),
                "2024-01-08",
                0,
            ),
            (
                "2024-01-08",
                bmo,
                Some(utc("2024-01-10", 15)),
                "2024-01-11",
                -300,
            ),
        ] {
            let mut row = earning(utc(day, 0), timing, None);
            row.knowable_utc = known.unwrap_or(row.knowable_utc);
            let read = earnings_reader(vec![row]);
            let entered = |timeframe: &str, bars: &[OHLCV]| -> Vec<i64> {
                let entering = spec(json!({
                    "events": {"product": "earnings", "symbols": ["equity:AAPL"],
                               "timeframe": timeframe},
                    "horizons": [1],
                }));
                let m = with(bars, &read, |cx| measured(&entering, cx));
                m.events.iter().map(|e| e.at).collect()
            };
            let case = format!("{day} {timing:?} {known:?}");
            let date: jiff::civil::Date = enters.parse().unwrap();
            let open = calendar::session_open_utc(date).unwrap().as_second();
            assert_eq!(entered("D", &daily), [utc(enters, 0)], "{case}");
            assert_eq!(entered("5m", &fives), [open + past], "{case}, 5m");
        }

        let bars = bars(60);
        let to = bars[40].time;
        let rows = vec![
            earning(bars[10].time, None, None),
            earning(bars[45].time, None, None),
        ];
        let read = |g: &Get| {
            if let Some(refused) = unquoted(g) {
                return refused;
            }
            assert_eq!(g.at, Some(to), "every read is as of the span's end");
            Ok(vec![earnings::to_batch(&rows).unwrap().into()])
        };
        let spec = spec(json!({
            "events": {"product": "earnings", "symbols": ["equity:AAPL"]},
            "horizons": [1], "to_utc": to,
        }));
        let study: Study = with(&bars, &read, |cx| run::run(spec, cx)).expect("runs");
        assert_eq!(study.card.rows[0].scored.events, 1, "{}", study.card.text());
    }

    #[test]
    fn an_economic_row_is_an_event_on_each_listed_symbol() {
        let bars = bars(60);
        let from = bars[0].time;
        let row = economic::Row {
            event: "us.cpi".into(),
            title: "CPI".into(),
            knowable_utc: bars[20].time + 13 * 3_600,
            ..Default::default()
        };
        let reads = RefCell::new(Vec::new());
        let read = |g: &Get| {
            if let Some(refused) = unquoted(g) {
                return refused;
            }
            reads
                .borrow_mut()
                .push((g.from.unwrap(), g.to, g.at, g.symbols.len()));
            let inside = (g.from.unwrap()..g.to).contains(&row.knowable_utc);
            Ok(if inside {
                vec![
                    economic::to_batch(std::slice::from_ref(&row))
                        .unwrap()
                        .into(),
                ]
            } else {
                Vec::new()
            })
        };
        let spec = spec(json!({
            "events": {"product": "economic", "where": {"event": {"eq": "us.cpi"}},
                       "symbols": ["equity:AAPL", "equity:MSFT"]},
            "horizons": [1], "from_utc": from,
        }));
        let study = with(&bars, &read, |cx| run::run(spec, cx)).expect("runs");
        let card = &study.card;
        assert_eq!(card.symbols, ["equity:AAPL", "equity:MSFT"]);
        // Both enter on one bar: two events, one period.
        assert_eq!(card.rows[0].scored.events, 2, "{}", card.text());
        assert_eq!(card.rows[0].scored.all.n, 1);
        let reads = reads.into_inner();
        let to = bars[59].time + 86_400;
        assert_eq!(reads.first().map(|r| r.0), Some(from));
        assert_eq!(reads.last().map(|r| r.1), Some(to));
        for (from, end, at, symbols) in &reads {
            assert!(end - from <= 30 * 86_400, "a read spans at most 31 days");
            assert_eq!((*at, *symbols), (Some(to), 0), "read once, as of the end");
        }
        assert_eq!(reads.len(), 3);

        let mut unset = study.spec.clone();
        unset.from_utc = None;
        assert!(run::plan(&unset, to).unwrap_err().contains("from_utc"));
    }

    /// An earnings window starts at the close before its report: bmo the
    /// prior session's, amc the report day's, an untimed row's the bar before
    /// entry. Run with `each_event`, each timed case reads its implied move
    /// at that close, 16:00 in New York (21:00Z in winter), until five
    /// minutes past it. An untimed row, and a study not run with
    /// `each_event`, not a `window` or not of earnings, reads no chain.
    #[test]
    fn an_earnings_window_starts_at_the_close_before_its_report_and_only_each_event_reads_a_move_there()
     {
        let bars = bars(60);
        // Mondays; the first enters that day, the others on Tuesday.
        let (bmo, amc) = (20, 30);
        let read = earnings_reader(vec![
            earning(bars[bmo].time, Some("bmo"), None),
            earning(bars[amc].time, Some("amc"), None),
            earning(bars[40].time, None, None),
        ]);
        let earnings = json!({"product": "earnings", "symbols": ["equity:AAPL"]});
        let windows = spec(json!({"events": earnings, "measure": "window", "horizons": [1]}));
        let m = with(&bars, &read, |cx| measured(&windows, cx));
        let close = |i: usize| px::to_f64(bars[i].close);
        let window = |base: usize| close(base + 1) / close(base) - 1.0;
        let rets: Vec<f64> = (m.events.iter())
            .map(|e| e.outcomes[0].expect("fits").ret)
            .collect();
        assert_eq!(rets, [window(bmo - 1), window(amc), window(40)]);
        assert_ne!(window(bmo - 1), window(bmo + 1));
        let entered: Vec<i64> = m.events.iter().map(|e| e.at).collect();
        assert_eq!(entered, [bmo, amc + 1, 41].map(|i| bars[i].time));

        let asked = RefCell::new(Vec::new());
        let implied = |symbol: &Subject, day: jiff::civil::Date, close: i64, until: i64| {
            (asked.borrow_mut()).push((symbol.to_string(), day.to_string(), close, until));
            Some(0.041)
        };
        let listed = json!({"list": [{"symbol": "equity:AAPL", "at_utc": bars[bmo].time}]});
        for spec in [
            windows.clone(),
            spec(json!({"events": earnings, "horizons": [1], "each_event": true})),
            spec(
                json!({"events": listed, "measure": "window", "horizons": [1], "each_event": true}),
            ),
        ] {
            let m = with_implied(&bars, &read, Some(&implied), |cx| measured(&spec, cx));
            assert!(!m.events.is_empty(), "{spec:?}");
            assert!(m.events.iter().all(|e| e.implied.is_none()), "{spec:?}");
            assert_eq!((asked.borrow().len(), m.reports), (0, 0), "{spec:?}");
        }

        let each = Spec {
            each_event: true,
            ..windows
        };
        let m = with_implied(&bars, &read, Some(&implied), |cx| measured(&each, cx));
        let closed = |i: usize| bars[i].time + 21 * 3_600;
        let day = |i: usize| date(bars[i].time).to_string();
        let ask = |report: usize, from: usize| {
            (
                "equity:AAPL".to_owned(),
                day(report),
                closed(from),
                closed(from) + 300,
            )
        };
        assert_eq!(asked.into_inner(), [ask(bmo, bmo - 1), ask(amc, amc)]);
        let implied: Vec<Option<f64>> = m.events.iter().map(|e| e.implied).collect();
        assert_eq!(implied, [Some(0.041), Some(0.041), None]);
        assert_eq!(m.reports, 2);
    }

    #[test]
    fn a_latest_predicate_keeps_the_rows_like_the_newest() {
        let bars = bars(60);
        let surprises = [10.0, -10.0, 4.0, 12.0, 9.5, 9.0].map(|s| (None, Some(s)));
        let timings = ["bmo", "amc", "bmo", "amc", "bmo"].map(|t| (Some(t), None));
        for (filter, cells, kept) in [
            (
                // Within 20% of the latest, 9, and of its sign: 10, 9.5 and 9 itself.
                json!({"eps_surprise_pct": {"like_latest": {"within": 0.2}, "above": -100}}),
                &surprises[..],
                [6, 26, 31],
            ),
            (
                json!({"timing": {"eq_latest": true}}),
                &timings[..],
                [5, 15, 25],
            ),
        ] {
            let rows: Vec<_> = (cells.iter().enumerate())
                .map(|(i, &(timing, surprise))| earning(bars[5 + i * 5].time, timing, surprise))
                .collect();
            let read = earnings_reader(rows);
            let spec = spec(json!({
                "events": {"product": "earnings", "symbols": ["equity:AAPL"], "where": filter},
                "horizons": [1],
            }));
            let m = with(&bars, &read, |cx| measured(&spec, cx));
            let entered: Vec<i64> = m.events.iter().map(|e| e.at).collect();
            assert_eq!(entered, kept.map(|i| bars[i].time), "{filter}");
        }
    }

    /// A `column` feature reads each event's own row: a null puts the event
    /// on neither side, still counted in the whole.
    #[test]
    fn a_column_feature_parts_the_events_by_their_own_rows() {
        let bars = bars(80);
        let mut rows: Vec<_> = (0..8)
            .map(|i| {
                earning(
                    bars[5 + i * 5].time,
                    None,
                    Some(if i % 2 == 0 { 0.05 } else { -0.02 }),
                )
            })
            .collect();
        rows.push(earning(bars[50].time, None, None));
        let read = earnings_reader(rows);
        let spec = spec(json!({
            "events": {"product": "earnings", "symbols": ["equity:AAPL"]},
            "horizons": [1],
            "splits": [{"of": {"column": "eps_surprise_pct"}, "above": 0}],
        }));
        let study = with(&bars, &read, |cx| run::run(spec.clone(), cx)).expect("runs");
        assert_eq!(study.card.rows[0].scored.events, 9, "{}", study.card.text());
        let sides: Vec<(bool, usize)> = (study.card.splits[0].rows.iter())
            .map(|row| (row.above, row.scored.events))
            .collect();
        assert_eq!(sides, [(true, 4), (false, 4)], "{}", study.card.text());
        let m = with(&bars, &read, |cx| measured(&spec, cx));
        let some = |above| Some(above);
        assert_eq!(
            m.split_sides[0],
            [true, false, true, false, true, false, true, false]
                .map(some)
                .into_iter()
                .chain([None])
                .collect::<Vec<_>>()
        );

        // Trigger and list events have no row: still C4's.
        let listed = serde_json::from_value::<Spec>(json!({
            "events": {"list": [{"symbol": "equity:AAPL", "at_utc": MONDAY}]},
            "splits": [{"of": {"column": "eps_surprise_pct"}, "above": 0}],
        }))
        .unwrap();
        assert!(run::plan(&listed, MONDAY).unwrap_err().starts_with("C4: "));
    }

    /// A hit on a column is judged on each event's own row: an annualised
    /// threshold scaled to each horizon, a `touches` level, one price for all
    /// too, as far as it stood from the entry close. Its base bars are judged
    /// at that same threshold, less the benchmark's move too, or that same
    /// distance.
    #[test]
    fn a_hit_judges_each_event_and_its_usual_at_its_own_threshold_or_distance() {
        let sixty = bars(60);
        let read = earnings_reader(vec![earning(sixty[10].time, None, Some(0.32))]);
        let exceeds = spec(json!({
            "events": {"product": "earnings", "symbols": ["equity:AAPL"]},
            "horizons": [4, 16], "hit": "exceeds",
            "threshold": {"column": "eps_surprise_pct", "per_year": 256},
        }));
        let m = with(&sixty, &read, |cx| measured(&exceeds, cx));
        let thresholds: Vec<f64> = (m.events[0].outcomes.iter())
            .map(|o| o.expect("fits").threshold)
            .collect();
        // 0.32 × √(4 ÷ 256) and 0.32 × √(16 ÷ 256).
        assert_eq!(thresholds, [0.04, 0.08]);
        let mut unscaled = exceeds;
        unscaled.threshold = Some(Threshold::Column {
            column: "eps_surprise_pct".into(),
            per_year: Some(0.0),
        });
        let why = run::plan(&unscaled, MONDAY).unwrap_err();
        assert!(why.contains("per_year"), "{why}");

        // Flat, against a benchmark 4% up on bar 20 and back on bar 21: of 39
        // moves, one of 4% and one of 3.8%.
        let flat: Vec<OHLCV> = (bars(40).into_iter())
            .map(|bar| {
                let [open, high, low, close] = [px::from_f64(100.0).unwrap(); 4];
                OHLCV {
                    open,
                    high,
                    low,
                    close,
                    ..bar
                }
            })
            .collect();
        let bench = (flat.iter().enumerate())
            .map(|(i, bar)| (bar.time, if i == 20 { 104.0 } else { 100.0 }))
            .collect();
        let read = earnings_reader(vec![
            earning(flat[5].time, None, Some(0.039)),
            earning(flat[10].time, None, Some(0.03)),
        ]);
        let relative = spec(json!({
            "events": {"product": "earnings", "symbols": ["equity:AAPL"]},
            "horizons": [1], "hit": "exceeds", "benchmark": "equity:SPY",
            "threshold": {"column": "eps_surprise_pct"},
        }));
        let m = with(&flat, &read, |cx| {
            measured_against(&relative, Some(&bench), cx)
        });
        let usual: Vec<Option<f64>> = (m.events.iter())
            .map(|e| e.outcomes[0].expect("fits").usual)
            .collect();
        assert_eq!(usual, [Some(1.0 / 39.0), Some(2.0 / 39.0)]);

        let bars: Vec<OHLCV> = bars(40)
            .into_iter()
            .enumerate()
            .map(|(i, bar)| {
                // Twice the price from bar 25 on.
                let d = |v: f64| px::from_f64(if i < 25 { v } else { 2.0 * v }).unwrap();
                OHLCV {
                    open: d(100.0),
                    high: d(if i == 12 { 102.0 } else { 100.5 }),
                    low: d(99.5),
                    close: d(100.0),
                    ..bar
                }
            })
            .collect();
        // Settlements stamped after the close of bars 10, 20 and 30.
        let rows: Vec<statistics::Row> = [(10, 101.5), (20, 101.5), (30, 198.0)]
            .map(|(i, price)| {
                let init = (bars[i].time + 22 * 3_600) * NS;
                statistics::Row {
                    symbol: "AAPL".into(),
                    ts_event: init,
                    ts_init: init,
                    stat: Some(taji_brokerage::reference::Stat::Settlement),
                    price: Decimal::try_from(price).ok(),
                    ..Default::default()
                }
            })
            .to_vec();
        let read = move |_: &Get| Ok(vec![statistics::to_batch(&rows).unwrap().into()]);
        // Of 38 opens, the two before bar 12 and the two before the doubling at
        // bar 25 reach 1.5% up; none reaches 1% or 49% down.
        let up = 101.5 / 100.0 - 1.0;
        for (level, last) in [
            (json!({"column": "price"}), 198.0 / 200.0 - 1.0),
            (json!(101.5), 101.5 / 200.0 - 1.0),
        ] {
            let spec = spec(json!({
                "events": {"product": "statistics", "symbols": ["equity:AAPL"]},
                "horizons": [2], "hit": {"touches": {"level": level}},
            }));
            let m = with(&bars, &read, |cx| measured(&spec, cx));
            let judged: Vec<_> = (m.events.iter())
                .map(|e| {
                    let o = e.outcomes[0].expect("fits");
                    (e.at, o.level, o.touched, o.usual)
                })
                .collect();
            assert_eq!(
                judged,
                [
                    (bars[11].time, up, true, Some(4.0 / 38.0)),
                    (bars[21].time, up, false, Some(4.0 / 38.0)),
                    (bars[31].time, last, false, Some(0.0))
                ],
                "{level}"
            );
        }
    }

    /// Price doubles in 700 days of one run of seven moves over and over, so no
    /// day has an edge; every fifth day's row holds a price 1% or 0.5% above or
    /// below its entry close. Each of the 28 pairs of a move and a distance
    /// comes five times, and 11 of them reach.
    #[test]
    fn a_level_with_no_edge_reads_as_usual_though_price_has_doubled() {
        let six = [1.012, 0.992, 1.004, 0.988, 1.010, 0.997];
        let seventh = 2.0_f64.powf(0.01) / six.iter().product::<f64>();
        let d = |v: f64| px::from_f64(v).unwrap();
        let mut closes = vec![100.0];
        let bars: Vec<OHLCV> = (bars(702).into_iter().enumerate())
            .map(|(i, bar)| {
                let open = closes[i];
                let close = open * six.get(i % 7).unwrap_or(&seventh);
                closes.push(close);
                OHLCV {
                    open: d(open),
                    high: d(open.max(close) * 1.003),
                    low: d(open.min(close) * 0.997),
                    close: d(close),
                    ..bar
                }
            })
            .collect();
        let rows: Vec<statistics::Row> = (1..=140)
            .map(|k| {
                let known = (bars[5 * k - 1].time + 22 * 3_600) * NS;
                let away = [0.01, -0.01, 0.005, -0.005][k % 4];
                statistics::Row {
                    symbol: "AAPL".into(),
                    ts_event: known,
                    ts_init: known,
                    stat: Some(Stat::Settlement),
                    price: Decimal::try_from(px::to_f64(bars[5 * k].close) * (1.0 + away)).ok(),
                    ..Default::default()
                }
            })
            .collect();
        let read = move |_: &Get| Ok(vec![statistics::to_batch(&rows).unwrap().into()]);
        let spec = spec(json!({
            "events": {"product": "statistics", "symbols": ["equity:AAPL"]},
            "horizons": [1], "hit": {"touches": {"level": {"column": "price"}}},
            "from_utc": MONDAY,
        }));
        let study = with(&bars, &read, |cx| run::run(spec, cx)).expect("runs");
        let scored = &study.card.rows[0].scored;
        let stat::Finding::Rate { base, .. } = scored.finding else {
            panic!("over the floor: {}", study.card.text())
        };
        assert_eq!((scored.all.hits, scored.all.n), (55, 140));
        assert!((base - 55.0 / 140.0).abs() < 0.02, "usual {base}");
        assert_eq!(scored.verdict, "no different from usual");
    }

    /// A plane whose every read its one linked provider refuses.
    struct Refusing;

    #[async_trait::async_trait]
    impl HistoryPlane for Refusing {
        async fn get(
            &self,
            _: &Get,
            _: &Policy,
            _: i64,
        ) -> Result<Result<taji_brokerage::Answer, taji_brokerage::Miss>, taji_brokerage::ReadError>
        {
            Err(taji_brokerage::ReadError::Vendor {
                tried: vec![taji_brokerage::read::Tried {
                    provider: taji_alpaca::provider(),
                    why: "earnings: vendor down".into(),
                }],
                provider: taji_alpaca::provider(),
                reason: "vendor down".into(),
            })
        }
    }

    /// Rows a study cannot judge are a gap saying why, not events read as
    /// unread: a `where` on a column the rows lack, a `column` feature, which
    /// compares a number, on a column of text, and a read refused, naming the
    /// providers tried.
    #[test]
    fn a_products_rows_refused_or_lacking_a_column_it_can_judge_are_a_gap() {
        for (n, row, body, why) in [
            (
                30,
                (5, None, None),
                json!({"events": {"product": "earnings", "symbols": ["equity:AAPL"],
                                  "where": {"nope": {"above": 0}}}}),
                "earnings has no column nope",
            ),
            (
                40,
                (10, Some("bmo"), Some(0.05)),
                json!({"events": {"product": "earnings", "symbols": ["equity:AAPL"]},
                       "horizons": [1],
                       "splits": [{"of": {"column": "timing"}, "above": 0}]}),
                "timing is not a number: a column feature compares a numeric column",
            ),
        ] {
            let bars = bars(n);
            let (i, timing, surprise) = row;
            let read = earnings_reader(vec![earning(bars[i].time, timing, surprise)]);
            let study = with(&bars, &read, |cx| run::run(spec(body), cx)).expect("runs");
            let text = study.card.text();
            assert_eq!(study.card.gaps[0].why, why, "{text}");
            assert!(text.contains(why), "{text}");
        }
        assert!(product("bars").is_err());

        let bars = bars(30);
        let read = hub_served(&Refusing, bars[29].time);
        let spec = spec(json!({
            "events": {"product": "earnings", "symbols": ["equity:AAPL"]},
        }));
        let study = with(&bars, &read, |cx| run::run(spec, cx)).expect("runs");
        let [gap] = &study.card.gaps[..] else {
            panic!("one gap: {}", study.card.text())
        };
        let tried: Vec<_> = gap.tried.iter().map(|t| t.provider).collect();
        assert_eq!(tried, [taji_alpaca::provider()], "{}", study.card.text());
    }

    /// A plane answering `rows` earnings rows in one part, `clamped` or not.
    struct Full {
        rows: usize,
        clamped: bool,
    }

    #[async_trait::async_trait]
    impl HistoryPlane for Full {
        async fn get(
            &self,
            g: &Get,
            _: &Policy,
            _: i64,
        ) -> Result<Result<taji_brokerage::Answer, taji_brokerage::Miss>, taji_brokerage::ReadError>
        {
            let rows: Vec<earnings::Row> = (0..self.rows)
                .map(|i| earnings::Row {
                    knowable_utc: MONDAY + i as i64,
                    ..earning(MONDAY, None, None)
                })
                .collect();
            Ok(Ok(taji_brokerage::Answer {
                product: g.product,
                parts: vec![taji_brokerage::Part {
                    tried: Vec::new(),
                    symbol: g.symbols.first().cloned(),
                    class: Some(taji_brokerage::InstrumentClass::Equity),
                    provider: Some(taji_alpaca::provider()),
                    source: taji_brokerage::Source::Vendor,
                    fetched_at_utc: None,
                    through_utc: None,
                    count: rows.len(),
                    clamped: self.clamped,
                    rows: taji_brokerage::Rows::Batch(earnings::to_batch(&rows).unwrap()),
                    error: None,
                    cost_usd: None,
                    segments: Vec::new(),
                }],
                missing: Vec::new(),
            }))
        }
    }

    #[test]
    fn a_read_of_exactly_the_limit_is_whole_unless_the_limit_cut_it() {
        let to = MONDAY + 86_400;
        let read = |limit: usize, at: Option<i64>, clamped: bool| {
            let g = Get {
                from: Some(MONDAY),
                at,
                limit: Some(limit),
                ..Get::new(DataProduct::Earnings, vec![crate::it("equity:AAPL")], to)
            };
            let plane = Full {
                rows: limit,
                clamped,
            };
            let served = hub_served(&plane, to)(&g);
            served
                .map(|parts| (parts.iter().map(|part| part.batch.num_rows())).sum::<usize>())
                .map_err(|unread| unread.why)
        };
        assert_eq!(read(MAX_LIMIT, Some(to), false), Ok(MAX_LIMIT));
        assert_eq!(
            read(MAX_LIMIT, Some(to), true),
            Err(
                "earnings holds more than 10000 rows in one read: narrow from_utc and to_utc"
                    .to_owned()
            )
        );
        // An ask naming its own limit asked for its first rows: the cut is its answer.
        assert_eq!(read(1, None, true), Ok(1));
    }

    fn quotes(rows: &[(f64, f64)]) -> Vec<Served> {
        use arrow::array::Float64Array;
        let column = |of: fn(&(f64, f64)) -> f64| {
            std::sync::Arc::new(Float64Array::from(rows.iter().map(of).collect::<Vec<_>>())) as _
        };
        vec![
            RecordBatch::try_from_iter([("bid", column(|r| r.0)), ("ask", column(|r| r.1))])
                .unwrap()
                .into(),
        ]
    }

    #[test]
    fn the_last_valid_quote_is_the_cost() {
        let (cost, _) =
            quoted(&quotes(&[(99.0, 101.0), (99.5, 100.5), (0.0, 1.0)])).expect("a quote");
        assert_eq!((cost.points, cost.ret), (Some(1.0), 0.01));
        assert!(quoted(&quotes(&[(0.0, 1.0), (101.0, 99.0)])).is_none());
        assert!(quoted(&[]).is_none());
    }

    /// The ten symbols a rank study ranks.
    fn sims() -> Vec<String> {
        (0..10).map(|k| format!("equity:SIM{k}")).collect()
    }

    /// `item`'s `iv_rank` rows at UTC seconds `at`, each its score.
    fn scores(item: &str, at: &[(i64, f64)]) -> RecordBatch {
        let rows: Vec<statistics::Row> = (at.iter())
            .map(|&(at, score)| statistics::Row {
                symbol: item.split(':').next_back().unwrap().into(),
                ts_event: at * NS,
                ts_init: at * NS,
                stat: Some(Stat::IvRank),
                price: Some(Decimal::try_from(score).unwrap()),
                ..Default::default()
            })
            .collect();
        statistics::to_batch(&rows).unwrap()
    }

    /// A table of `universe`'s `columns` ranked by column `by`, stored as `id`.
    fn ranked_table(
        dir: &Path,
        id: &str,
        universe: serde_json::Value,
        columns: serde_json::Value,
        by: &str,
    ) {
        let table = Table {
            id: id.into(),
            spec: serde_json::from_value(json!({"universe": universe, "columns": columns}))
                .unwrap(),
            rank: Some(serde_json::from_value(json!({"of": "t", "weights": {by: 1}})).unwrap()),
            title: String::new(),
            computed_utc: MONDAY,
            columns: Vec::new(),
            rows: Vec::new(),
            gaps: Vec::new(),
            assumed: Vec::new(),
            due: crate::study::runs::Due::Close,
        };
        std::fs::create_dir_all(dir.join(TABLES)).unwrap();
        std::fs::write(
            dir.join(TABLES).join(format!("{id}.json")),
            serde_json::to_vec(&table).unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn a_planted_score_that_leads_returns_is_recovered() {
        // Each week two of ten symbols score high at its Monday's midnight and
        // rise 1% a bar through it; the rest walk under 0.3% a bar.
        const WEEKS: usize = 50;
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        let mut next = || {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            seed >> 33
        };
        let winners: Vec<[usize; 2]> = (0..WEEKS)
            .map(|_| {
                let a = (next() % 10) as usize;
                [a, (a + 1 + (next() % 9) as usize) % 10]
            })
            .collect();
        let monday = |w: usize| MONDAY + (w * 7) as i64 * 86_400;
        let sims = sims();
        let mut bars_of: HashMap<String, Vec<OHLCV>> = HashMap::new();
        let mut rows_of: HashMap<String, RecordBatch> = HashMap::new();
        for (k, item) in sims.iter().enumerate() {
            let mut close = 100.0;
            let walk: Vec<OHLCV> = (0..WEEKS * 5)
                .map(|i| {
                    let noise = ((next() % 1_000) as f64 / 1_000.0 - 0.5) * 0.006;
                    close *= 1.0
                        + if winners[i / 5].contains(&k) {
                            0.01
                        } else {
                            noise
                        };
                    let d = |v: f64| px::from_f64(v).unwrap();
                    OHLCV {
                        time: monday(i / 5) + (i % 5) as i64 * 86_400,
                        open: d(close),
                        high: d(close),
                        low: d(close),
                        close: d(close),
                        volume: d(1_000.0),
                        ..OHLCV::default()
                    }
                })
                .collect();
            bars_of.insert(item.clone(), walk);
            let planted: Vec<(i64, f64)> = (0..WEEKS)
                .map(|w| {
                    (
                        monday(w),
                        if winners[w].contains(&k) {
                            90.0
                        } else {
                            10.0 + k as f64
                        },
                    )
                })
                .collect();
            rows_of.insert(item.clone(), scores(item, &planted));
        }
        let dir = tempfile::tempdir().unwrap();
        ranked_table(
            dir.path(),
            "table-planted",
            json!({"list": sims}),
            json!([{"statistic": "iv_rank"}]),
            "iv_rank",
        );
        let asked = RefCell::new(Vec::new());
        let read = |g: &Get| {
            if let Some(refused) = unquoted(g) {
                return refused;
            }
            asked.borrow_mut().push(g.at);
            Ok(vec![rows_of[&g.symbols[0].to_string()].clone().into()])
        };
        let bars = |key: &SubscriptionKey, _: i64, _: i64| {
            Ok(bars_of[&key.symbol.to_string()].clone().into())
        };
        let progress = RefCell::new(Vec::new());
        let host = IndicatorHost::of(defs::DEFS);
        let now = monday(WEEKS);
        let cx = run::Context {
            desk: DeskId::new(),
            dir: dir.path(),
            host: &host,
            lane: Lane::shared(),
            bars: &bars,
            rows: &read,
            hold: &run::alone,
            progress: &|_, done, of| {
                progress.borrow_mut().push((done, of));
                true
            },
            assumed: &[],
            world: &crate::plugin::readiness::World::default(),
            store: None,
            implied: None,
            now,
        };
        let spec = spec(json!({
            "events": {"rank": "table-planted", "top": 2, "each": "week"},
            "horizons": [5], "from_utc": MONDAY,
        }));
        let study = run::run(spec.clone(), &cx).expect("runs");
        let card = &study.card;
        let row = &card.rows[0];
        assert!(row.scored.all.n >= 30, "{}", card.text());
        assert_eq!(
            row.scored.all.test.map(|t| t.verdict),
            Some(stat::Verdict::MoreOften),
            "{}",
            card.text()
        );
        assert!(
            card.text().contains("more often than usual"),
            "{}",
            card.text()
        );
        assert_eq!(card.listed, None, "a rank's events are not the agent's");
        // Each period's table read as of that period's instant, and each period advanced done.
        let periods = periods(Each::Week, MONDAY, now);
        let mut ats: Vec<i64> = asked
            .into_inner()
            .into_iter()
            .map(|at| at.expect("as of"))
            .collect();
        ats.dedup();
        assert_eq!(ats, periods);
        let progress = progress.into_inner();
        let ranked: Vec<usize> = (progress.iter())
            .take(periods.len() + 1)
            .map(|&(done, _)| done)
            .collect();
        assert_eq!(ranked, (0..=periods.len()).collect::<Vec<_>>());
        assert!(progress.iter().all(|&(_, of)| of == periods.len()));
        let stored: serde_json::Value = serde_json::from_slice(
            &std::fs::read(
                dir.path()
                    .join(crate::desks_dir::STUDIES)
                    .join(format!("{}.json", study.id)),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            stored["spec"],
            serde_json::to_value(&spec).unwrap(),
            "read back as posted"
        );
        assert_eq!(
            (stored["done"].as_u64(), stored["of"].as_u64()),
            (Some(periods.len() as u64), Some(periods.len() as u64))
        );
    }

    /// A rank replay's per-period tables, each symbol's products read once
    /// ([`once_each`]), equal the tables of a read per period and symbol, on
    /// a plane that ranges and cuts as the hub does: bars inside `[from, to)`
    /// and whole at `to`, product rows knowable by the instant (C4): a beat
    /// knowable a second after a period's instant never enters it. OBV sums
    /// from the window's first bar, so it holds each period's `from`.
    ///
    /// What can still differ, not planted here: the wide read is one answer,
    /// from the provider covering the most (`technical.md` §5), where a
    /// period's own read might have fallen to another provider for a span the
    /// first lacks; a product row the hub ranges by a time at or past the
    /// period's `to` yet knowable by its instant enters; and a period before a
    /// symbol's first row reads as that column's "no row knowable" gap, not
    /// the per-period refusal's words.
    #[test]
    fn a_replay_reading_each_symbol_once_computes_each_periods_table() {
        use taji_brokerage::read::{BarsMeta, bars_part_batch};
        use taji_brokerage::reference::details;
        use taji_brokerage::{EquitySession, InstrumentClass};
        use taji_trading::hub::reference::cut_known;
        use taji_types::Timeframe;

        let bars = bars(1_300);
        let now = bars.last().unwrap().time + 86_400;
        let periods = periods(Each::Week, bars[1_200].time, bars[1_260].time);
        assert!(periods.len() >= 10, "{periods:?}");
        let symbols = ["equity:SIM0", "equity:SIM1"];
        let beat = |item: &str, knowable: i64, surprise: f64| earnings::Row {
            symbol: item.split(':').next_back().unwrap().into(),
            item: item.into(),
            knowable_utc: knowable,
            eps_surprise_pct: Decimal::try_from(surprise).ok(),
            ..Default::default()
        };
        let earnings_of = |item: &str| {
            let rows: Vec<earnings::Row> = (0..28)
                .map(|q| {
                    beat(
                        item,
                        bars[q * 45].time + 12 * 3_600,
                        if q % 3 == 0 { -1.0 } else { 2.0 },
                    )
                })
                .chain([beat(item, periods[4] + 1, 5.0)])
                .collect();
            earnings::to_batch(&rows).unwrap()
        };
        let details_of = |item: &str| {
            details::to_batch(&[details::Row {
                symbol: item.split(':').next_back().unwrap().into(),
                item: item.into(),
                knowable_utc: periods[6] + 1,
                next_earnings: Some(date(now + 30 * 86_400)),
                ..Default::default()
            }])
            .unwrap()
        };
        let asked = RefCell::new(Vec::new());
        let plane = |g: &Get| -> Result<Vec<Served>, Unread> {
            asked.borrow_mut().push(g.product);
            let item = g.symbols[0].to_string();
            let at = g.at.expect("every read is as of an instant");
            let batch = match g.product {
                DataProduct::Bars => {
                    let session =
                        EquitySession::default_for(InstrumentClass::Equity, Timeframe::Daily);
                    let ranged: Vec<OHLCV> = (bars.iter())
                        .filter(|b| g.from.is_none_or(|from| b.time >= from) && b.time < g.to)
                        .cloned()
                        .collect();
                    let symbol = g.symbols[0].key();
                    let (tf, class) = (Timeframe::Daily, InstrumentClass::Equity);
                    let kept = knowable::whole(tf, &symbol, class, session, ranged, g.to, now);
                    let mut known = knowable::stamps(tf, &symbol, class, session);
                    let stamps: Vec<i64> = kept.iter().map(|b| known(b.time)).collect();
                    let meta = BarsMeta {
                        symbol: item,
                        provider: None,
                        timeframe: tf,
                        adjustment: None,
                        dataset_id: None,
                    };
                    bars_part_batch(&meta, &kept, &stamps).unwrap()
                }
                DataProduct::Earnings => cut_known(&earnings_of(&item), at).unwrap(),
                DataProduct::Details => cut_known(&details_of(&item), at).unwrap(),
                _ => return Ok(Vec::new()),
            };
            Ok(vec![batch.into()])
        };
        let spec: crate::table::Spec = serde_json::from_value(json!({
            "universe": {"list": symbols},
            "columns": [
                "last",
                {"plot": "obv", "params": {}},
                {"plot": "roc", "params": {"length": 5}},
                {"fold": "count", "product": "earnings", "last": 8, "as": "beats",
                 "where": {"eps_surprise_pct": {"above": 0}}},
                {"statistic": "implied_move", "after": "next_earnings"},
            ],
        }))
        .unwrap();
        let (each, once) = with(&bars, &plane, |cx| {
            let cx = run::Context { now, ..*cx };
            let table = |at: i64, served: &dyn table::Reads| {
                let then = run::Context { now: at, ..cx };
                let none = |_: &str, _: usize, _: usize| true;
                table::table("t".into(), spec.clone(), at, served, &[], &then, &none)
                    .expect("computes")
                    .0
            };
            let each: Vec<Table> = periods.iter().map(|&at| table(at, &plane)).collect();
            let served = once_each(&plane, *periods.last().unwrap(), now);
            asked.borrow_mut().clear();
            let once: Vec<Table> = periods.iter().map(|&at| table(at, &served)).collect();
            (each, once)
        });
        for (k, (each, once)) in each.iter().zip(&once).enumerate() {
            assert_eq!(once, each, "period {k}");
            let filled = |row: &crate::table::TableRow| row.cells[..4].iter().all(Option::is_some);
            assert!(once.rows.iter().all(filled), "period {k}: {:?}", once.rows);
        }
        // The fold's cell is stamped with its newest row's instant.
        let newest = |k: usize| once[k].rows[0].cells[3].as_ref().map(|c| c.at_utc);
        assert!(newest(4) < Some(periods[4]), "{:?}", newest(4));
        assert_eq!(newest(5), Some(periods[4] + 1));
        let asked = asked.into_inner();
        for product in [
            DataProduct::Bars,
            DataProduct::Earnings,
            DataProduct::Details,
        ] {
            let n = asked.iter().filter(|&&p| p == product).count();
            assert_eq!(n, symbols.len(), "{product:?} read once a symbol");
        }
        assert!(
            asked.contains(&DataProduct::Statistics),
            "statistics read per period"
        );
    }

    /// A rank study ranked on fundamentals from a provider other than EDGAR
    /// says so on its card: the provider is its part's, not the row's.
    #[test]
    fn a_rank_on_fundamentals_not_from_edgar_is_named_not_point_in_time() {
        use taji_brokerage::reference::{FundamentalKind, Line, Period, Unit, fundamentals};
        let bars = bars(30);
        let roe = |item: &str, value: f64| {
            let row = fundamentals::Row {
                symbol: item.split(':').next_back().unwrap().into(),
                item: item.into(),
                knowable_utc: MONDAY,
                kind: Some(FundamentalKind::Ratios),
                period: Some(Period::Ttm),
                line: Some(Line::ReturnOnEquity),
                value: Decimal::try_from(value).ok(),
                unit: Some(Unit::Percent),
                ..Default::default()
            };
            fundamentals::to_batch(&[row]).unwrap()
        };
        let read = |g: &Get| {
            let item = g.symbols[0].to_string();
            let value = if item.ends_with("SIM0") { 10.0 } else { 20.0 };
            Ok(vec![Served {
                provider: Some(taji_yahoo::provider()),
                batch: roe(&item, value),
            }])
        };
        let dir = tempfile::tempdir().unwrap();
        ranked_table(
            dir.path(),
            "table-roe",
            json!({"list": ["equity:SIM0", "equity:SIM1"]}),
            json!([{"line": "return_on_equity", "as": "roe"}]),
            "roe",
        );
        let spec = spec(json!({
            "events": {"rank": "table-roe", "top": 1, "each": "week"},
            "horizons": [1], "from_utc": bars[5].time,
        }));
        let study = with(&bars, &read, |cx| {
            run::run(
                spec,
                &run::Context {
                    dir: dir.path(),
                    ..*cx
                },
            )
        })
        .expect("runs");
        let said = "Not point-in-time: fundamentals rows from yahoo.";
        assert_eq!(
            study.card.not_point_in_time.as_deref(),
            Some(said),
            "{}",
            study.card.text()
        );
        assert!(study.card.text().contains(said), "{}", study.card.text());
    }

    #[test]
    fn a_rank_study_refuses_a_reads_rows_by_c4() {
        let bars = bars(30);
        let dir = tempfile::tempdir().unwrap();
        ranked_table(
            dir.path(),
            "table-read",
            json!([{"item": "equity:SIM0"}]),
            json!([{"statistic": "iv_rank"}]),
            "iv_rank",
        );
        let no_rows = |_: &Get| Ok(Vec::new());
        let spec = spec(
            json!({"events": {"rank": "table-read", "top": 1, "each": "month"}, "from_utc": MONDAY}),
        );
        let why = with(&bars, &no_rows, |cx| {
            run::run(
                spec,
                &run::Context {
                    dir: dir.path(),
                    ..*cx
                },
            )
        })
        .unwrap_err();
        assert!(why.starts_with("C4: "), "{why}");
        assert!(
            !dir.path().join(crate::desks_dir::STUDIES).exists(),
            "nothing stored"
        );
    }

    /// A rank study ranks each period on the rows knowable by its instant
    /// (C4), whether a statistic's or those a study column's study reads.
    #[test]
    fn a_row_knowable_after_a_periods_instant_does_not_rank_there() {
        let bars = bars(30);
        // `columns` ranked by `by` over `rows_of` the two symbols: each period's top one.
        let top = |id: &str,
                   columns: serde_json::Value,
                   by: &str,
                   rows_of: [RecordBatch; 2],
                   periods: &[i64]| {
            let asked = RefCell::new(Vec::new());
            let read = |g: &Get| {
                asked.borrow_mut().push(g.at);
                let k = usize::from(g.symbols[0] == crate::it("equity:SIM1"));
                Ok(vec![rows_of[k].clone().into()])
            };
            let dir = tempfile::tempdir().unwrap();
            let list = json!({"list": ["equity:SIM0", "equity:SIM1"]});
            ranked_table(dir.path(), id, list, columns, by);
            let table = ranking(dir.path(), id).expect("a ranking");
            let ranked: Ranked =
                serde_json::from_value(json!({"rank": id, "top": 1, "each": "week"})).unwrap();
            let picked = with(&bars, &read, |cx| {
                let cx = run::Context {
                    dir: dir.path(),
                    ..*cx
                };
                picks(&ranked, &table, periods, &cx, &mut |_| true)
            })
            .expect("picks");
            let mut ats: Vec<i64> = (asked.into_inner().into_iter())
                .map(|at| at.expect("as of"))
                .collect();
            ats.dedup();
            assert_eq!(ats, periods, "{id}: each read as of its period");
            picked
        };
        let listed = |picks: &Picks| -> Vec<(String, i64)> {
            (picks.listed.iter())
                .map(|l| (l.symbol.to_string(), l.at_utc))
                .collect()
        };

        let weeks = periods(Each::Week, MONDAY, MONDAY + 21 * 86_400);
        // 2024-01-01 is a holiday: the week's first session opens Tuesday, 09:30 New York.
        assert_eq!(weeks[0], MONDAY + 86_400 + 14 * 3_600 + 30 * 60);
        assert_eq!(weeks.len(), 3);
        // SIM0 scores low until a high score knowable a second after the second period.
        let rows_of = [
            scores("equity:SIM0", &[(MONDAY, 10.0), (weeks[1] + 1, 99.0)]),
            scores("equity:SIM1", &[(MONDAY, 50.0)]),
        ];
        let statistic = json!([{"statistic": "iv_rank"}]);
        let picked = top("table-two", statistic, "iv_rank", rows_of, &weeks);
        assert_eq!(
            listed(&picked),
            [
                ("equity:SIM1".to_owned(), weeks[0]),
                ("equity:SIM1".to_owned(), weeks[1]),
                ("equity:SIM0".to_owned(), weeks[2]),
            ]
        );
        assert_eq!((picked.gaps.len(), picked.done), (0, 3));

        // From the week of 2024-01-15: opens on the 16th, the 22nd and the 29th.
        let weeks = periods(Each::Week, bars[10].time, bars[21].time);
        assert_eq!(weeks.len(), 3);
        let report = |item: &str, knowable: i64| earnings::Row {
            symbol: item.split(':').next_back().unwrap().into(),
            item: item.into(),
            knowable_utc: knowable,
            ..Default::default()
        };
        // Each reported once long before. SIM1 again a second before the second
        // period's open, its one-bar outcome closing after it, and a second
        // after it. Tied, SIM0 ranks first, by the universe's order.
        let rows_of = [
            earnings::to_batch(&[report("equity:SIM0", bars[2].time + 12 * 3_600)]).unwrap(),
            earnings::to_batch(&[
                report("equity:SIM1", bars[3].time + 12 * 3_600),
                report("equity:SIM1", weeks[1] - 1),
                report("equity:SIM1", weeks[1] + 1),
            ])
            .unwrap(),
        ];
        let study = json!({"events": {"product": "earnings"}, "horizons": [1]});
        let studied = json!([{"study": study, "field": "events", "as": "reports"}]);
        let picked = top("table-studied", studied, "reports", rows_of, &weeks);
        // SIM1's later reports count only once their row and bars are knowable: at the third period.
        assert_eq!(
            listed(&picked),
            [
                ("equity:SIM0".to_owned(), weeks[0]),
                ("equity:SIM0".to_owned(), weeks[1]),
                ("equity:SIM1".to_owned(), weeks[2]),
            ],
            "{:?}",
            picked.gaps
        );
    }

    /// A row's knowable instant is read as an alert reads it
    /// ([`crate::indicators::knowable_ns`]): a timestamp `knowable_utc` in
    /// its unit, rounded up to the second; a row with only `ts_utc` at it.
    #[test]
    fn a_knowable_column_is_read_in_its_unit_and_rounded_up() {
        use arrow::array::{Int64Array, TimestampMillisecondArray};
        use arrow::datatypes::{Field, Schema};
        let one = |name: &str, column: arrow::array::ArrayRef| {
            let schema = Schema::new(vec![Field::new(name, column.data_type().clone(), true)]);
            RecordBatch::try_new(std::sync::Arc::new(schema), vec![column]).unwrap()
        };
        let millis = TimestampMillisecondArray::from(vec![Some(10_000), Some(10_001), None]);
        assert_eq!(
            super::knowable(
                &one("knowable_utc", std::sync::Arc::new(millis)),
                DataProduct::Earnings
            ),
            Ok(vec![Some(10), Some(11), None])
        );
        let seconds = Int64Array::from(vec![Some(10), None]);
        assert_eq!(
            super::knowable(
                &one("ts_utc", std::sync::Arc::new(seconds)),
                DataProduct::Earnings
            ),
            Ok(vec![Some(10), None])
        );
    }

    /// A column on the tape (`tape=1s`) reads the tape's seconds as of each
    /// end, a row a second at most, so [`MAX_LIMIT`] seconds a read: four
    /// hours of quotes in two reads, neither past the limit.
    #[test]
    fn a_tape_column_reads_its_seconds_in_windows_the_limit_holds() {
        use taji_brokerage::read::{QuoteRow, TapedPrints, quotes_batch, trades_tape_batch};
        let column = |name: &str, column: &str| taji_pane_layout::ProductColumn {
            name: name.into(),
            column: column.into(),
            words: [("tape".to_string(), json!("1s"))].into(),
            label: None,
        };
        let spy = "equity:SPY".parse::<Subject>().unwrap();
        let second = |s: i64, buy: i64| TapedPrints {
            symbol: "SPY".into(),
            ts_init: s * 1_000_000_000,
            buy_volume: Decimal::from(buy),
            ..TapedPrints::default()
        };
        let read = |g: &Get| {
            assert_eq!(g.words.get("tape").map(String::as_str), Some("1s"));
            Ok(vec![
                trades_tape_batch(&[second(MONDAY + 1, 5), second(MONDAY + 2, 7)]).into(),
            ])
        };
        let volume = column("trades", "buy_volume");
        assert_eq!(
            super::column(&volume, &spy, MONDAY, &[MONDAY + 1, MONDAY + 3], &read),
            Ok(vec![5.0, 7.0])
        );

        let reads = RefCell::new(Vec::new());
        let read = |g: &Get| {
            let from = g.from.unwrap();
            reads.borrow_mut().push((from, g.to));
            let rows: Vec<_> = (from..g.to)
                .map(|s| QuoteRow {
                    symbol: "SPY".into(),
                    ts_init: s * 1_000_000_000,
                    bid: Some(Decimal::from(s - MONDAY)),
                    ..QuoteRow::default()
                })
                .collect();
            assert!(rows.len() <= MAX_LIMIT, "clamped");
            Ok(vec![quotes_batch(&rows).into()])
        };
        let bid = column("quotes", "bid");
        let end = MONDAY + 4 * 3_600;
        assert_eq!(
            super::column(&bid, &spy, MONDAY, &[end - 1], &read),
            Ok(vec![(4 * 3_600 - 1) as f64])
        );
        let reads = reads.into_inner();
        assert_eq!(reads.len(), 2, "{reads:?}");
        assert_eq!(reads[0], (MONDAY, MONDAY + MAX_LIMIT as i64));
    }

    /// `toy-k3.levels`, registered once: a plugin product taking no word,
    /// its rows a knowable instant, a time, a `call_wall` and a `net`.
    fn levels() -> DataProduct {
        use arrow::datatypes::{Field, Schema};
        static LEVELS: std::sync::OnceLock<DataProduct> = std::sync::OnceLock::new();
        *LEVELS.get_or_init(|| {
            let schema = std::sync::Arc::new(Schema::new(vec![
                Field::new("knowable_utc", DataType::Int64, false),
                Field::new("ts_utc", DataType::Int64, false),
                Field::new("call_wall", DataType::Float64, true),
                Field::new("net", DataType::Float64, true),
            ]));
            crate::plugin::declare_product_words("toy-k3.levels", Vec::new());
            DataProduct::register("toy-k3.levels", "Toy levels.", &[], schema).expect("registers")
        })
    }

    /// The bars whose close crosses a planted wall.
    const PLANTED: [usize; 4] = [10, 20, 30, 40];

    /// `toy-k3.levels` rows over `bars` closing at `ends`, oldest first: a
    /// wall far above price; at each planted bar's open a wall at 0, which
    /// price crosses up through at its close; back above two seconds after
    /// that close, with `net` +1 then -1 in turn. With `late`, that bar's
    /// wall row is stamped at its open but knowable a second after its close.
    fn planted(
        bars: &[taji_indicators::stream::Bar],
        ends: &[i64],
        late: Option<usize>,
    ) -> Vec<serde_json::Value> {
        let row = |knowable: i64, ts: i64, wall: f64, net: f64| json!({"knowable_utc": knowable, "ts_utc": ts, "call_wall": wall, "net": net});
        let mut rows = vec![row(bars[0].time, bars[0].time, 1_000.0, 0.0)];
        for (n, &p) in PLANTED.iter().enumerate() {
            let open = bars[p].time;
            let knowable = if late == Some(p) { ends[p] + 1 } else { open };
            let net = if n % 2 == 0 { 1.0 } else { -1.0 };
            rows.push(row(knowable, open, 0.0, 0.0));
            rows.push(row(ends[p] + 2, ends[p] + 2, 1_000.0, net));
        }
        rows.sort_by_key(|row| row["knowable_utc"].as_i64());
        rows
    }

    /// A reader serving `rows` of `toy-k3.levels` as the hub cuts a read:
    /// stamped in `[from, to)` and knowable by `at`; each read limited.
    fn levels_reader(rows: Vec<serde_json::Value>) -> impl Fn(&Get) -> Result<Vec<Served>, Unread> {
        let product = levels();
        move |g| {
            if let Some(refused) = unquoted(g) {
                return refused;
            }
            assert_eq!(g.limit, Some(MAX_LIMIT), "a page");
            let n = |row: &serde_json::Value, c: &str| row[c].as_i64().expect("an instant");
            let kept: Vec<_> = (rows.iter())
                .filter(|row| g.from.is_none_or(|from| n(row, "ts_utc") >= from))
                .filter(|row| n(row, "ts_utc") < g.to)
                .filter(|row| g.at.is_none_or(|at| n(row, "knowable_utc") <= at))
                .cloned()
                .collect();
            Ok(vec![product.batch(&json!(kept)).expect("a batch").into()])
        }
    }

    fn wall(when: &str) -> serde_json::Value {
        json!({"symbol": "equity:AAPL", "when": when, "of": "price", "session": "regular",
            "price": {"product": {"name": "toy-k3.levels", "column": "call_wall"}}})
    }

    /// AAPL's series under `spec`, and `bars` on it with their ends.
    fn classified(
        bars: &[OHLCV],
        spec: &Spec,
    ) -> (SubscriptionKey, Vec<taji_indicators::stream::Bar>, Vec<i64>) {
        let key = run::plan(spec, MONDAY)
            .expect("plans")
            .key(crate::it("equity:AAPL"));
        let (bars, ends) = crate::indicators::classified_on(&key, bars);
        (key, bars, ends)
    }

    /// A trigger on a product's column is judged at each bar's close on the
    /// row knowable by it (C4). As a study's events, every planted crossing
    /// is one, and one whose row was knowable only after its close is none.
    /// As a feature it is 1 where it fires at the entry bar's close, else 0.
    /// As a `touches` level it is the wall each event crossed: the walls move
    /// between events, each touched or not on its own, so neither the newest
    /// wall nor any one wall scores alike; a column the trigger does not read
    /// is C4's refusal.
    #[test]
    fn a_trigger_on_a_products_column_reads_it_at_each_close_as_event_feature_and_level() {
        let bars = bars(60);
        let crossing = spec(json!({"events": {"trigger": wall("crosses_up")}, "horizons": [1]}));
        let (key, closed, ends) = classified(&bars, &crossing);
        let Events::Trigger { trigger, .. } = &crossing.events else {
            unreachable!("a trigger");
        };
        for (late, fired) in [(None, &PLANTED[..]), (Some(30), &[10, 20, 40][..])] {
            let read = levels_reader(planted(&closed, &ends, late));
            let got = with(&bars, &read, |cx| {
                run::fires(trigger, &key, &closed, &ends, &cx.reads())
                    .expect("replays")
                    .0
            });
            assert_eq!(got, fired, "late {late:?}");
            let study = with(&bars, &read, |cx| run::run(crossing.clone(), cx)).expect("runs");
            assert_eq!(
                study.card.rows[0].scored.events,
                fired.len(),
                "late {late:?}: {}",
                study.card.text()
            );
        }

        let net = json!({"symbol": "equity:AAPL", "when": "above", "price": 0, "session": "regular",
            "of": {"product": {"name": "toy-k3.levels", "column": "net"}}});
        let split = spec(
            json!({"events": {"trigger": wall("crosses_up")}, "horizons": [1],
            "splits": [{"of": {"trigger": net}, "above": 0}]}),
        );
        let read = levels_reader(planted(&closed, &ends, None));
        let study = with(&bars, &read, |cx| run::run(split, cx)).expect("runs");
        let sides: Vec<(bool, usize)> = (study.card.splits[0].rows.iter())
            .map(|row| (row.above, row.scored.events))
            .collect();
        assert_eq!(sides, [(true, 2), (false, 2)], "{}", study.card.text());

        let touching = |column: &str| {
            spec(
                json!({"events": {"trigger": wall("crosses_up")}, "horizons": [1],
                "hit": {"touches": {"level": {"column": column}}}}),
            )
        };
        assert!(run::plan(&touching("call_wall"), MONDAY).is_ok());
        let row = |knowable: i64, wall: f64| json!({"knowable_utc": knowable, "ts_utc": knowable, "call_wall": wall, "net": 0.0});
        let mut rows = vec![row(closed[0].time, 1_000.0)];
        // Each crossing's bar, and whether its wall is the next bar's close.
        for (p, touched) in [(10, true), (21, false), (30, true), (44, false)] {
            let wall = if touched {
                closed[p + 1].close
            } else {
                closed[p].close - 50.0
            };
            rows.push(row(closed[p].time, wall));
            rows.push(row(ends[p] + 2, 1_000.0));
        }
        let read = levels_reader(rows);
        let study = with(&bars, &read, |cx| run::run(touching("call_wall"), cx)).expect("runs");
        let scored = &study.card.rows[0].scored;
        assert_eq!(
            (scored.events, scored.all.hits),
            (4, 2),
            "{}",
            study.card.text()
        );
        let why = run::plan(&touching("net"), MONDAY).expect_err("refused");
        assert!(
            why.starts_with("C4: net would be read as it is now"),
            "{why}"
        );
    }

    /// An alert on a product's column fires live (the store's one-pick read,
    /// `replot`, `trip`) on the closed bars its replay fires on, a late row
    /// included. What stays different: live judges each close once, with
    /// the rows the store held then; a replay reads every row as of the span's
    /// end and cuts each bar at its close. Here the store holds every row
    /// before the first close is judged, so the two must agree.
    #[test]
    fn a_product_replay_fires_on_the_closes_the_watch_pass_fires_on() {
        use crate::indicators::tests::{engine, live_on, pass_on, until};
        use crate::indicators::{ProductAnswer, Store};
        let product = levels();
        let all = bars(60);
        let host = IndicatorHost::of(defs::DEFS);
        let desk = DeskId::new();
        let mut body = wall("crosses_up");
        body["interval"] = "D".into();
        body["trigger"] = "every".into();
        let (mut trigger, alert) =
            crate::watches::adding(&serde_json::from_value(body).expect("a body"), 0)
                .expect("takes");
        crate::watches::bind(
            &mut trigger,
            &alert,
            &crate::watches::Sets::new(),
            true,
            0,
            &host,
            desk,
            taji_pane_layout::desk::BarSession::Regular,
            false,
        )
        .expect("binds");
        let mut watch = crate::watches::new(trigger, alert, 0);
        let watched = crate::watches::watched(desk, std::slice::from_ref(&watch));
        let series = watched[0].series.clone();
        let (closed, ends) = crate::indicators::classified_on(&series, &all);
        let rows = planted(&closed, &ends, Some(30));

        let mut store = Store::new(host.clone());
        store.set_watched(watched);
        let held = rows.clone();
        store.set_read_products(std::sync::Arc::new(move |_, _, _, from| {
            let rows: Vec<_> = (held.iter())
                .filter(|row| row["ts_utc"].as_i64() >= Some(from))
                .cloned()
                .collect();
            Ok(ProductAnswer {
                batches: vec![product.batch(&json!(rows)).expect("a batch")],
                ..Default::default()
            })
        }));
        let first = 5;
        let (mut engine, _) = engine(&all[..first], &[]);
        let now = std::time::Instant::now();
        let read = |s: &Store| match s.watched(watch.id, 1, "call_wall") {
            Some(Ok((rows, _))) => rows.iter().any(|v| v.is_finite()),
            _ => false,
        };
        until(
            &mut store,
            &series,
            &engine,
            now,
            "the rows never arrived",
            read,
        );
        let zone = crate::watches::zone("America/New_York");
        let mut walls = Vec::new();
        let mut poll = |store: &mut Store, engine: &taji_chart::ChartEngine, k: usize| {
            pass_on(store, &series, &[(1, engine)], now);
            let spot = px::to_f64(all[k].close);
            let plots = crate::watches::slots(store, &mut watch);
            let (why, closes) = crate::watches::replot(&mut watch, plots, Some(spot), &host, desk);
            assert_eq!(why, None, "bar {k}");
            walls.push((k, watch.level));
            crate::watches::trip(&mut watch, spot, &closes, all[k].time, &zone).is_some()
        };
        assert!(
            !poll(&mut store, &engine, first - 1),
            "the first poll seeds"
        );
        let mut live = Vec::new();
        for (k, &o) in all.iter().enumerate().skip(first) {
            live_on(&mut store, &mut engine, &series, o, true);
            if poll(&mut store, &engine, k) {
                live.push(k);
            }
        }
        assert_eq!(
            live,
            [10, 20, 40],
            "the late row's crossing fires nothing live"
        );

        let read = levels_reader(rows);
        let replayed = with(&all, &read, |cx| {
            run::fires(&watch.trigger, &series, &closed, &ends, &cx.reads())
                .expect("replays")
                .0
        });
        let replayed: Vec<_> = replayed.into_iter().filter(|&k| k >= first).collect();
        assert_eq!(replayed, live, "live walls by bar: {walls:?}");
    }

    /// `toy-s2.marks`, registered once: a networked plugin's product, its
    /// rows a knowable instant, a time and the kernel's `stated`.
    fn marks() -> DataProduct {
        use arrow::datatypes::{Field, Schema};
        static MARKS: std::sync::OnceLock<DataProduct> = std::sync::OnceLock::new();
        *MARKS.get_or_init(|| {
            let schema = std::sync::Arc::new(Schema::new(vec![
                Field::new("knowable_utc", DataType::Int64, false),
                Field::new("ts_utc", DataType::Int64, false),
                Field::new("stated", DataType::Boolean, false),
            ]));
            crate::plugin::declare_product_words("toy-s2.marks", Vec::new());
            DataProduct::register("toy-s2.marks", "Toy marks.", &[], schema).expect("registers")
        })
    }

    /// A study over a source's rows, some stated: an event from a stated row
    /// marks its card, which leads with the sentence, and the count since
    /// Keep skips those events, counting the pushed rows' as though no row
    /// were stated; with none stated, neither.
    #[test]
    fn an_event_from_a_stated_row_marks_its_study_and_since_kept_skips_it() {
        let bars = bars(60);
        let carried = run::Carried {
            kept_utc: Some(bars[30].time),
            ..run::Carried::default()
        };
        let product = marks();
        let fifths = |stated: &[usize]| -> Vec<(usize, bool)> {
            (1..12)
                .map(|i| (i * 5, stated.contains(&(i * 5))))
                .collect()
        };
        for (case, horizon, rows, events, marked, since) in [
            ("two of eleven stated", 1, fifths(&[35, 45]), 11, true, 3),
            ("none stated", 1, fifths(&[]), 11, false, 5),
            (
                "a stated event holding the one position over a pushed one",
                5,
                vec![(32, true), (34, false)],
                1,
                true,
                1,
            ),
        ] {
            let spec = spec(json!({
                "events": {"product": "toy-s2.marks", "symbols": ["equity:AAPL"]},
                "horizons": [horizon],
            }));
            let rows: Vec<serde_json::Value> = (rows.into_iter())
                .map(|(i, stated)| {
                    let t = bars[i].time;
                    json!({"knowable_utc": t, "ts_utc": t, "stated": stated})
                })
                .collect();
            let read =
                move |_: &Get| Ok(vec![product.batch(&json!(rows)).expect("a batch").into()]);
            let study = with(&bars, &read, |cx| run::run_as(spec, &carried, cx)).expect("runs");
            let card = &study.card;
            let text = card.text();
            assert_eq!(card.rows[0].scored.events, events, "{case}: {text}");
            assert_eq!(
                card.stated.as_deref(),
                marked.then_some(stat::STATED),
                "{case}: {text}"
            );
            assert_eq!(
                text.lines().next() == Some(stat::STATED),
                marked,
                "{case}: {text}"
            );
            let counted = card.since_kept.as_ref().map(|s| s.n);
            assert_eq!(counted, Some(since), "{case}: {text}");
        }
    }

    /// The card of a study over `toy-s2.marks` under `world`, its bars
    /// served by `fakefeed` and its rows by `toy-s2`.
    fn marks_card(world: &crate::plugin::readiness::World) -> super::super::card::Card {
        let bars = bars(60);
        let spec = spec(json!({
            "events": {"product": "toy-s2.marks", "symbols": ["equity:AAPL"]},
            "horizons": [1],
        }));
        let product = marks();
        let rows: Vec<serde_json::Value> = (1..12)
            .map(|i| {
                let t = bars[i * 5].time;
                json!({"knowable_utc": t, "ts_utc": t, "stated": false})
            })
            .collect();
        let plugin = ProviderId::register("toy-s2").unwrap();
        let read_rows = move |_: &Get| {
            Ok(vec![Served {
                provider: Some(plugin),
                batch: product.batch(&json!(rows)).expect("a batch"),
            }])
        };
        let feed = ProviderId::register("fakefeed").unwrap();
        let read = |_: &SubscriptionKey, _: i64, _: i64| {
            Ok(run::Bars {
                ohlcv: bars.clone(),
                provider: Some(feed),
            })
        };
        let host = IndicatorHost::of(defs::DEFS);
        let dir = tempfile::tempdir().unwrap();
        let cx = run::Context {
            desk: DeskId::new(),
            dir: dir.path(),
            host: &host,
            lane: Lane::shared(),
            bars: &read,
            rows: &read_rows,
            hold: &run::alone,
            progress: &|_, _, _| true,
            assumed: &[],
            world,
            store: None,
            implied: None,
            now: bars.last().expect("bars").time + 86_400,
        };
        let card = run::run(spec, &cx).expect("runs").card;
        assert_eq!(card.rows[0].scored.events, 11, "{}", card.text());
        card
    }

    /// A study over a plugin's product names among its card's tools a written
    /// one's seated version and a process one by its id, `taji` by origin
    /// where this build shipped it; and among its providers that of its bars,
    /// not the plugin's own id.
    #[test]
    fn a_study_over_a_plugins_product_names_the_plugin_among_its_tools() {
        use crate::badge::Sourced;
        use crate::catalog::Origin;
        use crate::plugin::readiness::{World, Writing};
        let written = World {
            written: vec![Writing {
                product: "toy-s2.marks".into(),
                name: "toy-s2@3".into(),
                reach: None,
                checking: None,
                unlinked: None,
            }],
            ..Default::default()
        };
        let manifest = taji_plugin::Manifest::parse(
            "id = \"toy-s2\"\nname = \"Toy\"\nversion = \"0.1.0\"\n\n[process]\nrun = [\"main.ts\"]\n\n[process.bun]\n",
        );
        let process = |shipped: &[&str]| World {
            plugins: vec![manifest.clone()],
            shipped: shipped.iter().map(ToString::to_string).collect(),
            ..Default::default()
        };
        for (world, tool, origin, said) in [
            (
                written,
                Sourced::written("toy-s2@3".into(), None),
                Origin::Yours,
                "Read toy-s2@3, written on this machine",
            ),
            (
                process(&["toy-s2"]),
                Sourced::plugin("toy-s2".into(), true),
                Origin::Taji,
                "Read toy-s2: computed by toy-s2, not a Taji study",
            ),
            (
                process(&[]),
                Sourced::plugin("toy-s2".into(), false),
                Origin::Plugin,
                "Read toy-s2: computed by toy-s2, not a Taji study",
            ),
        ] {
            let card = marks_card(&world);
            assert_eq!(card.sources.providers, ["fakefeed"], "{origin:?}");
            assert_eq!(card.sources.tools, [tool], "{origin:?}");
            assert_eq!(card.sources.tools[0].origin, origin);
            assert_eq!(card.sources.tools[0].said.as_deref(), Some(said));
        }
    }

    #[test]
    fn a_whole_number_cell_is_a_json_integer_and_a_fraction_stays_a_float() {
        use arrow::array::{Float64Array, Int64Array};
        let batch = RecordBatch::try_from_iter([
            (
                "ts_utc",
                std::sync::Arc::new(Int64Array::from(vec![1_796_394_600]))
                    as arrow::array::ArrayRef,
            ),
            (
                "call_wall",
                std::sync::Arc::new(Float64Array::from(vec![5_000.5])),
            ),
            ("net", std::sync::Arc::new(Float64Array::from(vec![1e16]))),
        ])
        .unwrap();
        let row = objects(&[batch], levels()).unwrap().remove(0);
        assert_eq!(serde_json::to_string(&row["ts_utc"]).unwrap(), "1796394600");
        assert_eq!(serde_json::to_string(&row["call_wall"]).unwrap(), "5000.5");
        assert!(row["net"].is_f64(), "beyond 2^53 a float stays a float");
    }
}
