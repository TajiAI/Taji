//! A process's `[[sources]]` row as a hub source: [`facts`] makes the row's
//! [`Facts`], and [`Remote`] answers each history read with a `read` call to
//! the process, files [`Bars`] as its seat's bars client, and opens each live
//! read on its [`Streams`]; either way the process's rows are the product's
//! canonical rows (`schema/taji.json`'s row `$defs`, or its plugin's own
//! `[[products]]` columns), typed here by one function per span for every
//! process source. A `[sign_in]` row's process
//! is greeted with its login's markers ([`Signed`]), and is recycled onto
//! each login the hub seats or checks.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock};

use arrow::datatypes::{DataType, Field, Schema};
use rust_decimal::Decimal;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value, json};
use taji_plugin::Cx;
use taji_plugin::vendor::brokerage::chain::{ChainRow, bare_underlying, roots_of};
use taji_plugin::vendor::brokerage::data_request::{Access, CostClass, Interval, ProviderCap};
use taji_plugin::vendor::brokerage::egress::{Login, LoginId};
use taji_plugin::vendor::brokerage::read::{dec_mantissa, fills_of, ns_string, open_end};
use taji_plugin::vendor::brokerage::{
    Aggressor, BarEvent, BrokerageError, DataProduct, EquitySession, HistoricalData,
    InstrumentClass, LiveStream, ProviderId, QuoteTick, StreamStatus, Subject, TradeTick,
    adjustment_of_word, adjustment_word, reference,
};
use taji_plugin::vendor::chain::{ChainWindow, chain_body};
use taji_plugin::vendor::types::canonical::ValidationError;
use taji_plugin::vendor::types::{Adjustment, OHLCV, Timeframe, validate_bars};
use taji_plugin::vendor::{
    DownState, Downed, Facts, KeyVerdict, OrderAction, OrderEvent, Pair, Plan, ProductKey, Rows,
    Seated, Source, Span, TickAsk, TickEvent, TickTx, Unit, VendorError, Words, read, ticks,
    vendor_error,
};
use taji_plugin::{
    ColumnType, Manifest, ProductDecl, Refusal, Shape, SignInDecl, SourceDecl, WordType,
    async_trait,
};
use tokio::sync::broadcast;
use tokio::task::AbortHandle;

use crate::process::{ReadAsk, Teller, clip, lock};
use crate::stream::Streams;
use crate::{Process, Told};

/// What a process source may serve: each product whose rows schema/taji.json
/// states, at each span, of the classes its rows are; one row a (product, span).
pub const SERVED: &[(DataProduct, Span, &[InstrumentClass])] = &[
    (
        DataProduct::IndexDaily,
        Span::History,
        &[InstrumentClass::Index],
    ),
    (DataProduct::Bars, Span::History, &InstrumentClass::ALL),
    (DataProduct::Bars, Span::Live, &InstrumentClass::ALL),
    (DataProduct::Quotes, Span::Live, &InstrumentClass::ALL),
    (DataProduct::Quotes, Span::Now, &InstrumentClass::ALL),
    (DataProduct::Depth, Span::Now, &InstrumentClass::ALL),
    (DataProduct::Depth, Span::Live, &InstrumentClass::ALL),
    (
        DataProduct::Chains,
        Span::History,
        &[InstrumentClass::Option],
    ),
    (DataProduct::Trades, Span::Live, &InstrumentClass::ALL),
    (
        DataProduct::Earnings,
        Span::History,
        &[InstrumentClass::Equity],
    ),
];

/// A span's manifest word.
fn word(span: Span) -> &'static str {
    match span {
        Span::History => "history",
        Span::Live => "live",
        Span::Now => "now",
    }
}

/// The least and default `permits`: the gate's bulk lanes hold half of them.
const PERMITS: u16 = 2;

/// `decl`'s product, `<plugin id>.<name>`, registered on its columns.
///
/// # Errors
/// [`DataProduct::register`]'s.
pub(crate) fn product(manifest: &Manifest, decl: &ProductDecl) -> Result<DataProduct, String> {
    let list = |item| DataType::List(Arc::new(Field::new("item", item, false)));
    let columns = decl.columns.iter().map(|c| {
        let dtype = match c.r#type {
            ColumnType::String => DataType::Utf8,
            ColumnType::Int => DataType::Int64,
            ColumnType::Float => DataType::Float64,
            ColumnType::Decimal => taji_plugin::vendor::brokerage::read::DEC,
            ColumnType::Bool => DataType::Boolean,
            ColumnType::Date => DataType::Date32,
            ColumnType::ListFloat => list(DataType::Float64),
            ColumnType::ListDecimal => list(taji_plugin::vendor::brokerage::read::DEC),
            ColumnType::ListInt => list(DataType::Int64),
        };
        let mut meta = std::collections::HashMap::new();
        if let Some(unit) = c.unit {
            let word = match unit {
                taji_plugin::Unit::Price => "price",
                taji_plugin::Unit::Usd => "usd",
                taji_plugin::Unit::Shares => "shares",
                taji_plugin::Unit::Contracts => "contracts",
                taji_plugin::Unit::Ratio => "ratio",
                taji_plugin::Unit::Percent => "percent",
                taji_plugin::Unit::Count => "count",
            };
            meta.insert("unit".to_string(), word.to_string());
        }
        if c.estimated {
            meta.insert("estimated".to_string(), "true".to_string());
        }
        if let Some(doc) = &c.doc {
            meta.insert("doc".to_string(), doc.clone());
        }
        let mut field = Field::new(&c.name, dtype, c.nullable);
        if !meta.is_empty() {
            field = field.with_metadata(meta);
        }
        field
    });
    let mut schema_meta = std::collections::HashMap::from([(
        "computed_by".to_string(),
        json!({ "plugin": manifest.id, "version": manifest.version }).to_string(),
    )]);
    if let Some(model) = &decl.model {
        schema_meta.insert("model".to_string(), model.clone());
    }
    let words: Vec<(String, String)> = (decl.words.iter())
        .filter(|w| !decl.figure_words().any(|f| f == w.name))
        .map(|w| {
            let default = match &w.default {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            (w.name.clone(), default)
        })
        .collect();
    DataProduct::register(
        &format!("{}.{}", manifest.id, decl.name),
        &decl.description,
        &words,
        Arc::new(Schema::new_with_metadata(
            columns.chain(kernels()).collect::<Vec<_>>(),
            schema_meta,
        )),
    )
}

/// The columns the kernel serves after a plugin product's own, in order.
fn kernels() -> [Field; 4] {
    let [knowable, recorded, version, stated] = taji_plugin::KERNELS;
    let doc = |name: &str, dtype, doc: &str| {
        Field::new(name, dtype, false).with_metadata(std::collections::HashMap::from([(
            "doc".to_string(),
            doc.to_string(),
        )]))
    };
    [
        doc(
            knowable,
            DataType::Int64,
            "The kernel's: when the row was knowable, epoch seconds.",
        ),
        doc(
            recorded,
            DataType::Boolean,
            "The kernel's: true where served from its store.",
        ),
        doc(
            version,
            DataType::Utf8,
            "The kernel's: the plugin version that computed the row.",
        ),
        doc(
            stated,
            DataType::Boolean,
            "The kernel's: true where knowable_utc is the time its source states, which Taji cannot check.",
        ),
    ]
}

/// A plugin's own product as the kernel serves it: each row stamped with
/// the kernel's columns, one row an instant but on `marks`, the first held,
/// and its rows recorded where it declares `store`; read from them alone
/// where its source declares no `history`.
#[derive(Clone)]
pub(crate) struct Own {
    product: DataProduct,
    version: String,
    /// Whether a second row at one instant is dropped: a shaped product's,
    /// but a `marks` one's.
    single: bool,
    /// The column a row's instant is: `ts_ms` where declared, else `ts_utc`.
    instant: &'static str,
    store: bool,
    /// Whether its source declares `history` for it: the process is asked the
    /// span the store does not hold.
    history: bool,
    /// Its `piece_s`: the longest span one `history` call is asked, at `span_default`.
    piece: Option<i64>,
    /// Its int word `span_ms`'s default, where it declares one: `piece_s` is then
    /// counted in columns of it ([`Own::piece_at`]).
    span_default: Option<i64>,
    /// Its `reach_s`: how far before now `history` is asked at all.
    reach: Option<i64>,
    /// Whether its plugin holds `net.hosts` or `[sign_in]`: its `history` rows
    /// are then knowable at the instant they state ([`Own::answered`]).
    reaches: bool,
    /// Where its rows served and refused are told ([`Told::Rows`]).
    teller: Teller,
}

impl Own {
    /// The longest span one `history` call of `ask` is asked: `piece_s` columns of its
    /// `span_ms` where the product declares that word, else `piece_s` seconds.
    fn piece_at(&self, ask: &Unit) -> Option<i64> {
        let piece = self.piece?;
        let Some(default) = self.span_default else {
            return Some(piece);
        };
        let span = (ask.words.get("span_ms"))
            .and_then(|ms| ms.parse::<i64>().ok())
            .unwrap_or(default);
        Some((piece.saturating_mul(span) / default).max(1))
    }

    /// `rows`, a process's, each with the kernel's columns: knowable at
    /// `knowable(row)`, computed by this version, not recorded, `stated` as given.
    ///
    /// # Errors
    /// `row <i>: <why>`, a row that is no object or states a kernel's column.
    fn stamped(
        &self,
        rows: &Value,
        knowable: impl Fn(&Map<String, Value>) -> i64,
        stated: bool,
    ) -> Result<Vec<Value>, String> {
        let [knowable_col, recorded, version, stated_col] = taji_plugin::KERNELS;
        let rows = rows.as_array().ok_or("rows: not an array")?;
        (rows.iter().enumerate())
            .map(|(i, row)| {
                let mut row = row
                    .as_object()
                    .ok_or_else(|| format!("row {i}: not an object"))?
                    .clone();
                if let Some(k) = (taji_plugin::KERNELS.iter()).find(|k| row.contains_key(**k)) {
                    return Err(format!("row {i}: no column {k}"));
                }
                row.insert(knowable_col.into(), knowable(&row).into());
                row.insert(recorded.into(), false.into());
                row.insert(version.into(), self.version.clone().into());
                row.insert(stated_col.into(), stated.into());
                Ok(Value::Object(row))
            })
            .collect()
    }

    /// When `row` of a `history` answer received at `receipt` was knowable, `known`
    /// what its call consumed: where its plugin reaches a host, the instant it states,
    /// floored at its inputs and capped at the receipt; else the latest of its instant
    /// and its inputs, or the receipt where it consumed none. A row with no `ts_utc`
    /// is `i64::MAX`, for the batch to refuse.
    fn answered(&self, row: &Map<String, Value>, known: Option<&Knowable>, receipt: i64) -> i64 {
        let Some(ts_utc) = row.get("ts_utc").and_then(Value::as_i64) else {
            return i64::MAX;
        };
        let bound = (row.get(self.instant).and_then(Value::as_i64))
            .filter(|_| self.instant == "ts_ms")
            .unwrap_or_else(|| ts_utc.saturating_mul(1000).saturating_add(999));
        let consumed = known.map(|known| known.at(ts_utc, bound));
        if self.reaches {
            consumed.unwrap_or(ts_utc).min(receipt)
        } else {
            consumed.unwrap_or(receipt)
        }
    }

    fn instant_of(&self, row: &Value) -> Option<i64> {
        row[self.instant].as_i64()
    }

    /// `served` rows of `rows`, an answer or a push, told served; or its
    /// refusal, told with each row `rows` held.
    fn counted(&self, served: Result<usize, &String>, rows: &Value, read: Option<ReadAsk>) {
        let (served, refused) = match served {
            Ok(n) => (n, None),
            Err(why) => (0, Some((rows.as_array().map_or(1, Vec::len), why.clone()))),
        };
        self.teller.tell(Told::Rows {
            product: self.product.wire().to_string(),
            served,
            refused,
            read,
        });
    }

    /// `rows`, one an instant but on `marks`: a row at an instant `seen`
    /// holds is logged as `plugin`'s and dropped, and each kept row's instant
    /// joins `seen`.
    fn first_at_instants(&self, plugin: &str, seen: &mut HashSet<i64>, rows: &mut Vec<Value>) {
        if !self.single {
            return;
        }
        rows.retain(|row| {
            let Some(at) = self.instant_of(row) else {
                return true;
            };
            let first = seen.insert(at);
            if !first {
                log::warn!(
                    "plugin {plugin}: a second {} row at {} {at}, dropped: one row an instant",
                    self.product.wire(),
                    self.instant
                );
            }
            first
        });
    }
}

/// A plugin's own products ([`Own`]), and what each open `read` call has
/// consumed: every `get` answered while it was open that names its item, or,
/// naming no open call's item, every `get` then.
#[derive(Default)]
pub(crate) struct Owns {
    owns: Vec<Own>,
    open: Mutex<(u64, BTreeMap<u64, Consumed>)>,
}

/// What one `read` call consumed: the newest stamp of each answer [`rows::inputs`] placed
/// no row of on time, and each input instant (UTC ms) with its newest knowable second.
#[derive(Default)]
struct Consumed {
    item: Option<Subject>,
    floor: Option<i64>,
    inputs: BTreeMap<i64, i64>,
}

/// A closed call's [`Consumed`]: `steps` its inputs ascending, each with the newest
/// knowable at or before it.
pub(crate) struct Knowable {
    floor: Option<i64>,
    steps: Vec<(i64, i64)>,
}

impl Knowable {
    /// When a row at `ts_utc`, its instant ending at `bound_ms`, was knowable: the latest
    /// of `ts_utc`, the floor and the newest step at or before `bound_ms`.
    fn at(&self, ts_utc: i64, bound_ms: i64) -> i64 {
        let step = self.steps.partition_point(|&(ms, _)| ms <= bound_ms);
        let step = step.checked_sub(1).map(|i| self.steps[i].1);
        [Some(ts_utc), self.floor, step]
            .into_iter()
            .flatten()
            .max()
            .unwrap_or(ts_utc)
    }
}

impl Owns {
    /// `manifest`'s products, once [`facts`] registered them.
    pub(crate) fn new(manifest: &Manifest) -> Self {
        let reaches = manifest.reaches();
        let owns = (manifest.products.iter())
            .filter_map(|decl| {
                let product = DataProduct::of_wire(&format!("{}.{}", manifest.id, decl.name))?;
                let declares = |column: &str| decl.columns.iter().any(|c| c.name == column);
                let history = read_at_history(manifest, &decl.name);
                Some(Own {
                    product,
                    version: manifest.version.clone(),
                    single: decl.shape.is_some_and(|shape| shape != Shape::Marks),
                    instant: if declares("ts_ms") { "ts_ms" } else { "ts_utc" },
                    store: decl.store,
                    history,
                    piece: decl.piece_s,
                    span_default: (decl.words.iter())
                        .find(|w| w.name == "span_ms" && w.r#type == WordType::Int)
                        .and_then(|w| w.default.as_i64())
                        .filter(|ms| *ms > 0),
                    reach: decl.reach_s,
                    reaches,
                    teller: Teller::default(),
                })
            })
            .collect();
        Self {
            owns,
            open: Mutex::default(),
        }
    }

    /// Each of its products' rows told to `teller`.
    pub(crate) fn told(mut self, teller: &Teller) -> Self {
        for own in &mut self.owns {
            own.teller = teller.clone();
        }
        self
    }

    pub(crate) fn of(&self, product: DataProduct) -> Option<&Own> {
        self.owns.iter().find(|own| own.product == product)
    }

    /// A `get` of `items` answered, `stamp` its own ([`rows::knowable`]), `inputs` its
    /// rows' pairs ([`rows::inputs`]): added to each open `read` call of one of `items`,
    /// or, where none is open, to each open call; `None` raises the call's floor to `stamp`.
    pub(crate) fn consumed(&self, items: &[Subject], stamp: i64, inputs: Option<&[(i64, i64)]>) {
        let mut open = lock(&self.open);
        let of = |consumed: &Consumed| consumed.item.as_ref().is_some_and(|i| items.contains(i));
        let named = open.1.values().any(of);
        for consumed in open
            .1
            .values_mut()
            .filter(|consumed| !named || of(consumed))
        {
            let Some(inputs) = inputs else {
                consumed.floor = consumed.floor.max(Some(stamp));
                continue;
            };
            for &(ms, known) in inputs {
                let newest = consumed.inputs.entry(ms).or_insert(known);
                *newest = (*newest).max(known);
            }
        }
    }

    /// One `read` call of `item`, open until its guard closes or drops.
    fn open(&self, item: Option<Subject>) -> Opened<'_> {
        let mut open = lock(&self.open);
        open.0 += 1;
        let read = open.0;
        let consumed = Consumed {
            item,
            ..Consumed::default()
        };
        open.1.insert(read, consumed);
        Opened { owns: self, read }
    }
}

/// An open `read` call ([`Owns::open`]).
struct Opened<'a> {
    owns: &'a Owns,
    read: u64,
}

impl Opened<'_> {
    /// `None` where it consumed no answer, or only answers with no row.
    fn close(self) -> Option<Knowable> {
        let Consumed { floor, inputs, .. } = lock(&self.owns.open).1.remove(&self.read)?;
        let mut newest = i64::MIN;
        let steps: Vec<_> = (inputs.into_iter())
            .map(|(ms, known)| {
                newest = newest.max(known);
                (ms, newest)
            })
            .collect();
        (floor.is_some() || !steps.is_empty()).then_some(Knowable { floor, steps })
    }
}

impl Drop for Opened<'_> {
    fn drop(&mut self) {
        lock(&self.owns.open).1.remove(&self.read);
    }
}

/// `row` as the store holds it: each column but `recorded`, which a load sets.
fn held_text(row: &Value) -> String {
    let mut row = row.clone();
    if let Some(row) = row.as_object_mut() {
        row.remove(taji_plugin::KERNELS[1]);
    }
    row.to_string()
}

/// `rows`, stamped, recorded under `key`, `span` claimed ([`held_text`]). A
/// `restate` row identical to a held one restates it (a history answer);
/// else every row is new (a push).
fn record(cx: &Cx, key: &ProductKey, rows: &[Value], span: (i64, i64), restate: bool) {
    let held: Vec<(i64, String)> = (rows.iter())
        .map(|row| (row["ts_utc"].as_i64().unwrap_or_default(), held_text(row)))
        .collect();
    let put = if restate { Cx::write } else { Cx::extend };
    if let Err(why) = put(cx, key, &held, span, now_s()) {
        log::warn!("{}: rows not recorded ({why})", key.product.wire());
    }
}

/// The rows `key` holds in `[from, to)`, each `recorded`, `stated` false where
/// stored without it; of an instant held twice (a pushed row and the history
/// answer reaching it), the one [`kept_first`] orders first.
///
/// # Errors
/// The store's words.
fn recorded(
    cx: &Cx,
    own: &Own,
    key: &ProductKey,
    (from, to): (i64, i64),
) -> Result<Vec<Value>, String> {
    let [_, recorded, _, stated] = taji_plugin::KERNELS;
    let mut rows: Vec<Value> = (cx.load(key, from, to)?.into_iter())
        .filter_map(|(_, row)| serde_json::from_str::<Value>(&row).ok())
        .map(|mut row| {
            row[recorded] = true.into();
            if let Some(row) = row.as_object_mut() {
                row.entry(stated).or_insert(false.into());
            }
            row
        })
        .collect();
    if own.single {
        rows.sort_by_key(|row| (own.instant_of(row), kept_first(row)));
        rows.dedup_by_key(|row| own.instant_of(row));
    }
    Ok(rows)
}

/// Of rows at one instant, the order a read keeps the first of: an observed row before a
/// stated one, whose time Taji cannot check, then the first knowable.
fn kept_first(row: &Value) -> (bool, Option<i64>) {
    let [knowable, _, _, stated] = taji_plugin::KERNELS;
    (row[stated] == true, row[knowable].as_i64())
}

/// The pieces of `[from, to)` outside `held`, each reaching it, so what is
/// recorded stays one span.
fn unrecorded((from, to): (i64, i64), (start, end): (i64, i64)) -> Vec<(i64, i64)> {
    let mut pieces = Vec::new();
    if from < start {
        pieces.push((from, start));
    }
    if end < to {
        pieces.push((end, to));
    }
    pieces
}

/// `[from, to)` cut ascending on a UTC grid of `piece` seconds; whole without one.
fn grid((from, to): (i64, i64), piece: Option<i64>) -> Vec<(i64, i64)> {
    let Some(piece) = piece else {
        return vec![(from, to)];
    };
    let mut pieces = Vec::new();
    let mut start = from;
    while start < to {
        let end = (start.div_euclid(piece) + 1) * piece;
        pieces.push((start, end.min(to)));
        start = end;
    }
    pieces
}

/// Spans `[from, to)` of epoch seconds.
type Spans = Vec<(i64, i64)>;

/// The `history` calls of `lacks`, the spans `held` lacks, in the order asked, and
/// the parts older than `floor`, never asked: each lack cut on `piece`'s grid, newest
/// first, but past `held` oldest first, so each piece claimed reaches what is recorded.
fn walk(
    lacks: Spans,
    held: Option<(i64, i64)>,
    piece: Option<i64>,
    floor: Option<i64>,
) -> (Spans, Spans) {
    let (mut asks, mut unasked) = (Vec::new(), Vec::new());
    for (from, to) in lacks {
        let floor = floor.map_or(from, |floor| floor.clamp(from, to));
        if from < floor {
            unasked.push((from, floor));
            if floor == to {
                continue;
            }
        }
        let mut pieces = grid((floor, to), piece);
        if held.is_none_or(|(start, _)| to <= start) {
            pieces.reverse();
        }
        asks.extend(pieces);
    }
    (asks, unasked)
}

/// A live sub of a plugin's own product: each pushed row stamped at its
/// receipt, dropped at an instant the sub pushed before but on `marks`, and
/// recorded under its words where its product stores.
pub(crate) struct Pushed {
    own: Own,
    plugin: String,
    cx: Cx,
    key: Option<ProductKey>,
    seen: Mutex<HashSet<i64>>,
}

impl Pushed {
    pub(crate) fn new(
        own: &Own,
        plugin: &str,
        cx: &Cx,
        provider: ProviderId,
        ask: &TickAsk,
    ) -> Self {
        Self {
            own: own.clone(),
            plugin: plugin.into(),
            cx: cx.clone(),
            key: (own.store).then(|| {
                ProductKey::own(
                    provider,
                    own.product,
                    ask.class,
                    Some(ask.symbol()),
                    &ask.words,
                )
            }),
            seen: Mutex::default(),
        }
    }

    /// `rows`, a push received at `now_ns`, as one frame on its product's
    /// columns, none for no row; a row at an instant pushed before is
    /// logged and dropped, and the rest go on.
    ///
    /// # Errors
    /// `row <i>: <why>`, the first row off its columns.
    pub(crate) fn events(&self, rows: &Value, now_ns: i64) -> Result<Vec<TickEvent>, String> {
        let receipt = now_ns.div_euclid(1_000_000_000);
        let batched = self
            .own
            .stamped(rows, |_| receipt, false)
            .and_then(|mut kept| {
                (self.own).first_at_instants(&self.plugin, &mut lock(&self.seen), &mut kept);
                let batch = self.own.product.batch(&Value::Array(kept.clone()))?;
                Ok((kept, batch))
            });
        (self.own).counted(batched.as_ref().map(|(kept, _)| kept.len()), rows, None);
        let (rows, batch) = batched?;
        if let Some(key) = &self.key
            && !rows.is_empty()
        {
            // Recorded, never claimed where `history` is declared: its answer alone claims a
            // span. Without it the rows are the answer: claimed from the first held to now.
            let span = if self.own.history {
                (0, 0)
            } else {
                let ts = || rows.iter().filter_map(|row| row["ts_utc"].as_i64());
                let held = (self.cx.range(key)).filter(|(start, end)| start < end);
                let start = ts().chain(held.map(|(start, _)| start)).min();
                (
                    start.unwrap_or(receipt),
                    ts().max().unwrap_or(receipt).max(receipt) + 1,
                )
            };
            record(&self.cx, key, &rows, span, false);
        }
        Ok((batch.num_rows() > 0)
            .then_some(TickEvent::Batch(batch))
            .into_iter()
            .collect())
    }
}

/// The host's clock, epoch seconds.
pub(crate) fn now_s() -> i64 {
    taji_plugin::clock::system_now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// Whether a source of `manifest` reads its product `name` at `history`.
fn read_at_history(manifest: &Manifest, name: &str) -> bool {
    let wire = format!("{}.{name}", manifest.id);
    (manifest.sources.iter())
        .flat_map(|s| s.reads.iter().flatten())
        .any(|read| read.product == wire && read.span == "history")
}

/// A read's product before any is interned: one of its plugin's own
/// (`[[products]]`, by index) or a core product.
#[derive(Clone, Copy, PartialEq)]
enum Which {
    Own(usize),
    Core(DataProduct),
}

/// A row's facts, leaked once (`Source::facts` is `&'static`), its
/// plugin's `[[products]]` registered first. Every read is checked against
/// the manifest's product names before the products and the id are
/// registered, so a refused row interns neither. `version` is
/// [`Facts::version`].
///
/// # Errors
/// Its plugin row's refusal sentence.
pub(crate) fn facts(
    manifest: &Manifest,
    decl: &SourceDecl,
    version: Option<&str>,
) -> Result<(&'static Facts, ProviderId), String> {
    let id = &decl.id;
    let mut reads = Vec::new();
    // Each product's capacity and the class of the row that set it.
    let mut capacity: Vec<(Which, Option<u32>, &str)> = Vec::new();
    let mut fills: Vec<(InstrumentClass, DataProduct, Vec<&'static str>)> = Vec::new();
    let mut by_order = Vec::new();
    for read in decl.reads.iter().flatten() {
        let class = InstrumentClass::of_wire(&read.class)
            .ok_or_else(|| format!("source {id}: reads {}: not a class", read.class))?;
        if read.by_order && !by_order.contains(&class) {
            by_order.push(class);
        }
        // Its plugin's own product is served at either span.
        let own = (manifest.products.iter())
            .position(|p| read.product == format!("{}.{}", manifest.id, p.name));
        let (product, span) = match own {
            Some(i) => match read.span.as_str() {
                "history" => (Which::Own(i), Span::History),
                "live" => (Which::Own(i), Span::Live),
                other => {
                    return Err(format!(
                        "source {id}: reads {} {other}: a span is history or live",
                        read.product
                    ));
                }
            },
            None => {
                let (product, span) = served(id, read, class)?;
                (Which::Core(product), span)
            }
        };
        match capacity.iter().find(|(held, ..)| *held == product) {
            Some(&(_, n, first)) if n != read.capacity => {
                let said = |n: Option<u32>| n.map_or("none".into(), |n| n.to_string());
                return Err(format!(
                    "source {id}: reads {} at capacity {} for {first} and {} for {}: a product has one capacity",
                    read.product,
                    said(n),
                    said(read.capacity),
                    read.class
                ));
            }
            Some(_) => {}
            None => capacity.push((product, read.capacity, &read.class)),
        }
        // A column is filled per class and product, whichever span's row states it.
        if let Which::Core(core) = product
            && !read.fills.is_empty()
        {
            let at = match fills.iter().position(|(c, p, _)| (*c, *p) == (class, core)) {
                Some(at) => at,
                None => {
                    fills.push((class, core, Vec::new()));
                    fills.len() - 1
                }
            };
            let held = &mut fills[at].2;
            for column in fills_of(core) {
                if read.fills.iter().any(|f| f == column) && !held.contains(column) {
                    held.push(*column);
                }
            }
        }
        reads.push((class, product, span, read.delay_s));
    }
    // A stored product no source reads at `history` answers a read from the
    // rows its plugin pushed (`Remote::own`): it is read at `history` too.
    let recorded: Vec<_> = (reads.iter())
        .filter_map(|&(class, which, span, _)| match which {
            Which::Own(i)
                if span == Span::Live
                    && manifest.products[i].store
                    && !read_at_history(manifest, &manifest.products[i].name) =>
            {
                Some((class, which, Span::History, None))
            }
            _ => None,
        })
        .collect();
    reads.extend(recorded);
    let bars: Vec<InstrumentClass> = (reads.iter())
        .filter(|&&(_, which, span, _)| {
            (which, span) == (Which::Core(DataProduct::Bars), Span::History)
        })
        .map(|&(class, ..)| class)
        .collect();
    let table = (reads.iter())
        .any(|&(_, which, ..)| which == Which::Core(DataProduct::Bars))
        .then(|| bars_table(id, decl))
        .transpose()?;
    let bars_cap = table
        .filter(|_| !bars.is_empty())
        .map(|(intervals, adjustment)| {
            let clip_s = decl.bars.as_ref().and_then(|b| b.clip_s);
            bars_cap(bars, intervals, adjustment, clip_s)
        });
    let own = (manifest.products.iter())
        .map(|decl| product(manifest, decl))
        .collect::<Result<Vec<_>, _>>()?;
    let interned = |which| match which {
        Which::Own(i) => own[i],
        Which::Core(product) => product,
    };
    let live_access: Vec<_> = (reads.iter())
        .filter_map(|&(class, which, _, delay_s)| {
            let access = match delay_s? {
                0 => Access::Realtime,
                late_s => Access::Delayed {
                    late_s: i64::from(late_s),
                },
            };
            Some((class, interned(which), access))
        })
        .collect();
    let reads: Vec<_> = (reads.into_iter())
        .map(|(class, which, span, _)| (class, interned(which), span))
        .collect();
    let capacity: Vec<(DataProduct, usize)> = (capacity.into_iter())
        .filter_map(|(which, n, _)| Some((interned(which), n? as usize)))
        .collect();
    let mut derives_from = Vec::new();
    for word in &manifest.grants.reads {
        if !crate::rows::streamed().any(|s| s == word.as_str()) {
            continue;
        }
        let Some(product) = DataProduct::of_wire(word) else {
            continue;
        };
        if !derives_from.contains(&product) {
            derives_from.push(product);
        }
    }
    let provider = ProviderId::register(id)?;
    let facts = Box::leak(Box::new(Facts {
        id: provider.wire(),
        reads: Box::leak(reads.into_boxed_slice()),
        fills: Box::leak(
            (fills.into_iter())
                .map(|(c, p, held)| (c, p, &*Box::leak(held.into_boxed_slice())))
                .collect(),
        ),
        permits: usize::from(decl.permits.unwrap_or(PERMITS)),
        capacity: Box::leak(capacity.into_boxed_slice()),
        live_access: Box::leak(live_access.into_boxed_slice()),
        derives_from: Box::leak(derives_from.into_boxed_slice()),
        rows,
        bars_cap,
        by_order: Box::leak(by_order.into_boxed_slice()),
        process: true,
        version: version.map(|v| &*Box::leak(v.to_owned().into_boxed_str())),
        ..Facts::NONE
    }));
    Ok((facts, provider))
}

/// The row's `bars` table as its intervals (`1s` the 1 s tier, `1m` every
/// intraday tier from the minute the hub folds from it, `D` the daily) and its
/// basis.
///
/// # Errors
/// Its plugin row's refusal sentence.
pub(crate) fn bars_table(
    id: &str,
    decl: &SourceDecl,
) -> Result<(Vec<Interval>, Adjustment), String> {
    let Some(bars) = &decl.bars else {
        return Err(format!(
            "source {id}: reads bars: add bars = {{ timeframes = [...] }}"
        ));
    };
    if let Some(other) =
        (bars.timeframes.iter()).find(|tf| !matches!(tf.as_str(), "1s" | "1m" | "D"))
    {
        return Err(format!("source {id}: bars timeframe {other}: 1s, 1m or D"));
    }
    let declared = |tf: &str| bars.timeframes.iter().any(|held| held == tf);
    let intervals: Vec<Interval> = (Interval::ALL.into_iter())
        .filter(|&i| {
            declared(match i {
                Interval::OneSecond => "1s",
                Interval::Daily => "D",
                _ => "1m",
            })
        })
        .collect();
    if intervals.is_empty() {
        return Err(format!(
            "source {id}: bars timeframes: one of 1s, 1m and D at least"
        ));
    }
    let adjustment = match &bars.adjustment {
        None => Adjustment::Raw,
        Some(word) => adjustment_of_word(word)
            .ok_or_else(|| format!("source {id}: bars adjustment {word}: not a basis"))?,
    };
    Ok((intervals, adjustment))
}

/// The hub's bars row for `classes`, its bars-history classes, each clipped
/// `clip_s` short of now.
fn bars_cap(
    classes: Vec<InstrumentClass>,
    intervals: Vec<Interval>,
    adjustment: Adjustment,
    clip_s: Option<u32>,
) -> &'static ProviderCap {
    let clip_s: Vec<(InstrumentClass, i64)> = match clip_s {
        Some(secs) if secs > 0 => (classes.iter())
            .map(|&class| (class, i64::from(secs)))
            .collect(),
        _ => Vec::new(),
    };
    Box::leak(Box::new(ProviderCap {
        classes: Box::leak(classes.into_boxed_slice()),
        intervals: Box::leak(intervals.into_boxed_slice()),
        first: &[],
        narrowed: &[],
        depth: &[],
        adjustments: Box::leak(Box::new([adjustment])),
        volumeless: &[],
        cost: CostClass::Free,
        rate_per_min: 0,
        native: &[],
        clip_s: Box::leak(clip_s.into_boxed_slice()),
        basisless: false,
        forms_day: false,
    }))
}

/// A `[sign_in]` plugin's login as its process and its relay hold it: one
/// slot, which the hello and the relay read and [`Remote::seat`] and
/// [`Remote::check`] set.
pub(crate) struct Signed {
    hosts: Vec<String>,
    /// The fields a link admits, greeted as their markers.
    fields: &'static [&'static str],
    greeted: Mutex<Option<Login>>,
    /// The last login it greeted, kept through a `null` hello.
    last: Mutex<Option<LoginId>>,
    /// The logins whose token url refused a refresh.
    refused: Mutex<BTreeSet<LoginId>>,
    /// The `Cx` of its last seat, which a refusal lapses through.
    cx: Mutex<Option<Cx>>,
    pub(crate) process: OnceLock<Process>,
    /// Forgets its login in the kernel's table ([`crate::Hosted::forget_with`]).
    pub(crate) forget: OnceLock<Box<dyn Fn() + Send + Sync>>,
}

impl Signed {
    pub(crate) fn new(decl: &SignInDecl) -> Self {
        Self {
            hosts: decl.hosts.clone(),
            fields: decl.kind.fields(),
            greeted: Mutex::default(),
            last: Mutex::default(),
            refused: Mutex::default(),
            cx: Mutex::default(),
            process: OnceLock::new(),
            forget: OnceLock::new(),
        }
    }

    /// The login its process holds now.
    pub(crate) fn login(&self) -> Option<Login> {
        lock(&self.greeted).clone()
    }

    /// `login` greeted from now on, and the one it replaces.
    fn put(&self, login: Option<Login>) -> Option<Login> {
        if let Some(login) = &login {
            *lock(&self.last) = Some(login.id().clone());
        }
        std::mem::replace(&mut *lock(&self.greeted), login)
    }

    /// The token url refused to refresh `id`: while it is the login greeted,
    /// it is refused from now on, forgotten, its reads lapse with `why` and
    /// its process is recycled onto no login.
    pub(crate) fn refused(&self, id: &LoginId, why: &str) {
        if lock(&self.greeted).take_if(|l| l.id() == id).is_none() {
            return;
        }
        lock(&self.refused).insert(id.clone());
        if let Some(forget) = self.forget.get() {
            forget();
        }
        if let Some(cx) = &*lock(&self.cx) {
            cx.lapse(why);
        }
        if let Some(process) = self.process.get() {
            tokio::spawn(process.recycle());
        }
    }

    /// The hello's `login`: its id, label and each admitted field's marker,
    /// `null` while none is held.
    pub(crate) fn hello(&self) -> Map<String, Value> {
        let login = self.login().map_or(Value::Null, |login| {
            let secrets: Map<String, Value> = (self.fields.iter())
                .map(|&field| (field.to_string(), login.secret(field).to_string().into()))
                .collect();
            json!({ "id": login.id().to_string(), "label": login.label(), "secrets": secrets })
        });
        Map::from_iter([("login".to_string(), login)])
    }
}

/// Whether two logins are one: both none, or the same id.
fn same(a: Option<&Login>, b: Option<&Login>) -> bool {
    a.map(Login::id) == b.map(Login::id)
}

/// `read`, of no product of its plugin's, as a core product taji-plugin/1
/// serves at its one span ([`SERVED`]).
///
/// # Errors
/// Why not, as its plugin row's refusal sentence.
fn served(
    id: &str,
    read: &taji_plugin::SourceRead,
    class: InstrumentClass,
) -> Result<(DataProduct, Span), String> {
    let Some(product) = DataProduct::of_wire(&read.product).filter(|p| p.own().is_none()) else {
        let why = if read.product.contains('.') {
            "not this plugin's product"
        } else {
            "not a product"
        };
        return Err(format!("source {id}: reads {}: {why}", read.product));
    };
    let spans: Vec<_> = (SERVED.iter())
        .filter(|(served, ..)| *served == product)
        .collect();
    if spans.is_empty() {
        return Err(format!(
            "source {id}: {} has no row schema in taji-plugin/1",
            read.product
        ));
    }
    let Some(&&(_, span, classes)) = spans.iter().find(|(_, span, _)| word(*span) == read.span)
    else {
        let words: Vec<&str> = spans.iter().map(|(_, span, _)| word(*span)).collect();
        return Err(format!(
            "source {id}: reads {} {}: taji-plugin/1 reads {} at {}",
            read.product,
            read.span,
            read.product,
            words.join(" and ")
        ));
    };
    if !classes.contains(&class) {
        let classes: Vec<&str> = classes.iter().map(|c| c.wire()).collect();
        return Err(format!(
            "source {id}: reads {} {}: taji-plugin/1 serves {} for {}",
            read.class,
            read.product,
            read.product,
            classes.join(", ")
        ));
    }
    Ok((product, span))
}

/// A process's source, each read one `read` call through the gate, each live
/// read a sub on its process's [`Streams`]: keyless, or linked by its
/// `[sign_in]`.
pub(crate) struct Remote {
    pub process: Process,
    pub facts: &'static Facts,
    pub provider: ProviderId,
    /// Its plugin's streams, where any of its rows reads `live`.
    pub streams: Option<Arc<Streams>>,
    pub sign_in: Option<Arc<Signed>>,
    /// Its bars client, where a read is bars.
    pub bars: Option<Arc<Bars>>,
    pub owns: Arc<Owns>,
}

impl Remote {
    /// A `read` call of `ask`, and what it consumed ([`Opened::close`]).
    async fn history(&self, cx: &Cx, ask: &Unit) -> Result<(Value, Option<Knowable>), VendorError> {
        let opened = self.owns.open(ask.asked.clone());
        let body = read_body(cx.id(), ask);
        let answer = cx
            .call(async {
                (self.process.call("read", body).await)
                    .map_err(|r| refused_logged(&self.process, self.provider, ask, r))
            })
            .await?;
        Ok((answer, opened.close()))
    }

    /// A read of its plugin's own product: the rows recorded in its span
    /// where `own` stores, `history` asked for the rest, each stamped, of an
    /// instant held twice the first ([`Own::first_at_instants`]); where
    /// it declares no `history`, the recorded rows alone, and where a stored
    /// piece's `history` is `not_served`, the rows live pushed there; `refresh` asks
    /// `history` for the whole span again. An open `to` is through now
    /// ([`open_end`]), and a read at now ([`read::unit_at`]) answers the rows
    /// landing during it too; no `from` reads the day before it, a `marks`
    /// product's answer that day, any other's its newest instant's rows.
    async fn own(&self, cx: &Cx, own: &Own, ask: &Unit) -> Result<Value, VendorError> {
        let bad = |e: String| VendorError::Vendor(format!("{}: {e}", self.facts.id));
        let key = (own.store).then(|| {
            ProductKey::own(
                self.provider,
                own.product,
                ask.class,
                ask.symbol(),
                &ask.words,
            )
        });
        let to = ask.to.unwrap_or_else(|| open_end(now_s()));
        let from = ask.from.unwrap_or(to - 86_400);
        let stored = (key.as_ref())
            .and_then(|key| cx.range(key))
            .filter(|(start, end)| start < end);
        let held = stored.filter(|_| !ask.refresh);
        let (mut rows, lacks) = match (&key, held) {
            (Some(key), _) if !own.history => {
                (recorded(cx, own, key, (from, to)).map_err(bad)?, Vec::new())
            }
            (Some(key), Some(held)) => {
                let inside = (from.max(held.0), to.min(held.1));
                let rows = if inside.0 < inside.1 {
                    recorded(cx, own, key, inside).map_err(bad)?
                } else {
                    Vec::new()
                };
                (rows, unrecorded((from, to), held))
            }
            _ => (Vec::new(), vec![(from, to)]),
        };
        // A recorded row is the first at its instant: an answer's row there is dropped.
        let mut seen = HashSet::new();
        own.first_at_instants(cx.id(), &mut seen, &mut rows);
        let floor = own.reach.map(|reach| now_s() - reach);
        let (pieces, unasked) = walk(lacks, held, own.piece_at(ask), floor);
        let at_now = read::unit_at(ask, now_s()).is_none();
        for (from, to) in pieces {
            let piece = Unit {
                from: Some(from),
                to: Some(to),
                ..ask.clone()
            };
            let start = now_s();
            let (answer, known) = match self.history(cx, &piece).await {
                // What its history reads no source serves (a tape no provider holds at history): the piece
                // answers no row, and what live pushed there stands, as it does beside any answer.
                Err(VendorError::NoSource(_)) if key.is_some() => (json!({ "rows": [] }), None),
                answered => answered?,
            };
            let receipt = now_s();
            let fresh = own
                .stamped(
                    &answer["rows"],
                    |row| own.answered(row, known.as_ref(), receipt),
                    own.reaches,
                )
                .and_then(|mut fresh| {
                    own.first_at_instants(cx.id(), &mut seen, &mut fresh);
                    own.product.batch(&Value::Array(fresh.clone()))?;
                    Ok(fresh)
                });
            let read = ReadAsk::of(&read_body(cx.id(), &piece));
            own.counted(fresh.as_ref().map(Vec::len), &answer["rows"], read);
            let mut fresh = fresh.map_err(bad)?;
            if let Some(key) = &key {
                // Claimed up to before the call began: a row landing during it is asked again.
                let claim = (from, to.min(start - 1));
                // Claimed first: a row pushed into the piece is held unclaimed, so no load
                // reaches it until then.
                record(cx, key, &[], claim, true);
                let pushed = recorded(cx, own, key, claim).map_err(bad)?;
                // Live is the record of a second it pushed: the answer's rows there are dropped.
                let live: HashSet<i64> = (pushed.iter())
                    .filter_map(|row| row["ts_utc"].as_i64())
                    .filter(|ts| stored.is_none_or(|(start, end)| *ts < start || end <= *ts))
                    .collect();
                fresh.retain(|row| (row["ts_utc"].as_i64()).is_none_or(|ts| !live.contains(&ts)));
                record(cx, key, &fresh, claim, true);
                rows.extend(pushed);
            }
            rows.extend(fresh);
        }
        if let Some(key) = &key {
            for (from, to) in unasked {
                rows.extend(recorded(cx, own, key, (from, to)).map_err(bad)?);
            }
        }
        // A piece reaching the recorded span may answer past the ask; a row landing during a read
        // at now is its answer.
        if key.is_some() {
            let end = if at_now {
                to.max(open_end(now_s()))
            } else {
                to
            };
            rows.retain(|row| {
                row["ts_utc"]
                    .as_i64()
                    .is_some_and(|ts| from <= ts && ts < end)
            });
            rows.sort_by_key(|row| {
                let at = (row["ts_utc"].as_i64(), own.instant_of(row));
                (at, kept_first(row))
            });
            // A pushed row and the answer's at one instant: the one a load keeps.
            if own.single {
                rows.dedup_by_key(|row| own.instant_of(row));
            }
        }
        if ask.from.is_none() && own.single {
            let newest = rows.iter().map(|row| row["ts_utc"].as_i64()).max();
            rows.retain(|row| Some(row["ts_utc"].as_i64()) == newest);
        }
        if let Some(read) = ReadAsk::of(&read_body(cx.id(), ask)) {
            (own.teller).tell(Told::Answered {
                read,
                rows: rows.clone(),
            });
        }
        Ok(json!({ "rows": rows }))
    }
    /// `login` greeted, its process recycled when that changed who it holds.
    async fn onto(&self, signed: &Signed, login: Option<Login>) -> Option<Login> {
        let was = signed.put(login.clone());
        if !same(was.as_ref(), login.as_ref()) {
            self.process.recycle().await;
        }
        was
    }

    /// `NoStoredCredentials` for a `[sign_in]` row holding no login.
    fn linked(&self) -> Result<(), VendorError> {
        match &self.sign_in {
            Some(signed) if signed.login().is_none() => Err(VendorError::NoStoredCredentials),
            _ => Ok(()),
        }
    }
}

#[async_trait]
impl Source for Remote {
    fn facts(&self) -> &'static Facts {
        self.facts
    }

    /// Keyless, its reads its own; else the hub's login, unless a refresh
    /// of it was refused, its process recycled onto it when it changed.
    fn seat(&self, cx: &Cx) -> Option<Seated> {
        let history = (self.bars.clone())
            .filter(|_| self.facts.bars_cap.is_some())
            .map(|bars| bars as Arc<dyn HistoricalData>);
        let live = (self.bars.clone())
            .filter(|bars| bars.streams.is_some())
            .map(|bars| bars as Arc<dyn LiveStream>);
        let Some(signed) = &self.sign_in else {
            return Some(Seated {
                history,
                live,
                kept: true,
            });
        };
        *lock(&signed.cx) = Some(cx.clone());
        let login = (cx.login(None)).filter(|l| !lock(&signed.refused).contains(l.id()));
        if login.is_some() {
            // A new sign-in: no login refused before it stays refused.
            lock(&signed.refused).clear();
        }
        let was = signed.put(login.clone());
        let kept = same(was.as_ref(), login.as_ref());
        if !kept {
            cx.spawn(self.process.recycle());
        }
        login.map(|_| Seated {
            history,
            live,
            kept,
        })
    }

    /// A refusal [`Bars`] carried back into [`refused`]'s words.
    fn error(&self, item: &Subject, e: BrokerageError) -> VendorError {
        match e {
            BrokerageError::NotFound(_) => VendorError::NotListed {
                provider: self.provider,
                symbol: item.key(),
            },
            BrokerageError::Refused { status: 400, body } => VendorError::Ask(body),
            BrokerageError::Provider(words) => VendorError::Vendor(words),
            e => vendor_error(e),
        }
    }

    fn hosts(&self) -> Vec<String> {
        self.sign_in
            .as_ref()
            .map(|signed| signed.hosts.clone())
            .unwrap_or_default()
    }

    /// Its process greeted with `login` and asked to `check` it; the login
    /// it held before is put back unless the vendor accepted this one.
    async fn check(&self, login: &Login) -> Option<(KeyVerdict, Option<Plan>)> {
        let signed = self.sign_in.as_ref()?;
        let was = self.onto(signed, Some(login.clone())).await;
        let verdict = match self.process.call("check", json!({})).await {
            Ok(_) => KeyVerdict::Accepted,
            // The host's own word, which no plugin can send: its process is off, not the key.
            Err(r) if r.error == "plugin_disabled" => KeyVerdict::Unreachable,
            Err(r) if matches!(r.status, 401 | 403) => KeyVerdict::Refused(r.reason),
            Err(_) => KeyVerdict::Unreachable,
        };
        if verdict != KeyVerdict::Accepted {
            self.onto(signed, was).await;
        }
        Some((verdict, None))
    }

    fn expired(&self) -> bool {
        self.sign_in.as_ref().is_some_and(|signed| {
            (lock(&signed.last).as_ref()).is_some_and(|id| lock(&signed.refused).contains(id))
        })
    }

    async fn probe(&self, _cx: &Cx) -> Option<Plan> {
        None
    }

    async fn read(&self, cx: &Cx, ask: &Unit) -> Result<Value, VendorError> {
        self.linked()?;
        if let Some(own) = self.owns.of(ask.product) {
            return self.own(cx, own, ask).await;
        }
        let body = read_body(cx.id(), ask);
        let answer = cx
            .call(async {
                (self.process.call("read", body).await)
                    .map_err(|r| refused_logged(&self.process, self.provider, ask, r))
            })
            .await?;
        let bad = |e: String| VendorError::Vendor(format!("{}: {e}", self.facts.id));
        match ask.product {
            DataProduct::Chains => {
                let window = read::chain_window(ask, ticks::now_ns() / 1_000_000_000)?;
                chain(&answer, ask, self.provider, &window).map_err(bad)
            }
            DataProduct::Depth => with_symbol(answer, &ask.symbol().unwrap_or_default())
                .and_then(|answer| answered(ask, &answer).map(|()| answer))
                .map_err(bad),
            _ => answered(ask, &answer).map(|()| answer).map_err(bad),
        }
    }

    /// A `quotes` read now: at most one [`QuoteRow`] and one [`TradeRow`].
    /// No row at all is the item not listed.
    async fn quote(
        &self,
        cx: &Cx,
        item: &Subject,
        words: &Words,
        now: i64,
    ) -> Result<Pair, VendorError> {
        self.linked()?;
        let class = item.class().ok_or_else(|| {
            VendorError::NoSource(format!("{} quotes no {}", self.facts.id, item.kind()))
        })?;
        let ask = Unit {
            product: DataProduct::Quotes,
            class,
            asked: Some(item.clone()),
            from: None,
            to: None,
            limit: None,
            words: words.clone(),
            refresh: false,
        };
        let body = read_body(cx.id(), &ask);
        let answer = cx
            .call(async {
                (self.process.call("read", body).await)
                    .map_err(|r| refused_logged(&self.process, self.provider, &ask, r))
            })
            .await?;
        let pair = quote_pair(&answer["rows"], item, class, self.provider, now)
            .map_err(|e| VendorError::Vendor(format!("{}: {e}", self.facts.id)))?;
        match pair {
            (None, None) => Err(VendorError::NotListed {
                provider: self.provider,
                symbol: item.key(),
            }),
            pair => Ok(pair),
        }
    }

    fn open_ticks(&self, cx: &Cx, ask: &TickAsk, tx: TickTx) -> Result<AbortHandle, VendorError> {
        self.linked()?;
        match &self.streams {
            Some(streams)
                if self
                    .facts
                    .reads
                    .contains(&(ask.class, ask.product, Span::Live)) =>
            {
                let by_order =
                    ask.product == DataProduct::Depth && self.facts.by_order.contains(&ask.class);
                Ok(streams.open(cx, self.provider, ask, tx, by_order))
            }
            _ => Err(VendorError::NoSource(ask.product.wire().to_string())),
        }
    }

    fn shut(&self, _cx: &Cx, ask: &TickAsk) -> Option<String> {
        self.streams.as_ref()?.shut(self.provider, ask)
    }

    fn down(&self) -> Option<Downed> {
        let reason = self.process.status().err()?;
        Some(Downed {
            state: DownState::Stopped,
            reason,
        })
    }
}

/// A process source's bars: each history ask one `read` call, through the
/// gate the hub holds a bars call in, its rows [`bars`] inside the ask's
/// `[from, to)`; each live ask a sub on the plugin's [`Streams`].
pub(crate) struct Bars {
    pub process: Process,
    pub provider: ProviderId,
    /// The row's bars table ([`bars_table`]).
    pub intervals: Vec<Interval>,
    pub adjustment: Adjustment,
    /// Its plugin's streams, where the row reads bars `live`.
    pub streams: Option<Arc<Streams>>,
}

impl Bars {
    /// Its timeframes, each with its interval and word, as the row declares them.
    fn declared(&self) -> impl Iterator<Item = (Timeframe, &'static str)> + '_ {
        [
            (Timeframe::OneSecond, Interval::OneSecond, "1s"),
            (Timeframe::OneMinute, Interval::OneMinute, "1m"),
            (Timeframe::Daily, Interval::Daily, "D"),
        ]
        .into_iter()
        .filter(|(_, i, _)| self.intervals.contains(i))
        .map(|(tf, _, word)| (tf, word))
    }

    /// `timeframe` as a declared timeframe, else the refusal naming those.
    fn declared_or(&self, timeframe: Timeframe) -> Result<&'static str, BrokerageError> {
        self.declared()
            .find(|&(tf, _)| tf == timeframe)
            .map(|(_, word)| word)
            .ok_or_else(|| {
                let declared: Vec<&str> = self.declared().map(|(_, word)| word).collect();
                let why = format!(
                    "{} reads {} bars",
                    self.provider.wire(),
                    declared.join(", ")
                );
                BrokerageError::Unsupported(why)
            })
    }

    fn streams(&self) -> Result<&Arc<Streams>, BrokerageError> {
        (self.streams.as_ref()).ok_or_else(|| {
            BrokerageError::Unsupported(format!("{} streams no bars", self.provider.wire()))
        })
    }

    /// A refusal as [`Source::error`] reads it back.
    fn refusal(&self, r: Refusal) -> BrokerageError {
        match r.status {
            404 => {
                log_not_listed(&self.process, &r);
                BrokerageError::NotFound(r.reason)
            }
            400 => BrokerageError::Refused {
                status: 400,
                body: r.reason,
            },
            _ => BrokerageError::Provider(format!(
                "{}: {} {}: {}",
                self.provider.wire(),
                r.status,
                r.error,
                r.reason
            )),
        }
    }
}

impl HistoricalData for Bars {
    fn get_bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>> {
        self.get_bars_session(
            item,
            timeframe,
            start,
            end,
            self.adjustment,
            EquitySession::Regular,
        )
    }

    fn get_bars_session(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        adjustment: Adjustment,
        session: EquitySession,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>> {
        let id = self.provider.wire();
        let word = match self.declared_or(timeframe) {
            Ok(word) => word,
            Err(e) => return Box::pin(async move { Err(e) }),
        };
        let body = json!({
            "source": id,
            "product": DataProduct::Bars.wire(),
            "class": item.class().map_or(item.kind(), InstrumentClass::wire),
            "asked": item.key(),
            "from": start,
            "to": end,
            "limit": null,
            "words": {
                "timeframe": word,
                "session": session.wire(),
                "adjustment": adjustment_word(adjustment),
            },
        });
        Box::pin(async move {
            let answer = (self.process.call("read", body).await).map_err(|r| self.refusal(r))?;
            let held = bars(timeframe, &answer["rows"]).and_then(|rows| {
                match rows
                    .iter()
                    .position(|(bar, _)| !(start..end).contains(&bar.time))
                {
                    Some(i) => Err(format!("row {i}: outside [{start}, {end})")),
                    None => Ok(rows.into_iter().map(|(bar, _)| bar).collect()),
                }
            });
            held.map_err(|e| BrokerageError::Provider(format!("{id}: {e}")))
        })
    }
}

impl LiveStream for Bars {
    /// The process sends what it holds, so `from_time` backfills nothing.
    fn subscribe_bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        _from_time: Option<i64>,
    ) -> Pin<
        Box<dyn Future<Output = Result<broadcast::Receiver<BarEvent>, BrokerageError>> + Send + '_>,
    > {
        let item = item.clone();
        Box::pin(async move {
            self.declared_or(timeframe)?;
            Ok(self.streams()?.open_bars(self.provider, &item, timeframe))
        })
    }

    fn unsubscribe(
        &self,
        item: &Subject,
        timeframe: Timeframe,
    ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
        let item = item.clone();
        Box::pin(async move {
            self.streams()?.close_bars(self.provider, &item, timeframe);
            Ok(())
        })
    }

    fn stream_status_rx(&self, _item: &Subject) -> Option<broadcast::Receiver<StreamStatus>> {
        Some(self.streams.as_ref()?.status())
    }

    fn ended(&self, item: &Subject) -> Option<String> {
        self.streams.as_ref()?.ended(item)
    }
}

/// `rows` as `timeframe`'s bars, each with its `closed`: on the grid,
/// ascending, `validate_bars` clean.
///
/// # Errors
/// `row <i>: <why>`, the first row off its `$def` or its grid, out of order or
/// whose figures no bar holds.
pub(crate) fn bars(timeframe: Timeframe, rows: &Value) -> Result<Vec<(OHLCV, bool)>, String> {
    let rows = rows.as_array().ok_or("rows: not an array")?;
    let typed = (rows.iter().enumerate())
        .map(|(i, row)| {
            let row = BarRow::deserialize(row).map_err(|e| format!("row {i}: {e}"))?;
            let bar = OHLCV {
                time: row.ts_utc,
                open: row.open,
                high: row.high,
                low: row.low,
                close: row.close,
                volume: row.volume.unwrap_or_default(),
                vwap: row.vwap,
                trade_count: row.trade_count,
                up_volume: None,
                down_volume: None,
            };
            Ok((bar, row.closed.unwrap_or(true)))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let plain: Vec<OHLCV> = typed.iter().map(|(bar, _)| *bar).collect();
    validate_bars(&plain, timeframe).map_err(|e| match e {
        ValidationError::StructuralInvalid { index, .. } => {
            format!("row {index}: its high, low, open and close hold no bar")
        }
        ValidationError::NotAscending { index, .. } => {
            format!("row {index}: not after the row before it")
        }
        ValidationError::NotCanonical { index, time, .. } => {
            format!("row {index}: ts_utc {time} is off the {timeframe} grid")
        }
        e => e.to_string(),
    })?;
    Ok(typed)
}

/// `schema/taji.json`'s `BarRow`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BarRow {
    ts_utc: i64,
    #[serde(deserialize_with = "price")]
    open: Decimal,
    #[serde(deserialize_with = "price")]
    high: Decimal,
    #[serde(deserialize_with = "price")]
    low: Decimal,
    #[serde(deserialize_with = "price")]
    close: Decimal,
    #[serde(default, deserialize_with = "size")]
    volume: Option<Decimal>,
    #[serde(default, deserialize_with = "decimal")]
    vwap: Option<Decimal>,
    #[serde(default, deserialize_with = "size")]
    trade_count: Option<Decimal>,
    #[serde(default)]
    closed: Option<bool>,
}

/// `schema/taji.json`'s `IndexDailyRow`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DailyRow {
    symbol: String,
    ts_utc: i64,
    #[serde(default, deserialize_with = "decimal")]
    open: Option<Decimal>,
    #[serde(default, deserialize_with = "decimal")]
    high: Option<Decimal>,
    #[serde(default, deserialize_with = "decimal")]
    low: Option<Decimal>,
    #[serde(deserialize_with = "held")]
    close: Decimal,
    knowable_utc: i64,
}

/// The `read` call's body for `ask` of source `id`.
fn read_body(id: &str, ask: &Unit) -> Value {
    json!({
        "source": id,
        "product": ask.product.wire(),
        "class": ask.class.wire(),
        "asked": ask.symbol(),
        "from": ask.from,
        "to": ask.to,
        "limit": ask.limit,
        "words": ask.words,
    })
}

/// A `quotes` read's `rows` as the quote and the trade of `item`: a row with a
/// `price` is a [`TradeRow`], any other a [`QuoteRow`].
///
/// # Errors
/// `row <i>: <why>`, the first row off its `$def` or the second of its kind.
fn quote_pair(
    rows: &Value,
    item: &Subject,
    class: InstrumentClass,
    provider: ProviderId,
    now_ns: i64,
) -> Result<Pair, String> {
    let rows = rows.as_array().ok_or("rows: not an array")?;
    let symbol = item.key();
    let (mut quote, mut trade) = (None, None);
    for (i, row) in rows.iter().enumerate() {
        let at = |e: serde_json::Error| format!("row {i}: {e}");
        let twice = |kind| format!("row {i}: a second {kind} row");
        if row.get("price").is_some() {
            let row = TradeRow::deserialize(row).map_err(at)?;
            if trade
                .replace(row.tick(&symbol, class, provider, now_ns))
                .is_some()
            {
                return Err(twice("trade"));
            }
        } else {
            let row = QuoteRow::deserialize(row).map_err(at)?;
            if quote
                .replace(row.tick(&symbol, class, provider, now_ns))
                .is_some()
            {
                return Err(twice("quote"));
            }
        }
    }
    Ok((quote, trade))
}

/// A `depth` read's answer with each row's `symbol` set to the asked one.
///
/// # Errors
/// `row <i>: <why>`, a row that is no object or states a symbol itself.
fn with_symbol(mut answer: Value, symbol: &str) -> Result<Value, String> {
    let rows = answer["rows"].as_array_mut().ok_or("rows: not an array")?;
    for (i, row) in rows.iter_mut().enumerate() {
        let row = row
            .as_object_mut()
            .ok_or(format!("row {i}: not an object"))?;
        if row.insert("symbol".into(), symbol.into()).is_some() {
            return Err(format!("row {i}: unknown field `symbol`"));
        }
    }
    Ok(answer)
}

/// A `chains` read's answer as the hub's `Chain` body of the asked underlying:
/// each row a listing of its `contract` with the figures it states, kept and
/// derived by [`chain_body`] inside `window`, as of its `knowable_utc`, else now.
///
/// # Errors
/// `row <i>: <why>`, the first row off its `$def` or a contract that is no
/// option of the underlying; or the answer's own shape.
fn chain(
    raw: &Value,
    ask: &Unit,
    provider: ProviderId,
    window: &ChainWindow,
) -> Result<Value, String> {
    let underlying = ask.symbol().unwrap_or_default();
    let answer = ChainAnswer::deserialize(raw).map_err(|e| e.to_string())?;
    let roots = roots_of(&bare_underlying(&underlying));
    let rows = (answer.rows.iter().enumerate())
        .map(|(i, row)| {
            let at = |e: String| format!("row {i}: {e}");
            let row = ChainRowIn::deserialize(row).map_err(|e| at(e.to_string()))?;
            let mut listed = (ChainRow::listing(&underlying, &row.contract))
                .filter(|listed| roots.contains(&listed.root))
                .ok_or_else(|| {
                    at(format!(
                        "{} is no option of {underlying}",
                        clip(&row.contract)
                    ))
                })?;
            listed.ts = (row
                .ts
                .map(|ns| jiff::Timestamp::from_nanosecond(i128::from(ns))))
            .transpose()
            .map_err(|e| at(e.to_string()))?;
            listed.tradable = row.tradable;
            listed.volume = row.volume;
            listed.open_interest = row.open_interest;
            (listed.bid, listed.ask, listed.last) = (row.bid, row.ask, row.last);
            (listed.iv, listed.delta, listed.gamma) = (row.iv, row.delta, row.gamma);
            (listed.theta, listed.vega, listed.rho) = (row.theta, row.vega, row.rho);
            Ok(listed)
        })
        .collect::<Result<Vec<_>, String>>()?;
    let mut body = chain_body(&underlying, provider, answer.spot, rows, window, Vec::new());
    if let Some(at) = answer.knowable_utc {
        let ts = jiff::Timestamp::from_second(at).map_err(|e| format!("knowable_utc: {e}"))?;
        body["ts"] = json!(ts);
    }
    Ok(body)
}

/// Whether `raw` answers `ask`: its rows type as the product's, each the
/// asked symbol's.
fn answered(ask: &Unit, raw: &Value) -> Result<(), String> {
    let symbols: Vec<String> = match typed(ask.product, raw, 0)? {
        Rows::IndexDaily(rows) => rows.into_iter().map(|row| row.symbol).collect(),
        Rows::Earnings(rows) => rows.into_iter().map(|row| row.symbol).collect(),
        _ => Vec::new(),
    };
    let asked = ask.symbol().unwrap_or_default();
    match symbols.into_iter().find(|symbol| *symbol != asked) {
        Some(other) => Err(format!("a row of {other} answers {asked}")),
        None => Ok(()),
    }
}

fn log_not_listed(process: &Process, r: &Refusal) {
    process.log_line(&format!("404 {}: {}", r.error, r.reason));
}

fn refused_logged(process: &Process, provider: ProviderId, ask: &Unit, r: Refusal) -> VendorError {
    if r.status == 404 {
        log_not_listed(process, &r);
    }
    refused(provider, ask, r)
}

/// A process's refusal in the hub's words.
fn refused(provider: ProviderId, ask: &Unit, r: Refusal) -> VendorError {
    match r.status {
        404 => VendorError::NotListed {
            provider,
            symbol: ask.symbol().unwrap_or_default(),
        },
        400 => VendorError::Ask(r.reason),
        501 if r.error == "not_served" => {
            VendorError::NoSource(format!("{}: {}", provider.wire(), r.reason))
        }
        _ => VendorError::Vendor(format!(
            "{}: {} {}: {}",
            provider.wire(),
            r.status,
            r.error,
            r.reason
        )),
    }
}

/// `raw["rows"]` as `product`'s rows, a `depth` row's receipt time `seen_ns`;
/// [`Rows::None`] for a product not served.
fn typed(product: DataProduct, raw: &Value, seen_ns: i64) -> Result<Rows, String> {
    let rows = raw.get("rows").cloned().unwrap_or(Value::Null);
    let err = |e: serde_json::Error| e.to_string();
    Ok(match product {
        DataProduct::IndexDaily => Rows::IndexDaily(
            serde_json::from_value::<Vec<DailyRow>>(rows)
                .map_err(err)?
                .into_iter()
                .enumerate()
                .map(|(i, r)| match r.knowable_utc {
                    n if n <= 0 => Err(format!("row {i}: knowable_utc {n} is not positive")),
                    knowable_utc => Ok(reference::index_daily::Row {
                        symbol: r.symbol,
                        ts_utc: r.ts_utc,
                        open: r.open,
                        high: r.high,
                        low: r.low,
                        close: r.close,
                        knowable_utc,
                    }),
                })
                .collect::<Result<_, _>>()?,
        ),
        DataProduct::Depth => Rows::Depth(book(&rows, None, seen_ns)?),
        DataProduct::Earnings => {
            for (i, row) in rows
                .as_array()
                .ok_or("rows: not an array")?
                .iter()
                .enumerate()
            {
                if let Some(key) = EARNINGS_KERNEL.iter().find(|key| row.get(**key).is_some()) {
                    return Err(format!("row {i}: {key} is the kernel's"));
                }
            }
            let stated = stated::<reference::earnings::Row>(&rows)?;
            let midnight = |row: &reference::earnings::Row| {
                let at = row.report_date?.and_hms_opt(0, 0, 0)?;
                Some(at.and_utc().timestamp())
            };
            for (i, (ts, row)) in stated.iter().enumerate() {
                if midnight(row) != Some(*ts) {
                    return Err(format!(
                        "row {i}: ts_utc {ts} is not report_date's 00:00 UTC"
                    ));
                }
            }
            Rows::Earnings(stated.into_iter().map(|(_, row)| row).collect())
        }
        _ => Rows::None,
    })
}

/// The columns the kernel fills on an earnings row (`hub/reference.rs`,
/// `join.rs`): a process row states none of them.
const EARNINGS_KERNEL: &[&str] = &[
    "item",
    "name",
    "primary",
    "provider",
    "revenue_estimate_provider",
    "revenue_actual_provider",
];

/// `rows`, a process answer's rows of a reference product, as the SDK's
/// `R`: each row's `ts_utc` required and stripped, `item` the hub's.
///
/// # Errors
/// `row <i>: <why>`, the first row off its `$def`.
fn stated<R: DeserializeOwned>(rows: &Value) -> Result<Vec<(i64, R)>, String> {
    let rows = rows.as_array().ok_or("rows: not an array")?;
    (rows.iter().enumerate())
        .map(|(i, row)| {
            let at = |why: String| format!("row {i}: {why}");
            let Value::Object(object) = row else {
                return Err(at("not an object".into()));
            };
            if let Some(key) = fractional("row", row) {
                return Err(at(format!("{key}: a decimal is a string")));
            }
            if let Some((key, _)) =
                (object.iter()).find(|(_, v)| v.as_str().is_some_and(past_store))
            {
                return Err(at(format!("{key} does not fit the store")));
            }
            if let Some(n) = object.get("knowable_utc").and_then(Value::as_i64)
                && n <= 0
            {
                return Err(at(format!("knowable_utc {n} is not positive")));
            }
            let mut object = object.clone();
            let ts = (object.remove("ts_utc").and_then(|v| v.as_i64()))
                .ok_or_else(|| at("no ts_utc".into()))?;
            object
                .entry("item")
                .or_insert_with(|| Value::String(String::new()));
            let row = serde_json::from_value::<R>(Value::Object(object))
                .map_err(|e| at(e.to_string()))?;
            Ok((ts, row))
        })
        .collect()
}

/// The key of the first JSON number in `value` that is not an integer.
fn fractional<'a>(key: &'a str, value: &'a Value) -> Option<&'a str> {
    match value {
        Value::Number(n) if !n.is_i64() && !n.is_u64() => Some(key),
        Value::Object(o) => o.iter().find_map(|(k, v)| fractional(k, v)),
        Value::Array(a) => a.iter().find_map(|v| fractional(key, v)),
        _ => None,
    }
}

/// Whether `word` is a decimal string the store's `Decimal128(38, 10)` cannot
/// hold: more than 10 fractional digits, or more than 28 integer digits.
fn past_store(word: &str) -> bool {
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let word = word.strip_prefix('-').unwrap_or(word);
    let (int, frac) = word.split_once('.').unwrap_or((word, ""));
    digits(int) && digits(frac) && (int.trim_start_matches('0').len() > 28 || frac.len() > 10)
}

/// `rows` as one depth book: each row a [`DepthRow`] of `symbol`, or, where
/// that is `None`, of the `symbol` it carries (a stored answer's).
///
/// # Errors
/// `row <i>: <why>`, the first row off its `$def`.
fn book(
    rows: &Value,
    symbol: Option<&str>,
    ts_init: i64,
) -> Result<Vec<reference::depth::Row>, String> {
    let rows = rows.as_array().ok_or("rows: not an array")?;
    (rows.iter().enumerate())
        .map(|(i, row)| {
            let at = |e: serde_json::Error| format!("row {i}: {e}");
            let mut row = row.clone();
            let symbol = match symbol {
                Some(symbol) => symbol.to_string(),
                None => match row.as_object_mut().and_then(|o| o.remove("symbol")) {
                    Some(Value::String(symbol)) => symbol,
                    _ => return Err(format!("row {i}: no symbol")),
                },
            };
            Ok(DepthRow::deserialize(row)
                .map_err(at)?
                .row(&symbol, ts_init))
        })
        .collect()
}

/// `rows`, a push's, as `product`'s ticks of `symbol`, each stamped `now_ns`
/// as received; a plugin's own product's are [`Pushed`]'s.
///
/// # Errors
/// `row <i>: <why>`, the first row off its `$def`.
pub(crate) fn events(
    product: DataProduct,
    class: InstrumentClass,
    symbol: &str,
    provider: ProviderId,
    rows: &Value,
    now_ns: i64,
) -> Result<Vec<TickEvent>, String> {
    if product == DataProduct::Depth {
        let book = book(rows, Some(symbol), now_ns)?;
        let batch = reference::depth::to_batch(&book).map_err(|e| e.to_string())?;
        return Ok((batch.num_rows() > 0)
            .then_some(TickEvent::Batch(batch))
            .into_iter()
            .collect());
    }
    let rows = rows.as_array().ok_or("rows: not an array")?;
    (rows.iter().enumerate())
        .map(|(i, row)| {
            let at = |e: serde_json::Error| format!("row {i}: {e}");
            Ok(match product {
                DataProduct::Quotes => {
                    let row = QuoteRow::deserialize(row).map_err(at)?;
                    TickEvent::Quote(row.tick(symbol, class, provider, now_ns))
                }
                DataProduct::Trades => {
                    let row = TradeRow::deserialize(row).map_err(at)?;
                    TickEvent::Trade(row.tick(symbol, class, provider, now_ns))
                }
                _ => {
                    return Err(format!(
                        "{} has no live row in taji-plugin/1",
                        product.wire()
                    ));
                }
            })
        })
        .collect()
}

/// `schema/taji.json`'s `QuoteRow`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QuoteRow {
    #[serde(default, deserialize_with = "decimal")]
    bid_price: Option<Decimal>,
    #[serde(default, deserialize_with = "decimal")]
    ask_price: Option<Decimal>,
    #[serde(default, deserialize_with = "size")]
    bid_size: Option<Decimal>,
    #[serde(default, deserialize_with = "size")]
    ask_size: Option<Decimal>,
    #[serde(default, deserialize_with = "ns_string::option::deserialize")]
    ts_event: Option<i64>,
    #[serde(default)]
    delayed: Option<bool>,
    #[serde(default)]
    halted: Option<bool>,
    #[serde(default)]
    session: Option<Session>,
}

/// `schema/taji.json`'s `TradeRow`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TradeRow {
    #[serde(deserialize_with = "price")]
    price: Decimal,
    #[serde(default, deserialize_with = "size")]
    size: Option<Decimal>,
    #[serde(default)]
    exchange: Option<String>,
    #[serde(default)]
    conditions: Vec<String>,
    #[serde(default, deserialize_with = "ns_string::option::deserialize")]
    ts_event: Option<i64>,
    #[serde(default)]
    delayed: Option<bool>,
    #[serde(default)]
    aggressor: Option<Aggressor>,
    #[serde(default)]
    off_exchange: Option<bool>,
}

impl QuoteRow {
    fn tick(
        self,
        symbol: &str,
        class: InstrumentClass,
        provider: ProviderId,
        now_ns: i64,
    ) -> QuoteTick {
        QuoteTick {
            volume: None,
            day: None,
            symbol: symbol.to_string(),
            class,
            provider,
            bid_price: self.bid_price,
            ask_price: self.ask_price,
            bid_size: self.bid_size,
            ask_size: self.ask_size,
            ts_event: self.ts_event,
            ts_init: now_ns,
            delayed: self.delayed,
            halted: self.halted,
            session: self.session.map(|s| s.word().to_string()),
        }
    }
}

impl TradeRow {
    fn tick(
        self,
        symbol: &str,
        class: InstrumentClass,
        provider: ProviderId,
        now_ns: i64,
    ) -> TradeTick {
        TradeTick {
            symbol: symbol.to_string(),
            class,
            provider,
            price: self.price,
            size: self.size,
            exchange: self.exchange,
            conditions: self.conditions,
            ts_event: self.ts_event,
            ts_init: now_ns,
            delayed: self.delayed,
            last_eligible: None,
            aggressor: self.aggressor,
            off_exchange: self.off_exchange,
            bid: None,
            ask: None,
            side: None,
        }
    }
}

/// A `chains` read's `ok`: its rows each a [`ChainRowIn`], the underlying's
/// price, and the instant the snapshot is as of, where the source dates it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChainAnswer {
    rows: Vec<Value>,
    #[serde(default, deserialize_with = "decimal")]
    spot: Option<Decimal>,
    knowable_utc: Option<i64>,
}

/// `schema/taji.json`'s `ChainRow`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChainRowIn {
    contract: String,
    #[serde(default, deserialize_with = "decimal")]
    bid: Option<Decimal>,
    #[serde(default, deserialize_with = "decimal")]
    ask: Option<Decimal>,
    #[serde(default, deserialize_with = "decimal")]
    last: Option<Decimal>,
    #[serde(default, deserialize_with = "decimal")]
    iv: Option<Decimal>,
    #[serde(default, deserialize_with = "decimal")]
    delta: Option<Decimal>,
    #[serde(default, deserialize_with = "decimal")]
    gamma: Option<Decimal>,
    #[serde(default, deserialize_with = "decimal")]
    theta: Option<Decimal>,
    #[serde(default, deserialize_with = "decimal")]
    vega: Option<Decimal>,
    #[serde(default, deserialize_with = "decimal")]
    rho: Option<Decimal>,
    #[serde(default)]
    volume: Option<u64>,
    #[serde(default)]
    open_interest: Option<u64>,
    #[serde(default)]
    tradable: Option<bool>,
    #[serde(default, deserialize_with = "ns_string::option::deserialize")]
    ts: Option<i64>,
}

/// `schema/taji.json`'s `DepthRow`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DepthRow {
    side: Side,
    level: u32,
    #[serde(deserialize_with = "price")]
    price: Decimal,
    #[serde(default, deserialize_with = "size")]
    size: Option<Decimal>,
    #[serde(default)]
    count: Option<u32>,
    #[serde(default, deserialize_with = "ns_string::option::deserialize")]
    ts_event: Option<i64>,
}

/// `schema/taji.json`'s `OrderEvent`; which keys are required is its action's.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OrderRow {
    action: Action,
    #[serde(deserialize_with = "ns_string::deserialize")]
    ts_event: i64,
    #[serde(default, deserialize_with = "order_id")]
    order_id: Option<u64>,
    #[serde(default, deserialize_with = "present")]
    side: Option<Side>,
    #[serde(default, deserialize_with = "order_price")]
    price: Option<Decimal>,
    #[serde(default, deserialize_with = "order_size")]
    size: Option<Decimal>,
    #[serde(default)]
    last: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Action {
    Clear,
    Gap,
    Add,
    Modify,
    Reduce,
    Remove,
    Fill,
    Nothing,
}

impl OrderRow {
    fn event(self) -> Result<OrderEvent, String> {
        let action = match self.action {
            Action::Clear => OrderAction::Clear,
            Action::Gap => OrderAction::Gap,
            Action::Add => OrderAction::Add,
            Action::Modify => OrderAction::Modify,
            Action::Reduce => OrderAction::Reduce,
            Action::Remove => OrderAction::Remove,
            Action::Fill => OrderAction::Fill,
            Action::Nothing => OrderAction::Nothing,
        };
        use OrderAction::{Add, Fill, Modify, Reduce, Remove};
        let needs = |key: &str, held: bool| match held {
            true => Ok(()),
            false => Err(format!("missing field `{key}`")),
        };
        let id = matches!(action, Add | Modify | Reduce | Remove | Fill);
        let placed = matches!(action, Add | Modify);
        let sized = matches!(action, Add | Modify | Reduce | Fill);
        needs("order_id", !id || self.order_id.is_some())?;
        needs("side", !placed || self.side.is_some())?;
        needs("price", !placed || self.price.is_some())?;
        needs("size", !sized || self.size.is_some())?;
        Ok(OrderEvent {
            ts_event: self.ts_event,
            action,
            order_id: self.order_id.filter(|_| id).unwrap_or(0),
            bid: placed && matches!(self.side, Some(Side::Bid)),
            price: self.price.filter(|_| placed).unwrap_or_default(),
            size: self.size.filter(|_| sized).unwrap_or_default(),
            last: self.last,
        })
    }
}

/// A sub's order events typed per `OrderEvent`, refused whole at the first
/// one off it. A run's book opens with `clear` (`opened` false): a book
/// ignores events before it, which would serve an empty book with no word.
pub(crate) fn orders(events: &Value, opened: bool) -> Result<Vec<OrderEvent>, String> {
    let events = events.as_array().ok_or("events: not an array")?;
    let mut typed = Vec::with_capacity(events.len());
    for (i, raw) in events.iter().enumerate() {
        let event = OrderRow::deserialize(raw)
            .map_err(|e| e.to_string())
            .and_then(OrderRow::event)
            .map_err(|why| format!("event {i}: {why}"))?;
        if i == 0 && !opened && event.action != OrderAction::Clear {
            return Err(format!(
                "event 0: a book opens with clear, not {}",
                raw["action"].as_str().unwrap_or_default()
            ));
        }
        typed.push(event);
    }
    Ok(typed)
}

/// A key present is a value: `null` is refused, not read as absent.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

fn order_id<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
    let word = String::deserialize(d)?;
    match word.bytes().all(|b| b.is_ascii_digit()) {
        true => word.parse().map(Some).ok(),
        false => None,
    }
    .ok_or_else(|| serde::de::Error::custom(format!("no order id {}", clip(&word))))
}

fn order_price<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Decimal>, D::Error> {
    price(d).map(Some)
}

fn order_size<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Decimal>, D::Error> {
    match held(d)? {
        n if n.is_sign_negative() => Err(serde::de::Error::custom(format!(
            "a size is never negative: {n}"
        ))),
        n => Ok(Some(n)),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Side {
    Bid,
    Ask,
}

impl DepthRow {
    fn row(self, symbol: &str, ts_init: i64) -> reference::depth::Row {
        reference::depth::Row {
            symbol: symbol.to_string(),
            ts_event: self.ts_event.unwrap_or(ts_init),
            ts_init,
            side: Some(
                match self.side {
                    Side::Bid => "bid",
                    Side::Ask => "ask",
                }
                .to_string(),
            ),
            level: self.level.into(),
            price: Some(self.price),
            size: self.size,
            count: self.count.map(i64::from),
            ..Default::default()
        }
    }
}

#[derive(Deserialize)]
enum Session {
    #[serde(rename = "pre")]
    Pre,
    #[serde(rename = "regular")]
    Regular,
    #[serde(rename = "post")]
    Post,
    #[serde(rename = "24h")]
    H24,
}

impl Session {
    fn word(&self) -> &'static str {
        match self {
            Self::Pre => "pre",
            Self::Regular => "regular",
            Self::Post => "post",
            Self::H24 => "24h",
        }
    }
}

/// A decimal string, never a JSON number, which may not hold it exactly; one
/// the store's columns hold ([`dec_mantissa`]), so no sum or mid of it
/// overflows.
fn held<'de, D: Deserializer<'de>>(d: D) -> Result<Decimal, D::Error> {
    let word = String::deserialize(d)?;
    let n: Decimal = word
        .parse()
        .map_err(|_| serde::de::Error::custom(format!("no decimal string {}", clip(&word))))?;
    match dec_mantissa(n) {
        Some(_) => Ok(n),
        None => Err(serde::de::Error::custom(format!(
            "{n} is past what the store holds"
        ))),
    }
}

fn price<'de, D: Deserializer<'de>>(d: D) -> Result<Decimal, D::Error> {
    match held(d)? {
        n if n <= Decimal::ZERO => Err(serde::de::Error::custom(format!(
            "a price is never zero or negative: {n}"
        ))),
        n => Ok(n),
    }
}

fn decimal<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Decimal>, D::Error> {
    #[derive(Deserialize)]
    struct Word(#[serde(deserialize_with = "held")] Decimal);
    Ok(Option::<Word>::deserialize(d)?.map(|Word(d)| d))
}

fn size<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Decimal>, D::Error> {
    match decimal(d)? {
        Some(n) if n.is_sign_negative() => Err(serde::de::Error::custom(format!(
            "a size is never negative: {n}"
        ))),
        n => Ok(n),
    }
}

/// Every process source's `Facts::rows`: [`Remote::read`] admitted only
/// answers that type, so a stored one that does not is logged, never served.
fn rows(product: DataProduct, raw: &Value, seen: i64) -> Rows {
    typed(product, raw, seen.saturating_mul(1_000_000_000)).unwrap_or_else(|e| {
        log::error!("a process source's stored {} answer: {e}", product.wire());
        Rows::None
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeMap;

    use arrow::array::AsArray;
    use arrow::datatypes::{Float64Type, Int64Type};
    use taji_plugin::SourceRead;
    use taji_plugin::vendor::brokerage::parse_item;

    use super::*;

    /// [`super::facts`] of a plugin that states no version.
    fn facts(
        manifest: &Manifest,
        decl: &SourceDecl,
    ) -> Result<(&'static Facts, ProviderId), String> {
        super::facts(manifest, decl, None)
    }

    /// A plugin of no product.
    fn bare() -> Manifest {
        Manifest::parse("id = \"host\"\nname = \"Host\"\nversion = \"0.1.0\"\n")
    }

    /// Plugin `id`'s manifest declaring `levels`, read at history and live.
    fn levels(id: &str) -> (Manifest, SourceDecl) {
        let m = Manifest::parse(&format!(
            "id = \"{id}\"\nname = \"L\"\nversion = \"0.1.0\"\n\n[process]\nrun = [\"l\"]\n\n[[products]]\nname = \"levels\"\ndescription = \"A ladder.\"\ncolumns = [{{ name = \"ts_utc\", type = \"int\" }}, {{ name = \"price\", type = \"decimal\" }}, {{ name = \"size\", type = \"float\", nullable = true }}]\n"
        ));
        let mut row = decl(id, ["index", &format!("{id}.levels"), "history"]);
        let mut live = row.reads.as_ref().unwrap()[0].clone();
        live.span = "live".into();
        live.delay_s = Some(0);
        row.reads.as_mut().unwrap().push(live);
        (m, row)
    }

    #[test]
    fn a_process_derives_from_the_core_products_it_reads_that_stream() {
        let (mut m, row) = levels("host-derive");
        m.grants.reads = ["chains", "bars", "other.levels"].map(String::from).into();
        let (facts, _) = facts(&m, &row).unwrap();
        assert_eq!(facts.derives_from, [DataProduct::Chains]);
    }

    #[test]
    fn a_plugins_own_product_is_read_at_either_span() {
        let (m, row) = levels("host-own");
        let (facts, _) = facts(&m, &row).unwrap();
        let levels = DataProduct::of_wire("host-own.levels").expect("registered");
        assert_eq!(
            facts.reads,
            [
                (InstrumentClass::Index, levels, Span::History),
                (InstrumentClass::Index, levels, Span::Live),
            ]
        );
        let own = levels.own().unwrap();
        assert_eq!(own.description, "A ladder.");
        let types: Vec<(&str, &DataType, bool)> = (own.schema.fields().iter())
            .map(|f| (f.name().as_str(), f.data_type(), f.is_nullable()))
            .collect();
        assert_eq!(
            types,
            [
                ("ts_utc", &DataType::Int64, false),
                ("price", &taji_plugin::vendor::brokerage::read::DEC, false),
                ("size", &DataType::Float64, true),
                ("knowable_utc", &DataType::Int64, false),
                ("recorded", &DataType::Boolean, false),
                ("version", &DataType::Utf8, false),
                ("stated", &DataType::Boolean, false),
            ]
        );
        for field in &own.schema.fields()[3..] {
            assert!(
                field.metadata()["doc"].starts_with("The kernel's: "),
                "{}",
                field.name()
            );
        }
        assert_eq!(
            own.schema.metadata().get("computed_by").map(String::as_str),
            Some(r#"{"plugin":"host-own","version":"0.1.0"}"#)
        );
        assert!(!own.schema.metadata().contains_key("model"));
    }

    #[test]
    fn a_feature_product_carries_field_and_schema_metadata() {
        let m = Manifest::parse(
            "id = \"host-feat\"\n\
             name = \"F\"\n\
             version = \"1.2.3\"\n\n\
             [process]\n\
             run = [\"f\"]\n\n\
             [[products]]\n\
             name = \"profile\"\n\
             description = \"By-price profile.\"\n\
             shape = \"profile\"\n\
             model = \"Black-Scholes over chain iv.\"\n\
             columns = [\n\
               { name = \"ts_utc\", type = \"int\" },\n\
               { name = \"price\", type = \"list<decimal>\", unit = \"price\" },\n\
               { name = \"value\", type = \"list<float>\", unit = \"usd\", estimated = true, doc = \"Net exposure.\" },\n\
             ]\n",
        );
        let row = decl("host-feat", ["index", "host-feat.profile", "history"]);
        facts(&m, &row).unwrap();
        let product = DataProduct::of_wire("host-feat.profile").expect("registered");
        let own = product.own().unwrap();
        assert_eq!(
            own.schema.metadata().get("computed_by").map(String::as_str),
            Some(r#"{"plugin":"host-feat","version":"1.2.3"}"#)
        );
        assert_eq!(
            own.schema.metadata().get("model").map(String::as_str),
            Some("Black-Scholes over chain iv.")
        );
        assert!(own.schema.field(0).metadata().is_empty());
        assert_eq!(
            own.schema
                .field(1)
                .metadata()
                .get("unit")
                .map(String::as_str),
            Some("price")
        );
        assert!(!own.schema.field(1).metadata().contains_key("estimated"));
        assert_eq!(
            own.schema
                .field(2)
                .metadata()
                .get("unit")
                .map(String::as_str),
            Some("usd")
        );
        assert_eq!(
            own.schema
                .field(2)
                .metadata()
                .get("estimated")
                .map(String::as_str),
            Some("true")
        );
        assert_eq!(
            own.schema
                .field(2)
                .metadata()
                .get("doc")
                .map(String::as_str),
            Some("Net exposure.")
        );
    }

    #[test]
    fn another_plugins_product_is_refused() {
        let (m, row) = levels("host-own");
        facts(&m, &row).unwrap();
        for product in ["host-own.levels", "never.seen"] {
            assert_eq!(
                facts(&bare(), &decl("host-thief", ["index", product, "history"])).map(|_| ()),
                Err(format!(
                    "source host-thief: reads {product}: not this plugin's product"
                ))
            );
        }
        let (m, mut row) = levels("host-span");
        row.reads.as_mut().unwrap()[0].span = "now".into();
        assert_eq!(
            facts(&m, &row).map(|_| ()),
            Err("source host-span: reads host-span.levels now: a span is history or live".into())
        );
        assert_eq!(ProviderId::from_wire("host-thief"), None);
    }

    /// Plugin `id`'s [`Own`] of `product`, its manifest `m` and source `row`
    /// registered.
    fn own_of(m: &Manifest, row: &SourceDecl, product: &str) -> (Own, ProviderId) {
        let (_, provider) = facts(m, row).unwrap();
        let product = DataProduct::of_wire(product).unwrap();
        (Owns::new(m).of(product).unwrap().clone(), provider)
    }

    /// Its own product's `history` rows are held to its columns, and the
    /// kernel's are the kernel's to state.
    #[test]
    fn an_answer_off_its_products_columns_is_refused() {
        let (m, row) = levels("host-answer");
        let (own, _) = own_of(&m, &row, "host-answer.levels");
        let typed = |rows: Value| -> Result<usize, String> {
            let stamped = own.stamped(&rows, |_| 9, false)?;
            own.product
                .batch(&Value::Array(stamped))
                .map(|b| b.num_rows())
        };
        let row = json!({ "ts_utc": 1, "price": "20.5", "size": null });
        assert_eq!(typed(json!([row])), Ok(1));
        let mut extra = row.clone();
        extra["level"] = 1.into();
        assert_eq!(
            typed(json!([row, extra])),
            Err("row 1: no column level".into())
        );
        let mut stringed = row.clone();
        stringed["ts_utc"] = "1".into();
        assert_eq!(
            typed(json!([stringed])),
            Err("row 0: ts_utc is not int".into())
        );
        for kernels in taji_plugin::KERNELS {
            let mut stated = row.clone();
            stated[kernels] = 1.into();
            assert_eq!(
                typed(json!([row, stated])),
                Err(format!("row 1: no column {kernels}"))
            );
        }
    }

    /// A shapeless product's push is one frame, rows sharing an instant
    /// (a ladder), each stamped by the kernel.
    #[test]
    fn a_pushed_row_of_its_own_product_types_as_one_frame() {
        let (m, row) = levels("host-frame");
        let (own, provider) = own_of(&m, &row, "host-frame.levels");
        let pushed = Pushed::new(
            &own,
            "host-frame",
            &Cx::new("host-frame", taji_plugin::Post::new(|_| {})),
            provider,
            &toy_ticks(own.product),
        );
        let push = |rows: Value| pushed.events(&rows, 7_000_000_000);
        let rows = json!([
            { "ts_utc": 1, "price": "20.25", "size": 100.0 },
            { "ts_utc": 1, "price": "20.50", "size": null },
            { "ts_utc": 1, "price": "20.75" },
        ]);
        let [TickEvent::Batch(batch)] = &push(rows).unwrap()[..] else {
            panic!("one frame");
        };
        assert_eq!(batch.num_rows(), 3);
        assert_eq!(batch.schema(), own.product.own().unwrap().schema);
        assert!(push(json!([])).unwrap().is_empty(), "no rows, no frame");
        assert_eq!(
            push(json!([{ "ts_utc": 1, "price": "1", "level": 2 }])).map(|_| ()),
            Err("row 0: no column level".into())
        );
    }

    /// Each push of its own product is told to its health: the rows served,
    /// or a refused push with each row it held and why.
    #[test]
    fn a_push_tells_its_rows_served_or_refused() {
        let (m, row) = levels("host-told");
        let (_, provider) = facts(&m, &row).unwrap();
        let teller = Teller::default();
        let heard = Arc::new(Mutex::new(Vec::new()));
        let into = heard.clone();
        teller.hear(move |told| lock(&into).push(told));
        let owns = Owns::new(&m).told(&teller);
        let own = owns
            .of(DataProduct::of_wire("host-told.levels").unwrap())
            .unwrap();
        let pushed = Pushed::new(
            own,
            "host-told",
            &Cx::new("host-told", taji_plugin::Post::new(|_| {})),
            provider,
            &toy_ticks(own.product),
        );
        let push = |rows: Value| pushed.events(&rows, 7_000_000_000).map(drop);
        push(json!([{ "ts_utc": 1, "price": "1" }, { "ts_utc": 1, "price": "2" }])).unwrap();
        let off = json!([{ "ts_utc": 2, "price": "1" }, { "ts_utc": 2, "price": "1", "level": 2 }]);
        assert!(push(off).is_err());
        let rows = |served, refused| Told::Rows {
            product: "host-told.levels".into(),
            served,
            refused,
            read: None,
        };
        assert_eq!(
            *lock(&heard),
            [
                rows(2, None),
                rows(0, Some((2, "row 1: no column level".into())))
            ]
        );
    }

    /// `product`'s live ask of `index:$TOY`.
    pub(crate) fn toy_ticks(product: DataProduct) -> TickAsk {
        TickAsk {
            class: InstrumentClass::Index,
            product,
            asked: parse_item("index:$TOY").unwrap(),
            from: None,
            expiry: None,
            right: None,
            strike_min: None,
            strike_max: None,
            words: Default::default(),
            session: EquitySession::H24,
        }
    }

    /// Plugin `id`'s feature product `p` of `shape` on `columns`, read live.
    fn shaped(id: &str, shape: &str, columns: &str) -> (Own, ProviderId) {
        let m = Manifest::parse(&format!(
            "id = \"{id}\"\nname = \"F\"\nversion = \"2.1.0\"\n\n[process]\nrun = [\"f\"]\n\n[[products]]\nname = \"p\"\ndescription = \"P.\"\nshape = \"{shape}\"\nwords = [{{ name = \"lens\", type = \"string\", values = [\"gamma\", \"delta\"], default = \"gamma\" }}]\ncolumns = [{columns}]\n"
        ));
        let mut row = decl(id, ["index", &format!("{id}.p"), "live"]);
        row.reads.as_mut().unwrap()[0].delay_s = Some(0);
        own_of(&m, &row, &format!("{id}.p"))
    }

    /// A pushed row is knowable at its receipt, computed by its plugin's
    /// version, not recorded; a second row at one instant is dropped and the
    /// feed goes on.
    #[test]
    fn a_pushed_row_is_stamped_at_its_receipt_and_final_at_its_instant() {
        let (own, provider) = shaped(
            "host-final",
            "values",
            "{ name = \"ts_utc\", type = \"int\" }, { name = \"v\", type = \"float\" }",
        );
        let pushed = Pushed::new(
            &own,
            "host-final",
            &Cx::new("host-final", taji_plugin::Post::new(|_| {})),
            provider,
            &toy_ticks(own.product),
        );
        let rows = |events: Vec<TickEvent>| -> Vec<(i64, f64, i64, bool, String)> {
            let [TickEvent::Batch(batch)] = &events[..] else {
                return Vec::new();
            };
            let (ts, v) = (
                batch.column(0).as_primitive::<Int64Type>(),
                batch.column(1).as_primitive::<Float64Type>(),
            );
            let (knowable, recorded) = (
                batch.column(2).as_primitive::<Int64Type>(),
                batch.column(3).as_boolean(),
            );
            let version = batch.column(4).as_string::<i32>();
            (0..batch.num_rows())
                .map(|i| {
                    (
                        ts.value(i),
                        v.value(i),
                        knowable.value(i),
                        recorded.value(i),
                        version.value(i).to_string(),
                    )
                })
                .collect()
        };
        let at = 1_764_500_000_250_000_000;
        let first = json!([{ "ts_utc": 60, "v": 1.0 }, { "ts_utc": 60, "v": 2.0 }, { "ts_utc": 120, "v": 3.0 }]);
        assert_eq!(
            rows(pushed.events(&first, at).unwrap()),
            [
                (60, 1.0, 1_764_500_000, false, "2.1.0".into()),
                (120, 3.0, 1_764_500_000, false, "2.1.0".into()),
            ]
        );
        let again = json!([{ "ts_utc": 120, "v": 4.0 }, { "ts_utc": 180, "v": 5.0 }]);
        assert_eq!(
            rows(pushed.events(&again, at + 60_000_000_000).unwrap()),
            [(180, 5.0, 1_764_500_060, false, "2.1.0".into())]
        );
        let repeat = json!([{ "ts_utc": 180, "v": 6.0 }]);
        assert!(pushed.events(&repeat, at).unwrap().is_empty());
    }

    /// Marks are events: two at one instant are both kept.
    #[test]
    fn a_marks_row_may_share_its_instant() {
        let (own, provider) = shaped(
            "host-marks",
            "marks",
            "{ name = \"ts_utc\", type = \"int\" }, { name = \"price\", type = \"decimal\" }, { name = \"size\", type = \"float\" }",
        );
        let pushed = Pushed::new(
            &own,
            "host-marks",
            &Cx::new("host-marks", taji_plugin::Post::new(|_| {})),
            provider,
            &toy_ticks(own.product),
        );
        let marks = json!([
            { "ts_utc": 60, "price": "20.25", "size": 100.0 },
            { "ts_utc": 60, "price": "20.50", "size": 50.0 },
        ]);
        let [TickEvent::Batch(batch)] = &pushed.events(&marks, 7_000_000_000).unwrap()[..] else {
            panic!("one frame");
        };
        assert_eq!(batch.num_rows(), 2);
        let [TickEvent::Batch(batch)] = &pushed.events(&marks, 8_000_000_000).unwrap()[..] else {
            panic!("one frame");
        };
        assert_eq!(batch.num_rows(), 2);
    }

    /// A `figures` product's figure words, which the manifest adds, are the fold's: in no store
    /// key or plugin ask, so not its own; its other words, and a product without `figures`,
    /// register as declared.
    #[test]
    fn a_figures_products_own_words_hold_no_figure_word() {
        let manifest = |id: &str, figures: &str, words: &str| {
            Manifest::parse(&format!(
                "id = \"{id}\"\nname = \"F\"\nversion = \"2.1.0\"\n\n[process]\nrun = [\"f\"]\n\n[[products]]\nname = \"p\"\ndescription = \"P.\"\nshape = \"cells\"\n{figures}words = [{{ name = \"lens\", type = \"string\", values = [\"gamma\", \"delta\"], default = \"gamma\" }}{words}]\ncolumns = [{{ name = \"ts_utc\", type = \"int\" }}, {{ name = \"span_ms\", type = \"int\" }}, {{ name = \"price\", type = \"list<decimal>\" }}, {{ name = \"value\", type = \"list<float>\", fold = \"sum\" }}, {{ name = \"buy\", type = \"list<float>\", fold = \"sum\" }}, {{ name = \"sell\", type = \"list<float>\", fold = \"sum\" }}]\n"
            ))
        };
        let own = |m: &Manifest| {
            let own = product(m, &m.products[0]).unwrap().own().unwrap();
            (own.words.to_vec(), own.defaults.to_vec())
        };
        assert_eq!(
            own(&manifest("host-figures", "figures = \"footprint\"\n", "")),
            (vec!["lens"], vec!["gamma"])
        );
        assert_eq!(
            own(&manifest(
                "host-no-figures",
                "",
                ", { name = \"row\", type = \"float\", default = 0 }, { name = \"imbalance\", type = \"float\", default = 3 }, { name = \"imbalance_min\", type = \"float\", default = 0 }, { name = \"stack\", type = \"int\", default = 3 }"
            )),
            (
                vec!["lens", "row", "imbalance", "imbalance_min", "stack"],
                vec!["gamma", "0", "3", "0", "3"]
            )
        );
    }

    /// An ask without a word and one naming its default are recorded under
    /// one key; another value is another key.
    #[test]
    fn default_filled_words_share_a_key() {
        let (own, provider) = shaped(
            "host-words",
            "values",
            "{ name = \"ts_utc\", type = \"int\" }, { name = \"v\", type = \"float\" }",
        );
        let key = |words: &[(&str, &str)]| {
            let words: Words = (words.iter())
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect();
            ProductKey::own(
                provider,
                own.product,
                InstrumentClass::Index,
                Some("$TOY".into()),
                &words,
            )
        };
        assert_eq!(key(&[]).asked.as_deref(), Some("lens=gamma"));
        assert_eq!(key(&[]), key(&[("lens", "gamma")]));
        assert_eq!(key(&[]), key(&[("lens", "gamma"), ("session", "regular")]));
        assert_ne!(key(&[]), key(&[("lens", "delta")]));
    }

    /// A live sub's rows are recorded under its words, as a read of them is.
    #[test]
    fn a_pushed_row_is_recorded_under_its_subs_words() {
        let (mut own, provider) = shaped(
            "host-sub-words",
            "values",
            "{ name = \"ts_utc\", type = \"int\" }, { name = \"v\", type = \"float\" }",
        );
        own.store = true;
        let ask = TickAsk {
            words: [("lens".to_string(), "delta".to_string())].into(),
            ..toy_ticks(own.product)
        };
        let pushed = Pushed::new(
            &own,
            "host-sub-words",
            &Cx::new("host-sub-words", taji_plugin::Post::new(|_| {})),
            provider,
            &ask,
        );
        assert_eq!(
            pushed.key.and_then(|key| key.asked).as_deref(),
            Some("lens=delta")
        );
    }

    #[test]
    fn a_span_asks_only_what_is_not_recorded_each_piece_reaching_it() {
        assert_eq!(unrecorded((100, 200), (100, 200)), []);
        assert_eq!(unrecorded((120, 180), (100, 200)), []);
        assert_eq!(unrecorded((50, 150), (100, 200)), [(50, 100)]);
        assert_eq!(unrecorded((150, 250), (100, 200)), [(200, 250)]);
        assert_eq!(unrecorded((50, 250), (100, 200)), [(50, 100), (200, 250)]);
        assert_eq!(unrecorded((10, 20), (100, 200)), [(10, 100)]);
        assert_eq!(unrecorded((300, 400), (100, 200)), [(200, 400)]);
    }

    /// A store in memory as the hub's holds one: a key's span, its rows, and
    /// a load clipped to the span; the log names each call that recorded.
    #[cfg(unix)]
    #[derive(Default)]
    struct Shelf(Mutex<Vec<Shelved>>, Mutex<Vec<&'static str>>);

    #[cfg(unix)]
    impl Shelf {
        /// `rows` kept under `key`, its span grown by `span`; `call` logged.
        fn keep(
            &self,
            call: &'static str,
            key: &ProductKey,
            rows: &[(i64, String)],
            span: (i64, i64),
        ) {
            lock(&self.1).push(call);
            let mut held = lock(&self.0);
            match held.iter_mut().find(|(k, ..)| k == key) {
                Some((_, (start, end), kept)) => {
                    if *start < *end && span.0 <= *end && *start <= span.1 {
                        (*start, *end) = ((*start).min(span.0), (*end).max(span.1));
                    } else if *start >= *end {
                        (*start, *end) = span;
                    }
                    kept.extend_from_slice(rows);
                }
                None => held.push((key.clone(), span, rows.to_vec())),
            }
        }
    }

    /// A key, its span and its rows.
    #[cfg(unix)]
    type Shelved = (ProductKey, (i64, i64), Vec<(i64, String)>);

    #[cfg(unix)]
    impl taji_plugin::vendor::Host for Shelf {
        fn gate(&self, _: &str) -> Result<Arc<taji_plugin::vendor::Gate>, VendorError> {
            Ok(Arc::new(taji_plugin::vendor::Gate::new(2)))
        }
        fn access(&self, _: &str, _: InstrumentClass, _: Option<DataProduct>) -> Option<Access> {
            None
        }
        fn seat_grants(&self, _: &str, _: Plan) {}
        fn forget_grants(&self, _: &str) {}
        fn why_not(&self, _: &str, _: InstrumentClass, _: DataProduct, _: Span) -> Option<String> {
            None
        }
        fn lapse(&self, _: &str, _: &str) {}
        fn keep_warm(&self, _: &str, _: std::time::Duration, _: taji_plugin::vendor::Warm) {}
        fn login(&self, _: &str, _: Option<taji_plugin::vendor::Env>) -> Option<Login> {
            None
        }
        fn range(&self, _: &str, key: &ProductKey) -> Option<(i64, i64)> {
            let held = lock(&self.0);
            (held.iter().find(|(k, ..)| k == key)).map(|(_, span, _)| *span)
        }
        fn load(
            &self,
            _: &str,
            key: &ProductKey,
            from: i64,
            to: i64,
        ) -> Result<Vec<(i64, String)>, String> {
            let held = lock(&self.0);
            Ok((held.iter().find(|(k, ..)| k == key))
                .map(|(_, span, rows)| {
                    (rows.iter())
                        .filter(|(ts, _)| from.max(span.0) <= *ts && *ts < to.min(span.1))
                        .cloned()
                        .collect()
                })
                .unwrap_or_default())
        }
        fn write(
            &self,
            _: &str,
            key: &ProductKey,
            rows: &[(i64, String)],
            span: (i64, i64),
            _: i64,
        ) -> Result<(), String> {
            self.keep("write", key, rows, span);
            Ok(())
        }
        fn extend(
            &self,
            _: &str,
            key: &ProductKey,
            rows: &[(i64, String)],
            span: (i64, i64),
            _: i64,
        ) -> Result<(), String> {
            self.keep("extend", key, rows, span);
            Ok(())
        }
    }

    /// A `store` product its source declares at `live` alone has no `history`
    /// door: the rows its plugin pushed answer a read, and its process is
    /// never asked.
    #[cfg(unix)]
    #[test]
    fn a_store_product_declared_live_alone_answers_its_recorded_rows() {
        let dir = tempfile::tempdir().unwrap();
        let asked = dir.path().join("asked");
        let m = Manifest::parse(
            "id = \"host-live-alone\"\nname = \"L\"\nversion = \"0.1.0\"\n\n[process]\nrun = [\"l\"]\n\n[[sources]]\nid = \"host-live-alone\"\nreads = [{ class = \"index\", product = \"host-live-alone.levels\", span = \"live\", delay_s = 0 }]\n\n[[products]]\nname = \"levels\"\ndescription = \"L.\"\nshape = \"values\"\nstore = true\ncolumns = [{ name = \"ts_utc\", type = \"int\" }, { name = \"v\", type = \"float\" }]\n",
        );
        let (facts, provider) = facts(&m, &m.sources[0]).unwrap();
        let owns = Arc::new(Owns::new(&m));
        let own = owns
            .of(DataProduct::of_wire("host-live-alone.levels").unwrap())
            .unwrap()
            .clone();
        let spec = crate::Spec {
            id: "host-live-alone".into(),
            argv: vec![
                "/bin/sh".into(),
                "-c".into(),
                format!("touch {}", asked.display()),
            ],
            code: dir.path().to_path_buf(),
            home: dir.path().join("plugins").join("host-live-alone"),
            state: dir.path().to_path_buf(),
            call_timeout: std::time::Duration::from_secs(5),
            hosts: Vec::new(),
            installed: false,
            relay: None,
            read: Vec::new(),
            env: Vec::new(),
            python: None,
            bun: None,
            ceiling: None,
            resolve: crate::proxy::system,
        };
        let remote = Remote {
            process: Process::new(spec, &Ok(crate::Backend::Unsandboxed)),
            facts,
            provider,
            streams: None,
            sign_in: None,
            bars: None,
            owns,
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let shelf = Arc::new(Shelf::default());
        let door: std::sync::Weak<dyn taji_plugin::vendor::Host> =
            Arc::downgrade(&(shelf.clone() as Arc<dyn taji_plugin::vendor::Host>));
        let cx = Cx::hub(door, rt.handle().clone(), "host-live-alone");
        let pushed = Pushed::new(
            &own,
            "host-live-alone",
            &cx,
            provider,
            &toy_ticks(own.product),
        );
        let now = now_s();
        let (t1, t2) = (now - 20, now - 10);
        for (ts, v) in [(t1, 1.0), (t2, 2.0)] {
            pushed
                .events(&json!([{ "ts_utc": ts, "v": v }]), ts * 1_000_000_000)
                .unwrap();
        }
        let read = |from: Option<i64>| {
            let ask = Unit {
                product: own.product,
                class: InstrumentClass::Index,
                asked: Some(parse_item("index:$TOY").unwrap()),
                from,
                to: None,
                limit: None,
                words: BTreeMap::new(),
                refresh: false,
            };
            let answer = rt.block_on(remote.read(&cx, &ask)).unwrap();
            answer["rows"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| (row["ts_utc"].as_i64().unwrap(), row["recorded"].clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(read(Some(t1)), [(t1, true.into()), (t2, true.into())]);
        assert_eq!(read(None), [(t2, true.into())]);
        assert!(!asked.exists(), "its process was asked");
    }

    #[test]
    fn a_walk_cuts_its_lacks_on_the_grid_newest_first_and_asks_nothing_past_its_reach() {
        let piece = Some(300);
        assert_eq!(
            walk(vec![(1_000, 2_000)], None, piece, None),
            (
                vec![
                    (1_800, 2_000),
                    (1_500, 1_800),
                    (1_200, 1_500),
                    (1_000, 1_200)
                ],
                Vec::new()
            )
        );
        assert_eq!(
            walk(
                vec![(600, 1_000), (2_000, 2_400)],
                Some((1_000, 2_000)),
                piece,
                None
            ),
            (
                vec![(900, 1_000), (600, 900), (2_000, 2_100), (2_100, 2_400)],
                Vec::new()
            ),
            "past the recorded span oldest first, so each claim reaches it"
        );
        assert_eq!(
            walk(vec![(1_000, 2_000)], None, piece, Some(1_700)),
            (vec![(1_800, 2_000), (1_700, 1_800)], vec![(1_000, 1_700)])
        );
        assert_eq!(
            walk(vec![(1_000, 2_000)], None, piece, Some(2_500)),
            (Vec::new(), vec![(1_000, 2_000)])
        );
        assert_eq!(
            walk(vec![(1_000, 2_000)], None, None, None),
            (vec![(1_000, 2_000)], Vec::new())
        );
    }

    /// A marks product `<id>.p` read at `history` with `keys`, its process answering
    /// each call two rows, at its `from` and the second after, and logging each call's
    /// `from` and `to` to `asked`.
    #[cfg(unix)]
    fn walked(dir: &std::path::Path, id: &str, keys: &str) -> (Remote, Own) {
        let asked = dir.join("asked");
        let at =
            |key: &str| format!(r#"$(printf %s "$call" | sed -n 's/.*"{key}":\([0-9]*\).*/\1/p')"#);
        let script = format!(
            r#"printf '{{"hello":"taji-plugin/1","id":"{id}"}}\n'; IFS= read -r _; while IFS= read -r call; do n={n}; f={f}; t={t}; echo "$f $t" >> {asked}; printf '{{"id":%s,"ok":{{"rows":[{{"ts_utc":%s,"price":"1","size":1.0}},{{"ts_utc":%s,"price":"1","size":1.0}}]}}}}\n' "$n" "$f" "$((f+1))"; done"#,
            n = at("id"),
            f = at("from"),
            t = at("to"),
            asked = asked.display(),
        );
        scripted(dir, id, keys, script)
    }

    /// [`walked`]'s product, its process the shell `script`.
    #[cfg(unix)]
    fn scripted(dir: &std::path::Path, id: &str, keys: &str, script: String) -> (Remote, Own) {
        let m = Manifest::parse(&format!(
            "id = \"{id}\"\nname = \"W\"\nversion = \"0.1.0\"\n\n[process]\nrun = [\"w\"]\n\n[[sources]]\nid = \"{id}\"\nreads = [{{ class = \"index\", product = \"{id}.p\", span = \"history\" }}]\n\n[[products]]\nname = \"p\"\ndescription = \"P.\"\nshape = \"marks\"\nstore = true\n{keys}\ncolumns = [{{ name = \"ts_utc\", type = \"int\" }}, {{ name = \"price\", type = \"decimal\" }}, {{ name = \"size\", type = \"float\" }}]\n"
        ));
        let (facts, provider) = facts(&m, &m.sources[0]).unwrap();
        let spec = crate::Spec {
            id: id.into(),
            argv: vec!["/bin/sh".into(), "-c".into(), script],
            code: dir.to_path_buf(),
            home: dir.join("plugins").join(id),
            state: dir.to_path_buf(),
            call_timeout: std::time::Duration::from_secs(5),
            hosts: Vec::new(),
            installed: false,
            relay: None,
            read: Vec::new(),
            env: Vec::new(),
            python: None,
            bun: None,
            ceiling: None,
            resolve: crate::proxy::system,
        };
        let owns = Arc::new(Owns::new(&m));
        let own = owns
            .of(DataProduct::of_wire(&format!("{id}.p")).unwrap())
            .unwrap()
            .clone();
        let remote = Remote {
            process: Process::new(spec, &Ok(crate::Backend::Unsandboxed)),
            facts,
            provider,
            streams: None,
            sign_in: None,
            bars: None,
            owns,
        };
        (remote, own)
    }

    /// A product declaring an int word `span_ms` is asked `piece_s` columns a call, at its
    /// default column `piece_s` seconds; one declaring none, `piece_s` seconds.
    #[test]
    fn a_span_product_is_asked_piece_s_columns_a_call() {
        let m = Manifest::parse(
            "id = \"host-span\"\nname = \"S\"\nversion = \"0.1.0\"\n\n[process]\nrun = [\"s\"]\n\n[[sources]]\nid = \"host-span\"\nreads = [{ class = \"index\", product = \"host-span.p\", span = \"history\" }, { class = \"index\", product = \"host-span.q\", span = \"history\" }]\n\n[[products]]\nname = \"p\"\ndescription = \"P.\"\nshape = \"marks\"\nstore = true\npiece_s = 300\nwords = [{ name = \"span_ms\", type = \"int\", default = 1000, min = 100 }]\ncolumns = [{ name = \"ts_utc\", type = \"int\" }, { name = \"price\", type = \"decimal\" }, { name = \"size\", type = \"float\" }]\n\n[[products]]\nname = \"q\"\ndescription = \"Q.\"\nshape = \"marks\"\nstore = true\npiece_s = 300\ncolumns = [{ name = \"ts_utc\", type = \"int\" }, { name = \"price\", type = \"decimal\" }, { name = \"size\", type = \"float\" }]\n",
        );
        facts(&m, &m.sources[0]).unwrap();
        let owns = Owns::new(&m);
        let own = |name: &str| {
            owns.of(DataProduct::of_wire(&format!("host-span.{name}")).unwrap())
                .unwrap()
        };
        let ask = |product: DataProduct, span: Option<&str>| Unit {
            product,
            class: InstrumentClass::Index,
            asked: None,
            from: Some(0),
            to: Some(86_400),
            limit: None,
            words: span
                .map(|s| BTreeMap::from([("span_ms".to_string(), s.to_string())]))
                .unwrap_or_default(),
            refresh: false,
        };
        let (p, q) = (own("p"), own("q"));
        let day = |piece| walk(vec![(0, 86_400)], None, piece, None).0;
        assert_eq!(
            day(p.piece_at(&ask(p.product, Some("60000")))),
            [
                (72_000, 86_400),
                (54_000, 72_000),
                (36_000, 54_000),
                (18_000, 36_000),
                (0, 18_000)
            ],
            "300 columns of a minute a call"
        );
        assert_eq!(p.piece_at(&ask(p.product, Some("100"))), Some(30));
        assert_eq!(p.piece_at(&ask(p.product, None)), Some(300), "its default");
        assert_eq!(q.piece_at(&ask(q.product, Some("60000"))), Some(300));
    }

    /// A product declaring `piece_s` is asked a span in pieces on its grid, newest first,
    /// nothing older than its `reach_s`, which stays unclaimed; an answer's rows in a second
    /// holding a pushed row are dropped before they are recorded. Without the keys, one call.
    #[cfg(unix)]
    #[test]
    fn heavy_a_read_walks_what_it_lacks_in_pieces_and_live_keeps_its_seconds() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let now = now_s();
        let base = (now - 3_000).div_euclid(300) * 300 + 100;
        let span = (base, base + 1_000);
        let run = |id: &str, keys: &str, push: Option<i64>, (from, to): (i64, i64)| {
            let dir = tempfile::tempdir().unwrap();
            let (remote, own) = walked(dir.path(), id, keys);
            let shelf = Arc::new(Shelf::default());
            let door: std::sync::Weak<dyn taji_plugin::vendor::Host> =
                Arc::downgrade(&(shelf.clone() as Arc<dyn taji_plugin::vendor::Host>));
            let cx = Cx::hub(door, rt.handle().clone(), id);
            if let Some(ts) = push {
                Pushed::new(&own, id, &cx, remote.provider, &toy_ticks(own.product))
                    .events(
                        &json!([{ "ts_utc": ts, "price": "9", "size": 9.0 }]),
                        ts * 1_000_000_000,
                    )
                    .unwrap();
            }
            let ask = Unit {
                product: own.product,
                class: InstrumentClass::Index,
                asked: Some(parse_item("index:$TOY").unwrap()),
                from: Some(from),
                to: Some(to),
                limit: None,
                words: BTreeMap::new(),
                refresh: false,
            };
            let read = || {
                let answer = rt.block_on(remote.read(&cx, &ask)).unwrap();
                (answer["rows"].as_array().unwrap().iter())
                    .map(|row| (row["ts_utc"].as_i64().unwrap(), row["price"].clone()))
                    .collect::<Vec<_>>()
            };
            let rows = (read(), read());
            let asked: Vec<(i64, i64)> = std::fs::read_to_string(dir.path().join("asked"))
                .unwrap_or_default()
                .lines()
                .map(|line| {
                    let (f, t) = line.split_once(' ').unwrap();
                    (f.parse().unwrap(), t.parse().unwrap())
                })
                .collect();
            let held = lock(&shelf.0).first().map(|(_, span, _)| *span);
            (rows, asked, held)
        };

        let pushed = base + 800;
        let ((first, again), asked, _) = run(
            "host-walk",
            "piece_s = 300\nreach_s = 86400",
            Some(pushed),
            span,
        );
        assert_eq!(
            asked,
            [
                (base + 800, base + 1_000),
                (base + 500, base + 800),
                (base + 200, base + 500),
                (base, base + 200),
            ],
            "four pieces on the grid, newest first, each asked once"
        );
        let mut expected: Vec<_> = (asked.iter().rev())
            .flat_map(|(f, _)| [(*f, json!("1")), (f + 1, json!("1"))])
            .collect();
        expected[6] = (pushed, json!("9"));
        assert_eq!(first, expected, "the pushed second is live's alone");
        assert_eq!(again, expected, "as recorded");

        let ((rows, _), asked, held) = run(
            "host-walk-reach",
            "piece_s = 300\nreach_s = 600",
            None,
            (now - 1_500, now - 100),
        );
        assert!(!asked.is_empty());
        assert!(
            asked.iter().all(|(f, _)| *f >= now - 600),
            "nothing older than reach_s asked: {asked:?}"
        );
        assert!(
            held.is_some_and(|(start, _)| start >= now - 600),
            "{held:?}"
        );
        assert!(rows.iter().all(|(ts, _)| *ts >= now - 600));

        let (_, asked, _) = run("host-walk-whole", "", None, span);
        assert_eq!(asked, [span], "one call, as without the keys");
    }

    /// A piece whose `history` no source serves (Order flow's `prints` with no trades history, as under a replay)
    /// answers no row of its own: what live pushed there answers the read, where the read was refused whole.
    #[cfg(unix)]
    #[test]
    fn heavy_a_piece_whose_history_is_not_served_answers_what_live_pushed() {
        let id = "host-unserved";
        let dir = tempfile::tempdir().unwrap();
        let n = r#"$(printf %s "$call" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')"#;
        let script = format!(
            r#"printf '{{"hello":"taji-plugin/1","id":"{id}"}}\n'; IFS= read -r _; while IFS= read -r call; do printf '{{"id":%s,"refusal":{{"status":501,"error":"not_served","reason":"reads no index trades"}}}}\n' "{n}"; done"#
        );
        let (remote, own) = scripted(dir.path(), id, "piece_s = 300\nreach_s = 86400", script);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let shelf = Arc::new(Shelf::default());
        let door: std::sync::Weak<dyn taji_plugin::vendor::Host> =
            Arc::downgrade(&(shelf.clone() as Arc<dyn taji_plugin::vendor::Host>));
        let cx = Cx::hub(door, rt.handle().clone(), id);
        let pushed = now_s() - 30;
        Pushed::new(&own, id, &cx, remote.provider, &toy_ticks(own.product))
            .events(
                &json!([{ "ts_utc": pushed, "price": "9", "size": 9.0 }]),
                pushed * 1_000_000_000,
            )
            .unwrap();
        let ask = Unit {
            product: own.product,
            class: InstrumentClass::Index,
            asked: Some(parse_item("index:$TOY").unwrap()),
            from: Some(pushed - 5),
            to: Some(pushed + 5),
            limit: None,
            words: BTreeMap::new(),
            refresh: false,
        };
        let answer = rt.block_on(remote.read(&cx, &ask)).unwrap();
        let rows: Vec<_> = (answer["rows"].as_array().unwrap().iter())
            .map(|row| (row["ts_utc"].as_i64().unwrap(), row["price"].clone()))
            .collect();
        assert_eq!(rows, [(pushed, json!("9"))]);
    }

    /// A read at now answers a row that landed during its call, at or past its `to`.
    #[cfg(unix)]
    #[test]
    fn heavy_a_read_at_now_answers_a_row_landing_during_its_call() {
        let id = "host-at-now";
        let dir = tempfile::tempdir().unwrap();
        let at =
            |key: &str| format!(r#"$(printf %s "$call" | sed -n 's/.*"{key}":\([0-9]*\).*/\1/p')"#);
        let script = format!(
            r#"printf '{{"hello":"taji-plugin/1","id":"{id}"}}\n'; IFS= read -r _; while IFS= read -r call; do sleep 1; printf '{{"id":%s,"ok":{{"rows":[{{"ts_utc":%s,"price":"1","size":1.0}}]}}}}\n' "{n}" "{t}"; done"#,
            n = at("id"),
            t = at("to"),
        );
        let (remote, own) = scripted(dir.path(), id, "", script);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let shelf = Arc::new(Shelf::default());
        let door: std::sync::Weak<dyn taji_plugin::vendor::Host> =
            Arc::downgrade(&(shelf.clone() as Arc<dyn taji_plugin::vendor::Host>));
        let cx = Cx::hub(door, rt.handle().clone(), id);
        let read = |to: i64| {
            let ask = Unit {
                product: own.product,
                class: InstrumentClass::Index,
                asked: Some(parse_item("index:$TOY").unwrap()),
                from: Some(to - 60),
                to: Some(to),
                limit: None,
                words: BTreeMap::new(),
                refresh: false,
            };
            let answer = rt.block_on(remote.read(&cx, &ask)).unwrap();
            (answer["rows"].as_array().unwrap().iter())
                .map(|row| row["ts_utc"].as_i64().unwrap())
                .collect::<Vec<_>>()
        };
        let past = now_s() - 3_600;
        assert_eq!(read(past), [0i64; 0], "a past span ends at its `to`");
        let lagging = now_s() - 5;
        assert_eq!(read(lagging), [lagging]);
    }

    /// A pushed row is recorded as a new row, a `history` answer's as a
    /// restatement of any identical row held.
    #[cfg(unix)]
    #[test]
    fn heavy_a_push_is_recorded_as_new_rows_and_a_history_answer_as_a_restatement() {
        let id = "host-record-how";
        let dir = tempfile::tempdir().unwrap();
        let m = Manifest::parse(&format!(
            "id = \"{id}\"\nname = \"H\"\nversion = \"0.1.0\"\n\n[process]\nrun = [\"h\"]\n\n[[sources]]\nid = \"{id}\"\nreads = [{{ class = \"index\", product = \"{id}.p\", span = \"history\" }}]\n\n[[products]]\nname = \"p\"\ndescription = \"P.\"\nshape = \"values\"\nstore = true\ncolumns = [{{ name = \"ts_utc\", type = \"int\" }}, {{ name = \"price\", type = \"decimal\" }}, {{ name = \"size\", type = \"float\" }}]\n"
        ));
        let (facts, provider) = facts(&m, &m.sources[0]).unwrap();
        let rows = r#"[{"ts_utc":60,"price":"1","size":1.0}]"#;
        let spec = crate::Spec {
            id: id.into(),
            argv: vec![
                "/bin/sh".into(),
                "-c".into(),
                format!(
                    r#"printf '{{"hello":"taji-plugin/1","id":"{id}"}}\n'; IFS= read -r _; IFS= read -r call; n=$(printf %s "$call" | sed -n 's/.*"id":\([0-9]*\).*/\1/p'); printf '{{"id":%s,"ok":{{"rows":{rows}}}}}\n' "$n"; cat > /dev/null"#
                ),
            ],
            code: dir.path().to_path_buf(),
            home: dir.path().join("plugins").join(id),
            state: dir.path().to_path_buf(),
            call_timeout: std::time::Duration::from_secs(5),
            hosts: Vec::new(),
            installed: false,
            relay: None,
            read: Vec::new(),
            env: Vec::new(),
            python: None,
            bun: None,
            ceiling: None,
            resolve: crate::proxy::system,
        };
        let owns = Arc::new(Owns::new(&m));
        let own = owns
            .of(DataProduct::of_wire(&format!("{id}.p")).unwrap())
            .unwrap()
            .clone();
        let remote = Remote {
            process: Process::new(spec, &Ok(crate::Backend::Unsandboxed)),
            facts,
            provider,
            streams: None,
            sign_in: None,
            bars: None,
            owns,
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let shelf = Arc::new(Shelf::default());
        let door: std::sync::Weak<dyn taji_plugin::vendor::Host> =
            Arc::downgrade(&(shelf.clone() as Arc<dyn taji_plugin::vendor::Host>));
        let cx = Cx::hub(door, rt.handle().clone(), id);
        let pushed = Pushed::new(&own, id, &cx, provider, &toy_ticks(own.product));
        pushed
            .events(
                &json!([{ "ts_utc": 1000, "price": "1", "size": 1.0 }]),
                1000 * 1_000_000_000,
            )
            .unwrap();
        let ask = Unit {
            product: own.product,
            class: InstrumentClass::Index,
            asked: Some(parse_item("index:$TOY").unwrap()),
            from: Some(0),
            to: Some(180),
            limit: None,
            words: BTreeMap::new(),
            refresh: false,
        };
        rt.block_on(remote.read(&cx, &ask)).unwrap();
        assert_eq!(*lock(&shelf.1), ["extend", "write", "write"]);
    }

    /// A plugin holding `net.hosts` states when its `history` rows were knowable: a
    /// backfilled row at its own instant, one dated past the answer at its receipt, each
    /// `stated`; its pushed row stays at its receipt, and is the one served at its instant
    /// where the answer states a row there too. A plugin reaching no host, a backend,
    /// keeps today's stamp: the receipt, where it read no hub row.
    #[cfg(unix)]
    #[test]
    fn heavy_a_networked_sources_history_row_is_knowable_at_the_instant_it_states() {
        let now = now_s();
        let (last_year, last_month, tomorrow) =
            (now - 365 * 86_400, now - 30 * 86_400, now + 86_400);
        let (observed, received) = (now - 120, now - 60);
        for reaches in [true, false] {
            let id = if reaches {
                "host-stated"
            } else {
                "host-unstated"
            };
            let dir = tempfile::tempdir().unwrap();
            let mut m = Manifest::parse(&format!(
                "id = \"{id}\"\nname = \"S\"\nversion = \"0.1.0\"\n\n[process]\nrun = [\"s\"]\n\n[[sources]]\nid = \"{id}\"\nreads = [{{ class = \"index\", product = \"{id}.p\", span = \"history\" }}, {{ class = \"index\", product = \"{id}.p\", span = \"live\", delay_s = 0 }}]\n\n[[products]]\nname = \"p\"\ndescription = \"P.\"\nshape = \"values\"\nstore = true\ncolumns = [{{ name = \"ts_utc\", type = \"int\" }}, {{ name = \"v\", type = \"float\" }}]\n"
            ));
            if reaches {
                m.grants.net.hosts = vec!["api.example.com".into()];
            }
            let (facts, provider) = facts(&m, &m.sources[0]).unwrap();
            let rows = format!(
                r#"[{{"ts_utc":{last_year},"v":1.0}},{{"ts_utc":{observed},"v":2.0}},{{"ts_utc":{tomorrow},"v":3.0}}]"#
            );
            let spec = crate::Spec {
                id: id.into(),
                argv: vec![
                    "/bin/sh".into(),
                    "-c".into(),
                    format!(
                        r#"printf '{{"hello":"taji-plugin/1","id":"{id}"}}\n'; IFS= read -r _; IFS= read -r call; n=$(printf %s "$call" | sed -n 's/.*"id":\([0-9]*\).*/\1/p'); printf '{{"id":%s,"ok":{{"rows":{rows}}}}}\n' "$n"; cat > /dev/null"#
                    ),
                ],
                code: dir.path().to_path_buf(),
                home: dir.path().join("plugins").join(id),
                state: dir.path().to_path_buf(),
                call_timeout: std::time::Duration::from_secs(5),
                hosts: Vec::new(),
                installed: false,
                relay: None,
                read: Vec::new(),
                env: Vec::new(),
                python: None,
                bun: None,
                ceiling: None,
                resolve: crate::proxy::system,
            };
            let owns = Arc::new(Owns::new(&m));
            let own = owns
                .of(DataProduct::of_wire(&format!("{id}.p")).unwrap())
                .unwrap()
                .clone();
            let remote = Remote {
                process: Process::new(spec, &Ok(crate::Backend::Unsandboxed)),
                facts,
                provider,
                streams: None,
                sign_in: None,
                bars: None,
                owns,
            };
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let shelf = Arc::new(Shelf::default());
            let door: std::sync::Weak<dyn taji_plugin::vendor::Host> =
                Arc::downgrade(&(shelf.clone() as Arc<dyn taji_plugin::vendor::Host>));
            let cx = Cx::hub(door, rt.handle().clone(), id);
            let pushed = Pushed::new(&own, id, &cx, provider, &toy_ticks(own.product));
            pushed
                .events(
                    &json!([{ "ts_utc": observed, "v": 0.5 }]),
                    received * 1_000_000_000,
                )
                .unwrap();
            let read = |to: i64| {
                let ask = Unit {
                    product: own.product,
                    class: InstrumentClass::Index,
                    asked: Some(parse_item("index:$TOY").unwrap()),
                    from: Some(last_year - 60),
                    to: Some(to),
                    limit: None,
                    words: BTreeMap::new(),
                    refresh: false,
                };
                let answer = rt.block_on(remote.read(&cx, &ask)).unwrap();
                (answer["rows"].as_array().unwrap().iter())
                    .map(|row| {
                        let at = |c: &str| row[c].as_i64().unwrap();
                        (at("ts_utc"), at("knowable_utc"), row["stated"].clone())
                    })
                    .collect::<Vec<_>>()
            };
            let before = now_s();
            let stamps = read(tomorrow + 60);
            let receipt = before..=now_s();
            let [backfilled, at_push, ahead] = &stamps[..] else {
                panic!("three rows: {stamps:?}");
            };
            let pushed_row = (observed, received, false.into());
            assert_eq!(*at_push, pushed_row, "the pushed row, not the answer's");
            if reaches {
                assert_eq!(*backfilled, (last_year, last_year, true.into()));
                assert!(backfilled.1 <= last_month, "read by at= last month");
                assert_eq!(ahead.2, true);
                assert!(
                    receipt.contains(&ahead.1),
                    "capped at its receipt: {ahead:?}"
                );
            } else {
                for (_, knowable, stated) in [backfilled, ahead] {
                    assert!(receipt.contains(knowable), "at its receipt: {stamps:?}");
                    assert_eq!(*stated, false);
                }
            }
            assert_eq!(
                read(observed + 1),
                [backfilled.clone(), pushed_row],
                "the store alone serves the pushed row at its instant"
            );
            let [TickEvent::Batch(batch)] = &pushed
                .events(
                    &json!([{ "ts_utc": last_year, "v": 4.0 }]),
                    now * 1_000_000_000,
                )
                .unwrap()[..]
            else {
                panic!("one frame");
            };
            let column = |c: &str| batch.column_by_name(c).unwrap().clone();
            assert_eq!(
                column("knowable_utc").as_primitive::<Int64Type>().value(0),
                now,
                "a pushed row is not readable at any at= before its receipt"
            );
            assert!(!column("stated").as_boolean().value(0));
        }
    }

    /// A `[sign_in]` plugin's `history` row is stated too: at its instant, floored at
    /// the hub rows its call read and capped at the answer's receipt.
    #[test]
    fn a_stated_row_is_floored_at_its_inputs_and_capped_at_its_receipt() {
        let (mut m, decl) = levels("host-stated-floor");
        m.sign_in = Some(
            serde_json::from_value(json!({ "kind": "key", "hosts": ["api.example.com"] })).unwrap(),
        );
        let (own, _) = own_of(&m, &decl, "host-stated-floor.levels");
        let row = |ts: i64| json!({ "ts_utc": ts }).as_object().unwrap().clone();
        let inputs = Knowable {
            floor: Some(500),
            steps: Vec::new(),
        };
        assert_eq!(own.answered(&row(100), Some(&inputs), 1_000), 500);
        assert_eq!(own.answered(&row(700), Some(&inputs), 1_000), 700);
        assert_eq!(own.answered(&row(2_000), Some(&inputs), 1_000), 1_000);
        assert_eq!(own.answered(&row(100), None, 1_000), 100);
        m.sign_in = None;
        let backend = Owns::new(&m).of(own.product).unwrap().clone();
        assert_eq!(backend.answered(&row(100), None, 1_000), 1_000);
        assert_eq!(backend.answered(&row(2_000), Some(&inputs), 1_000), 2_000);
    }

    /// The store keeps each row's `stated`; a row stored before the column loads `false`.
    #[cfg(unix)]
    #[test]
    fn a_rows_stated_is_stored_and_an_absent_one_loads_false() {
        let id = "host-held-stated";
        let (m, row) = levels(id);
        let (own, provider) = own_of(&m, &row, &format!("{id}.levels"));
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let shelf = Arc::new(Shelf::default());
        let door: std::sync::Weak<dyn taji_plugin::vendor::Host> =
            Arc::downgrade(&(shelf.clone() as Arc<dyn taji_plugin::vendor::Host>));
        let cx = Cx::hub(door, rt.handle().clone(), id);
        let key = ProductKey::own(
            provider,
            own.product,
            InstrumentClass::Index,
            Some("$TOY".into()),
            &Words::default(),
        );
        let stated = json!({ "ts_utc": 60, "price": "1", "knowable_utc": 60, "recorded": false, "version": "0.1.0", "stated": true });
        record(&cx, &key, &[stated], (0, 120), true);
        let before = r#"{"ts_utc":90,"price":"2","knowable_utc":95,"version":"0.1.0"}"#;
        shelf.keep("write", &key, &[(90, before.into())], (0, 120));
        let loaded: Vec<(i64, Value)> = (recorded(&cx, &own, &key, (0, 120)).unwrap().iter())
            .map(|row| (row["ts_utc"].as_i64().unwrap(), row["stated"].clone()))
            .collect();
        assert_eq!(loaded, [(60, true.into()), (90, false.into())]);
    }

    /// A `history` answer of a shaped product keeps one row an instant, the
    /// first, as a live sub does; a `marks` answer keeps every row.
    #[cfg(unix)]
    #[test]
    fn heavy_a_history_answer_keeps_one_row_an_instant_but_on_marks() {
        let read = |id: &str, shape: &str| {
            let dir = tempfile::tempdir().unwrap();
            let m = Manifest::parse(&format!(
                "id = \"{id}\"\nname = \"H\"\nversion = \"0.1.0\"\n\n[process]\nrun = [\"h\"]\n\n[[sources]]\nid = \"{id}\"\nreads = [{{ class = \"index\", product = \"{id}.p\", span = \"history\" }}]\n\n[[products]]\nname = \"p\"\ndescription = \"P.\"\nshape = \"{shape}\"\ncolumns = [{{ name = \"ts_utc\", type = \"int\" }}, {{ name = \"price\", type = \"decimal\" }}, {{ name = \"size\", type = \"float\" }}]\n"
            ));
            let (facts, provider) = facts(&m, &m.sources[0]).unwrap();
            let rows = r#"[{"ts_utc":60,"price":"1","size":1.0},{"ts_utc":60,"price":"2","size":2.0},{"ts_utc":120,"price":"3","size":3.0}]"#;
            let spec = crate::Spec {
                id: id.into(),
                argv: vec![
                    "/bin/sh".into(),
                    "-c".into(),
                    format!(
                        r#"printf '{{"hello":"taji-plugin/1","id":"{id}"}}\n'; IFS= read -r _; IFS= read -r call; n=$(printf %s "$call" | sed -n 's/.*"id":\([0-9]*\).*/\1/p'); printf '{{"id":%s,"ok":{{"rows":{rows}}}}}\n' "$n"; cat > /dev/null"#
                    ),
                ],
                code: dir.path().to_path_buf(),
                home: dir.path().join("plugins").join(id),
                state: dir.path().to_path_buf(),
                call_timeout: std::time::Duration::from_secs(5),
                hosts: Vec::new(),
                installed: false,
                relay: None,
                read: Vec::new(),
                env: Vec::new(),
                python: None,
                bun: None,
                ceiling: None,
                resolve: crate::proxy::system,
            };
            let remote = Remote {
                process: Process::new(spec, &Ok(crate::Backend::Unsandboxed)),
                facts,
                provider,
                streams: None,
                sign_in: None,
                bars: None,
                owns: Arc::new(Owns::new(&m)),
            };
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let ask = Unit {
                product: DataProduct::of_wire(&format!("{id}.p")).unwrap(),
                class: InstrumentClass::Index,
                asked: Some(parse_item("index:$TOY").unwrap()),
                from: Some(0),
                to: Some(180),
                limit: None,
                words: BTreeMap::new(),
                refresh: false,
            };
            let shelf = Arc::new(Shelf::default());
            let door: std::sync::Weak<dyn taji_plugin::vendor::Host> =
                Arc::downgrade(&(shelf.clone() as Arc<dyn taji_plugin::vendor::Host>));
            let cx = Cx::hub(door, rt.handle().clone(), id);
            let answer = rt.block_on(remote.read(&cx, &ask)).unwrap();
            (answer["rows"].as_array().unwrap().iter())
                .map(|row| (row["ts_utc"].as_i64().unwrap(), row["price"].clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            read("host-history-values", "values"),
            [(60, "1".into()), (120, "3".into())]
        );
        assert_eq!(
            read("host-history-marks", "marks"),
            [(60, "1".into()), (60, "2".into()), (120, "3".into())]
        );
    }

    /// A row of one read, `[class, product, span]`.
    fn decl(id: &str, [class, product, span]: [&str; 3]) -> SourceDecl {
        SourceDecl {
            id: id.into(),
            reads: Some(vec![SourceRead {
                class: class.into(),
                product: product.into(),
                span: span.into(),
                capacity: None,
                delay_s: (span == "live").then_some(0),
                fills: Vec::new(),
                by_order: false,
            }]),
            permits: None,
            bars: None,
        }
    }

    #[test]
    fn a_rows_facts_are_its_reads_and_permits() {
        let served = SERVED[0].0;
        let (facts, provider) = facts(
            &bare(),
            &decl("host-toy", ["index", served.wire(), "history"]),
        )
        .unwrap();
        assert_eq!(provider.wire(), "host-toy");
        assert_eq!(facts.id, "host-toy");
        assert_eq!(
            facts.reads,
            [(InstrumentClass::Index, served, Span::History)]
        );
        assert_eq!(facts.permits, 2);
        assert_eq!(facts.fills, []);
    }

    /// The hub builds a book by order for a class in `Facts::by_order` alone.
    #[test]
    fn a_by_order_rows_class_is_in_its_facts_by_order() {
        let m = Manifest::parse(
            "id = \"host-orders\"\nname = \"O\"\nversion = \"0.1.0\"\n\n[process]\nrun = [\"o\"]\n\n[[sources]]\nid = \"host-orders\"\nreads = [\n  { class = [\"future\", \"crypto\"], product = \"depth\", span = \"live\", delay_s = 0, by_order = true },\n  { class = \"future\", product = \"depth\", span = \"now\" },\n  { class = \"equity\", product = \"depth\", span = \"live\", delay_s = 0 },\n]\n",
        );
        let (facts, _) = facts(&m, &m.sources[0]).unwrap();
        assert_eq!(
            facts.by_order,
            [InstrumentClass::Future, InstrumentClass::Crypto]
        );
    }

    #[test]
    fn order_events_are_typed_per_action() {
        let dec = |s: &str| s.parse::<Decimal>().unwrap();
        let event = |action, order_id, bid, price: &str, size: &str, last| OrderEvent {
            ts_event: 7,
            action,
            order_id,
            bid,
            price: dec(price),
            size: dec(size),
            last,
        };
        let events = json!([
            { "action": "clear", "ts_event": "7", "order_id": "9", "price": "1" },
            { "action": "add", "ts_event": "7", "order_id": "1", "side": "bid", "price": "100.25", "size": "3" },
            { "action": "modify", "ts_event": "7", "order_id": "18446744073709551615", "side": "ask", "price": "101", "size": "0" },
            { "action": "reduce", "ts_event": "7", "order_id": "1", "size": "1", "side": "ask", "price": "5" },
            { "action": "remove", "ts_event": "7", "order_id": "1", "size": "4" },
            { "action": "fill", "ts_event": "7", "order_id": "2", "size": "2" },
            { "action": "gap", "ts_event": "7" },
            { "action": "nothing", "ts_event": "7", "last": true },
        ]);
        assert_eq!(
            orders(&events, false),
            Ok(vec![
                event(OrderAction::Clear, 0, false, "0", "0", false),
                event(OrderAction::Add, 1, true, "100.25", "3", false),
                event(OrderAction::Modify, u64::MAX, false, "101", "0", false),
                event(OrderAction::Reduce, 1, false, "0", "1", false),
                event(OrderAction::Remove, 1, false, "0", "0", false),
                event(OrderAction::Fill, 2, false, "0", "2", false),
                event(OrderAction::Gap, 0, false, "0", "0", false),
                event(OrderAction::Nothing, 0, false, "0", "0", true),
            ])
        );
        assert_eq!(orders(&json!([]), false), Ok(Vec::new()));
    }

    #[test]
    fn an_order_event_off_its_schema_is_refused_in_words() {
        let one = |event: Value| orders(&json!([event]), true).unwrap_err();
        assert_eq!(
            orders(&json!({ "action": "clear" }), true).unwrap_err(),
            "events: not an array"
        );
        let refused = [
            (
                json!({ "action": "add", "ts_event": "1", "side": "bid", "price": "1", "size": "1" }),
                "missing field `order_id`",
            ),
            (
                json!({ "action": "modify", "ts_event": "1", "order_id": "1", "price": "1", "size": "1" }),
                "missing field `side`",
            ),
            (
                json!({ "action": "add", "ts_event": "1", "order_id": "1", "side": "bid", "size": "1" }),
                "missing field `price`",
            ),
            (
                json!({ "action": "fill", "ts_event": "1", "order_id": "1" }),
                "missing field `size`",
            ),
            (
                json!({ "action": "remove", "order_id": "1" }),
                "missing field `ts_event`",
            ),
            (
                json!({ "action": "remove", "ts_event": "1", "order_id": 1 }),
                "invalid type: integer `1`, expected a string",
            ),
            (
                json!({ "action": "remove", "ts_event": "1", "order_id": "-1" }),
                "no order id -1",
            ),
            (
                json!({ "action": "remove", "ts_event": "1", "order_id": "18446744073709551616" }),
                "no order id 18446744073709551616",
            ),
            (
                json!({ "action": "remove", "ts_event": "x", "order_id": "1" }),
                "no nanoseconds x",
            ),
            (
                json!({ "action": "add", "ts_event": "1", "order_id": "1", "side": "bid", "price": "0", "size": "1" }),
                "a price is never zero or negative: 0",
            ),
            (
                json!({ "action": "reduce", "ts_event": "1", "order_id": "1", "size": "-1" }),
                "a size is never negative: -1",
            ),
            (
                json!({ "action": "fill", "ts_event": "1", "order_id": "1", "size": "x" }),
                "no decimal string x",
            ),
            (
                json!({ "action": "add", "ts_event": "1", "order_id": "1", "side": null, "price": "1", "size": "1" }),
                "invalid type: null, expected string or map",
            ),
            (
                json!({ "action": "gap", "ts_event": "1", "last": null }),
                "invalid type: null, expected a boolean",
            ),
            (
                json!({ "action": "gap", "ts_event": "1", "venue": "x" }),
                "unknown field `venue`",
            ),
            (
                json!({ "action": "cancel", "ts_event": "1" }),
                "unknown variant `cancel`",
            ),
        ];
        for (event, why) in refused {
            let got = one(event.clone());
            assert!(
                got.starts_with(&format!("event 0: {why}")),
                "{event}: {got}"
            );
        }
        let later = json!([{ "action": "gap", "ts_event": "1" }, { "action": "gap" }]);
        assert_eq!(
            orders(&later, true).unwrap_err(),
            "event 1: missing field `ts_event`"
        );
    }

    #[test]
    fn a_runs_book_opens_with_clear() {
        let gap = json!([{ "action": "gap", "ts_event": "1" }]);
        assert_eq!(
            orders(&gap, false).unwrap_err(),
            "event 0: a book opens with clear, not gap"
        );
        assert!(orders(&gap, true).is_ok());
    }

    /// Readiness serves a need naming fields off `Facts.fills` alone, so a
    /// process source's must hold what its rows state.
    #[test]
    fn a_rows_fills_are_its_facts_per_class_and_product() {
        let m = Manifest::parse(
            "id = \"host-fills\"\nname = \"F\"\nversion = \"0.1.0\"\n\n[process]\nrun = [\"f\"]\n\n[[sources]]\nid = \"host-fills\"\nreads = [\n  { class = \"future\", product = \"trades\", span = \"live\", delay_s = 0, fills = [\"aggressor\", \"size\"] },\n  { class = \"future\", product = \"depth\", span = \"now\", fills = [\"count\"] },\n  { class = \"future\", product = \"depth\", span = \"live\", delay_s = 0, fills = [\"count\", \"peak\"] },\n  { class = \"index\", product = \"trades\", span = \"live\", delay_s = 0 },\n]\n",
        );
        let (facts, _) = facts(&m, &m.sources[0]).unwrap();
        let fills: Vec<_> = (facts.fills.iter())
            .map(|(c, p, held)| (c.wire(), p.wire(), held.to_vec()))
            .collect();
        assert_eq!(
            fills,
            [
                ("future", "trades", vec!["size", "aggressor"]),
                ("future", "depth", vec!["count", "peak"]),
            ]
        );
    }

    /// The least `permits` leaves the bulk lanes a permit: a bulk read is
    /// admitted, not held forever.
    #[test]
    fn a_process_sources_gate_admits_a_bulk_read() {
        use taji_plugin::vendor::brokerage::Lane;
        use taji_plugin::vendor::{Gate, within};
        let (facts, _) = facts(
            &bare(),
            &decl("host-bulk", ["index", SERVED[0].0.wire(), "history"]),
        )
        .unwrap();
        let gate = Gate::new(facts.permits);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let read = within(Lane::Bulk, gate.call(async { Ok::<_, VendorError>(()) }));
        let read = rt.block_on(async {
            tokio::time::timeout(std::time::Duration::from_secs(1), read).await
        });
        assert!(matches!(read, Ok(Ok(()))), "{read:?}");
    }

    /// An answer holding a row of another symbol than the one asked is refused whole.
    #[test]
    fn an_answer_off_the_asked_symbol_is_refused() {
        let ask = Unit {
            product: SERVED[0].0,
            class: InstrumentClass::Index,
            asked: Some(parse_item("index:$TOY").unwrap()),
            from: None,
            to: None,
            limit: None,
            words: BTreeMap::new(),
            refresh: false,
        };
        let row = |symbol: &str| json!({ "symbol": symbol, "ts_utc": 1, "close": "1.0", "knowable_utc": 1 });
        assert_eq!(answered(&ask, &json!({ "rows": [row("$TOY")] })), Ok(()));
        assert_eq!(
            answered(&ask, &json!({ "rows": [row("$TOY"), row("SPX")] })),
            Err("a row of SPX answers $TOY".into())
        );
    }

    #[test]
    fn a_row_off_taji_plugin_1_is_refused() {
        let served = SERVED[0].0.wire();
        for (row, why) in [
            (
                decl("host-x", ["index", "trades", "history"]),
                "source host-x: reads trades history: taji-plugin/1 reads trades at live".into(),
            ),
            (
                decl("Host_Bad", ["index", served, "history"]),
                "Host_Bad".into(),
            ),
            (
                decl("host-x", ["stock", served, "history"]),
                "source host-x: reads stock: not a class".into(),
            ),
            (
                decl("host-x", ["equity", served, "history"]),
                format!(
                    "source host-x: reads equity {served}: taji-plugin/1 serves {served} for index"
                ),
            ),
            (
                decl("host-x", ["index", "weekly", "history"]),
                "source host-x: reads weekly: not a product".into(),
            ),
            (
                decl("host-x", ["index", "earnings", "history"]),
                "taji-plugin/1 serves earnings for equity".into(),
            ),
            (
                decl("host-x", ["equity", "news", "history"]),
                "source host-x: news has no row schema in taji-plugin/1".into(),
            ),
            (
                decl("host-x", ["index", served, "live"]),
                format!(
                    "source host-x: reads {served} live: taji-plugin/1 reads {served} at history"
                ),
            ),
        ] {
            let err = facts(&bare(), &row).map(|_| ()).unwrap_err();
            assert!(err.contains(&why), "{why}: {err}");
        }
        assert_eq!(
            ProviderId::from_wire("host-x"),
            None,
            "a refused row interns no id"
        );
    }

    #[test]
    fn a_refused_row_interns_nothing() {
        let (m, mut row) = levels("host-intern");
        let mut bad = row.reads.as_ref().unwrap()[0].clone();
        bad.class = "stock".into();
        row.reads.as_mut().unwrap().push(bad);
        let err = facts(&m, &row).map(|_| ()).unwrap_err();
        assert_eq!(err, "source host-intern: reads stock: not a class");
        assert_eq!(DataProduct::of_wire("host-intern.levels"), None);
        assert_eq!(ProviderId::from_wire("host-intern"), None);
    }

    #[test]
    fn a_canonical_answer_types_as_its_products_rows() {
        let raw = json!({ "rows": [
            { "symbol": "$TOY", "ts_utc": 1_704_153_600, "open": "10.0", "high": "11.0",
              "low": "9.5", "close": "10.5", "knowable_utc": 1_704_254_400 },
            { "symbol": "$TOY", "ts_utc": 1_704_240_000, "open": null,
              "close": "10.75", "knowable_utc": 1_704_340_800 },
        ]});
        let Rows::IndexDaily(held) = rows(DataProduct::IndexDaily, &raw, 0) else {
            panic!("not IndexDaily");
        };
        assert_eq!(
            held[0],
            reference::index_daily::Row {
                symbol: "$TOY".into(),
                ts_utc: 1_704_153_600,
                open: Some(Decimal::new(100, 1)),
                high: Some(Decimal::new(110, 1)),
                low: Some(Decimal::new(95, 1)),
                close: Decimal::new(105, 1),
                knowable_utc: 1_704_254_400,
            }
        );
        assert_eq!(
            (held[1].open, held[1].high, held[1].close),
            (None, None, Decimal::new(1075, 2))
        );
        let extra = json!({ "rows": [{ "symbol": "$TOY", "ts_utc": 1, "close": "1.0",
            "knowable_utc": 1, "volume": 3 }]});
        let err = typed(DataProduct::IndexDaily, &extra, 0)
            .map(|_| ())
            .unwrap_err();
        assert!(err.contains("unknown field `volume`"), "{err}");
        let number = json!({ "rows": [{ "symbol": "$TOY", "ts_utc": 1, "close": 1.5,
            "knowable_utc": 1 }]});
        let err = typed(DataProduct::IndexDaily, &number, 0)
            .map(|_| ())
            .unwrap_err();
        assert!(err.contains("invalid type: floating point"), "{err}");
        assert!(matches!(
            rows(DataProduct::IndexDaily, &extra, 0),
            Rows::None
        ));
    }

    /// waveA:44 W4: an `index_daily` row knowable at or before the epoch
    /// would show in every past read; it is refused as an earnings row is.
    #[test]
    fn an_index_daily_row_not_knowable_after_the_epoch_is_refused() {
        for knowable in [0, -1] {
            let raw = json!({ "rows": [
                { "symbol": "$TOY", "ts_utc": 1, "close": "1.0", "knowable_utc": 2 },
                { "symbol": "$TOY", "ts_utc": 1, "close": "1.0", "knowable_utc": knowable },
            ]});
            let err = typed(DataProduct::IndexDaily, &raw, 0)
                .map(|_| ())
                .unwrap_err();
            assert_eq!(
                err,
                format!("row 1: knowable_utc {knowable} is not positive")
            );
        }
    }

    #[test]
    fn every_served_product_types_an_empty_answer_as_its_own() {
        for &(product, span, _) in SERVED {
            // Bars are read through the seat's bars client; a chain's answer is its body.
            if span != Span::History || matches!(product, DataProduct::Bars | DataProduct::Chains) {
                continue;
            }
            let typed = rows(product, &json!({ "rows": [] }), 0);
            match (product, typed) {
                (DataProduct::IndexDaily, Rows::IndexDaily(rows)) => assert!(rows.is_empty()),
                (DataProduct::Earnings, Rows::Earnings(rows)) => assert!(rows.is_empty()),
                _ => panic!("{} typed as another product's rows", product.wire()),
            }
        }
    }

    #[test]
    fn an_earnings_answer_types_as_the_sdks_rows() {
        let full = json!({ "symbol": "TOY", "ts_utc": 1_706_140_800, "report_date": "2024-01-25",
            "knowable_utc": 1_706_216_700, "timing": "amc", "fiscal_year": 2023,
            "fiscal_period": "Q4", "eps_estimate": "2.00", "eps_actual": "2.10",
            "revenue_estimate": "2150000000", "revenue_actual": 2_210_000_000_i64,
            "verified": true, "eps_surprise_pct": "5" });
        let Rows::Earnings(got) =
            typed(DataProduct::Earnings, &json!({ "rows": [full] }), 0).unwrap()
        else {
            panic!("not earnings rows");
        };
        let dec = |s: &str| Some(s.parse::<Decimal>().unwrap());
        assert_eq!(
            got,
            [reference::earnings::Row {
                symbol: "TOY".into(),
                item: String::new(),
                knowable_utc: 1_706_216_700,
                report_date: "2024-01-25".parse().ok(),
                timing: Some("amc".into()),
                fiscal_year: Some(2023),
                fiscal_period: Some("Q4".into()),
                eps_estimate: dec("2.00"),
                eps_actual: dec("2.10"),
                revenue_estimate: dec("2150000000"),
                revenue_actual: dec("2210000000"),
                verified: Some(true),
                eps_surprise_pct: dec("5"),
                ..Default::default()
            }]
        );

        let with = |key: &str, value: Value| {
            let mut row = full.clone();
            row[key] = value;
            row
        };
        let without = |key: &str| {
            let mut row = full.clone();
            row.as_object_mut().unwrap().remove(key);
            row
        };
        for (row, why) in [
            (
                with("revenue_actual_provider", json!("toy")),
                "revenue_actual_provider is the kernel's",
            ),
            (with("item", json!("equity:TOY")), "item is the kernel's"),
            (
                with("eps_actual", json!(1.5)),
                "eps_actual: a decimal is a string",
            ),
            (
                with("knowable_utc", json!(0)),
                "knowable_utc 0 is not positive",
            ),
            (without("ts_utc"), "no ts_utc"),
            (
                with("ts_utc", json!(1_706_140_801)),
                "ts_utc 1706140801 is not report_date's 00:00 UTC",
            ),
            (
                without("report_date"),
                "ts_utc 1706140800 is not report_date's 00:00 UTC",
            ),
            (with("volume", json!("1")), "unknown field `volume`"),
            (
                with("eps_estimate", json!("1.00000000001")),
                "eps_estimate does not fit the store",
            ),
            (
                with("revenue_actual", json!(format!("1{}", "0".repeat(28)))),
                "revenue_actual does not fit the store",
            ),
            (json!("TOY"), "not an object"),
        ] {
            let err = typed(DataProduct::Earnings, &json!({ "rows": [row] }), 0)
                .map(|_| ())
                .unwrap_err();
            assert!(
                err.starts_with("row 0: ") && err.contains(why),
                "{why}: {err}"
            );
        }

        let ask = Unit {
            product: DataProduct::Earnings,
            class: InstrumentClass::Equity,
            asked: Some(parse_item("equity:TOY").unwrap()),
            from: None,
            to: None,
            limit: None,
            words: BTreeMap::new(),
            refresh: false,
        };
        assert_eq!(answered(&ask, &json!({ "rows": [full.clone()] })), Ok(()));
        let other = with("symbol", json!("OTHER"));
        assert_eq!(
            answered(&ask, &json!({ "rows": [other] })),
            Err("a row of OTHER answers TOY".into())
        );
    }

    #[test]
    fn a_refusal_maps_to_the_hubs_words() {
        let provider = ProviderId::SYNTHETIC;
        let ask = Unit {
            product: SERVED[0].0,
            class: InstrumentClass::Index,
            asked: Some(parse_item("index:$NOPE").unwrap()),
            from: None,
            to: None,
            limit: None,
            words: BTreeMap::new(),
            refresh: false,
        };
        let r = |status, error: &str| Refusal::new(status, error, "the words");
        assert!(matches!(
            refused(provider, &ask, r(404, "not_listed")),
            VendorError::NotListed { symbol, .. } if symbol == "$NOPE"
        ));
        assert!(matches!(
            refused(provider, &ask, r(400, "bad_ask")),
            VendorError::Ask(why) if why == "the words"
        ));
        // The hub's walk passes over `NoSource` into its own 501 `not_served`.
        assert!(matches!(
            refused(provider, &ask, r(501, "not_served")),
            VendorError::NoSource(why) if why == "synthetic: the words"
        ));
        assert_eq!(
            refused(provider, &ask, r(504, "timeout")).to_string(),
            "synthetic: 504 timeout: the words"
        );
    }

    /// A `crypto` bars row of `timeframes`.
    fn bars_row(id: &str, timeframes: Option<&[&str]>) -> SourceDecl {
        SourceDecl {
            bars: timeframes.map(|tfs| taji_plugin::BarsDecl {
                timeframes: tfs.iter().map(|tf| (*tf).into()).collect(),
                adjustment: None,
                clip_s: None,
            }),
            ..decl(id, ["crypto", "bars", "history"])
        }
    }

    #[test]
    fn a_bars_read_takes_its_timeframes() {
        let intraday: Vec<Interval> = Interval::FROM_MINUTE
            .into_iter()
            .filter(|&i| i != Interval::Daily)
            .collect();
        for (id, timeframes, intervals) in [
            ("host-bars-1m", &["1m"][..], intraday),
            ("host-bars-d", &["D"][..], vec![Interval::Daily]),
            (
                "host-bars-both",
                &["1m", "D"][..],
                Interval::FROM_MINUTE.to_vec(),
            ),
            ("host-bars-1s", &["1s"][..], vec![Interval::OneSecond]),
            (
                "host-bars-all",
                &["1s", "1m", "D"][..],
                Interval::ALL.to_vec(),
            ),
        ] {
            let (facts, _) = facts(&bare(), &bars_row(id, Some(timeframes))).unwrap();
            assert_eq!(
                facts.reads,
                [(InstrumentClass::Crypto, DataProduct::Bars, Span::History)]
            );
            let cap = facts.bars_cap.expect("a bars read has its table");
            assert_eq!(cap.intervals, intervals, "{timeframes:?}");
            assert_eq!(cap.classes, [InstrumentClass::Crypto]);
            assert_eq!(cap.adjustments, [Adjustment::Raw], "one basis");
            assert_eq!(cap.clip_s(InstrumentClass::Crypto), 0, "unclipped");
        }
        for (clip_s, held) in [(Some(660), 660), (Some(0), 0)] {
            let mut row = bars_row("host-bars-clip", Some(&["1m"]));
            row.bars.as_mut().unwrap().clip_s = clip_s;
            let (facts, _) = facts(&bare(), &row).unwrap();
            let cap = facts.bars_cap.expect("a bars read has its table");
            assert_eq!(cap.clip_s(InstrumentClass::Crypto), held, "{clip_s:?}");
        }
        assert_eq!(
            facts(&bare(), &bars_row("host-bars-none", None)).map(|_| ()),
            Err("source host-bars-none: reads bars: add bars = { timeframes = [...] }".into())
        );
        assert_eq!(
            facts(&bare(), &bars_row("host-bars-2s", Some(&["2s"]))).map(|_| ()),
            Err("source host-bars-2s: bars timeframe 2s: 1s, 1m or D".into())
        );
        assert_eq!(
            facts(
                &bare(),
                &decl("host-bars-live-none", ["crypto", "bars", "live"])
            )
            .map(|_| ()),
            Err("source host-bars-live-none: reads bars: add bars = { timeframes = [...] }".into())
        );
        for (product, spans) in [("trades", "live"), ("quotes", "live and now")] {
            assert_eq!(
                facts(
                    &bare(),
                    &decl("host-bars-live", ["crypto", product, "history"])
                )
                .map(|_| ()),
                Err(format!(
                    "source host-bars-live: reads {product} history: taji-plugin/1 reads {product} at {spans}"
                ))
            );
        }
    }

    #[test]
    fn a_bar_off_its_grid_or_out_of_order_is_refused() {
        let at = 1_704_153_600; // 2024-01-02 00:00 UTC, on the minute
        let row = |ts_utc: i64| json!({ "ts_utc": ts_utc, "open": "100.00", "high": "101.00", "low": "99.00", "close": "100.50" });
        let refused = |rows: Value| bars(Timeframe::OneMinute, &rows).map(|_| ()).unwrap_err();
        let held = bars(Timeframe::OneMinute, &json!([row(at), row(at + 60)])).unwrap();
        assert_eq!(held.len(), 2);
        assert!(held.iter().all(|&(_, closed)| closed), "closed unless said");
        assert_eq!(
            refused(json!([row(at), row(at + 61)])),
            format!("row 1: ts_utc {} is off the 1m grid", at + 61)
        );
        for rows in [json!([row(at + 60), row(at)]), json!([row(at), row(at)])] {
            assert_eq!(refused(rows), "row 1: not after the row before it");
        }
        let mut inverted = row(at);
        inverted["high"] = "98.00".into();
        assert_eq!(
            refused(json!([row(at), inverted])),
            "row 1: its high, low, open and close hold no bar"
        );
        let mut number = row(at);
        number["open"] = json!(100.0);
        assert_eq!(
            refused(json!([number])),
            "row 0: invalid type: floating point `100.0`, expected a string"
        );
    }

    #[test]
    fn a_live_reads_facts_hold_its_capacity() {
        let mut row = decl("host-live", ["index", "quotes", "live"]);
        let mut trades = row.reads.as_ref().unwrap()[0].clone();
        row.reads.as_mut().unwrap()[0].capacity = Some(50);
        trades.product = "trades".into();
        row.reads.as_mut().unwrap().push(trades);
        let (facts, _) = facts(&bare(), &row).unwrap();
        assert_eq!(
            facts.reads,
            [
                (InstrumentClass::Index, DataProduct::Quotes, Span::Live),
                (InstrumentClass::Index, DataProduct::Trades, Span::Live),
            ]
        );
        assert_eq!(facts.capacity, [(DataProduct::Quotes, 50)]);
    }

    #[test]
    fn a_declared_delay_is_the_sources_access() {
        let mut row = decl("host-delay", ["equity", "trades", "live"]);
        let mut quotes = row.reads.as_ref().unwrap()[0].clone();
        row.reads.as_mut().unwrap()[0].delay_s = Some(900);
        quotes.product = "quotes".into();
        row.reads.as_mut().unwrap().push(quotes);
        let (facts, _) = facts(&bare(), &row).unwrap();
        assert_eq!(
            facts.live_access,
            [
                (
                    InstrumentClass::Equity,
                    DataProduct::Trades,
                    Access::Delayed { late_s: 900 }
                ),
                (
                    InstrumentClass::Equity,
                    DataProduct::Quotes,
                    Access::Realtime
                ),
            ]
        );
    }

    /// The hub holds a capacity per product, so two rows of one product hold one.
    #[test]
    fn a_product_read_at_two_capacities_is_refused() {
        let read = |class: &str, capacity| SourceRead {
            class: class.into(),
            product: "quotes".into(),
            span: "live".into(),
            capacity,
            delay_s: Some(0),
            fills: Vec::new(),
            by_order: false,
        };
        for (equity, said) in [(Some(10), "10"), (None, "none")] {
            let row = SourceDecl {
                id: "host-cap".into(),
                reads: Some(vec![read("index", Some(50)), read("equity", equity)]),
                permits: None,
                bars: None,
            };
            assert_eq!(
                facts(&bare(), &row).map(|_| ()),
                Err(format!(
                    "source host-cap: reads quotes at capacity 50 for index and {said} for equity: a product has one capacity"
                ))
            );
        }
        assert_eq!(ProviderId::from_wire("host-cap"), None);
    }

    /// A replay of a recording dates its chain: the snapshot is as of the
    /// instant the answer states, not the moment the host read it.
    #[test]
    fn a_chain_answer_is_as_of_the_instant_it_states() {
        let provider = ProviderId::register("host-chain").unwrap();
        let ask = Unit {
            product: DataProduct::Chains,
            class: InstrumentClass::Option,
            asked: Some(parse_item("index:$SPX").unwrap()),
            from: None,
            to: None,
            limit: None,
            words: Words::new(),
            refresh: false,
        };
        let window = read::chain_window(&ask, 1_796_050_800).unwrap();
        let row = json!({ "contract": "SPXW261205C06000000", "bid": "1.00", "ask": "1.10" });
        let stamp = |answer: &Value| {
            let body = chain(answer, &ask, provider, &window).unwrap();
            serde_json::from_value::<jiff::Timestamp>(body["ts"].clone())
                .unwrap()
                .as_second()
        };
        let stated = json!({ "rows": [row], "spot": "6000.00", "knowable_utc": 1_796_051_520 });
        assert_eq!(stamp(&stated), 1_796_051_520);
        let before = taji_plugin::clock::now().as_second();
        let unstated = json!({ "rows": [row], "spot": "6000.00" });
        assert!(
            stamp(&unstated) >= before,
            "unstated, the read's own moment"
        );
    }

    #[test]
    fn a_pushed_row_types_as_its_products_tick() {
        let provider = ProviderId::register("host-push").unwrap();
        let quote = json!([{ "bid_price": "20.51", "ask_price": "20.53", "bid_size": "100",
            "ts_event": "1704153600000000000", "session": "regular" }]);
        let typed = events(
            DataProduct::Quotes,
            InstrumentClass::Index,
            "$TOY",
            provider,
            &quote,
            7,
        );
        let [TickEvent::Quote(q)] = &typed.unwrap()[..] else {
            panic!("one quote");
        };
        assert_eq!(
            (
                q.symbol.as_str(),
                q.class,
                q.provider,
                q.ts_init,
                q.ts_event
            ),
            (
                "$TOY",
                InstrumentClass::Index,
                provider,
                7,
                Some(1_704_153_600_000_000_000)
            )
        );
        assert_eq!(
            (q.bid_price, q.ask_price, q.bid_size, q.ask_size),
            (
                Some(Decimal::new(2051, 2)),
                Some(Decimal::new(2053, 2)),
                Some(Decimal::new(100, 0)),
                None
            )
        );
        assert_eq!(q.session.as_deref(), Some("regular"));
        let trade = json!([{
            "price": "20.52", "size": "3", "conditions": ["@"],
            "aggressor": "buy", "off_exchange": false
        }]);
        let typed = events(
            DataProduct::Trades,
            InstrumentClass::Index,
            "$TOY",
            provider,
            &trade,
            8,
        );
        let [TickEvent::Trade(t)] = &typed.unwrap()[..] else {
            panic!("one trade");
        };
        assert_eq!(
            (
                t.symbol.as_str(),
                t.class,
                t.provider,
                t.ts_init,
                t.price,
                t.conditions.clone()
            ),
            (
                "$TOY",
                InstrumentClass::Index,
                provider,
                8,
                Decimal::new(2052, 2),
                vec!["@".to_string()]
            )
        );
        assert_eq!(
            (t.aggressor, t.off_exchange),
            (Some(Aggressor::Buy), Some(false))
        );
        for (product, rows, why) in [
            (
                DataProduct::Quotes,
                json!([{}, { "bid": "1" }]),
                "row 1: unknown field `bid`",
            ),
            (
                DataProduct::Quotes,
                json!([{ "bid_price": 20.5 }]),
                "row 0: invalid type: floating point `20.5`, expected a string",
            ),
            (
                DataProduct::Quotes,
                json!([{ "session": "night" }]),
                "row 0: unknown variant `night`",
            ),
            (
                DataProduct::Trades,
                json!([{ "price": "1", "aggressor": "both" }]),
                "row 0: unknown variant `both`",
            ),
            (
                DataProduct::Trades,
                json!([{ "size": "1" }]),
                "row 0: missing field `price`",
            ),
            (
                DataProduct::Quotes,
                json!([{ "bid_size": "-1" }]),
                "row 0: a size is never negative: -1",
            ),
            (
                DataProduct::Trades,
                json!([{ "price": "1", "size": "-3" }]),
                "row 0: a size is never negative: -3",
            ),
        ] {
            let err =
                events(product, InstrumentClass::Index, "$TOY", provider, &rows, 9).unwrap_err();
            assert!(err.starts_with(why), "{why}: {err}");
        }
        let long = format!("1x{}", "y".repeat(1000));
        let err = events(
            DataProduct::Quotes,
            InstrumentClass::Index,
            "$TOY",
            provider,
            &json!([{ "bid_price": long }]),
            9,
        )
        .unwrap_err();
        assert!(err.starts_with("row 0: no decimal string 1xyy"), "{err}");
        assert!(
            err.len() < 300,
            "the plugin's text is clipped: {} bytes",
            err.len()
        );
    }

    #[cfg(unix)]
    #[test]
    fn heavy_a_cut_off_process_is_down_with_its_reason() {
        let state = tempfile::tempdir().unwrap();
        let (facts, provider) = facts(
            &bare(),
            &decl("host-down", ["index", SERVED[0].0.wire(), "history"]),
        )
        .unwrap();
        let spec = crate::Spec {
            id: "host-down".into(),
            argv: vec![
                "/bin/sh".into(),
                "-c".into(),
                r#"printf '{"hello":"taji-plugin/1","id":"host-down"}\n'; IFS= read -r _; IFS= read -r _; exit 3"#
                    .into(),
            ],
            code: state.path().to_path_buf(),
            home: state.path().join("plugins").join("host-down"),
            state: state.path().to_path_buf(),
            call_timeout: std::time::Duration::from_secs(5),
            hosts: Vec::new(),
            installed: false,
            relay: None,
            read: Vec::new(),
            env: Vec::new(),
            python: None,
            bun: None,
            ceiling: None,
            resolve: crate::proxy::system,
        };
        let process = Process::new(spec, &Ok(crate::Backend::Unsandboxed));
        let remote = Remote {
            process: process.clone(),
            facts,
            provider,
            streams: None,
            sign_in: None,
            bars: None,
            owns: Arc::default(),
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            process.start().await.unwrap();
            assert!(process.up());
            assert_eq!(remote.down(), None);
            for (n, backoff) in [(1, 1), (2, 2), (3, 4), (4, 8), (5, 0)] {
                let r = process.call("read", json!({})).await.unwrap_err();
                assert_eq!(
                    (r.status, r.error.as_str(), r.reason.as_str()),
                    (502, "plugin_exited", "host-down exited (exit code 3)"),
                    "exit {n}"
                );
                if n < 5 {
                    tokio::time::pause();
                    tokio::time::advance(std::time::Duration::from_secs(backoff)).await;
                    tokio::time::resume();
                }
            }
            let off = process.status().unwrap_err();
            assert!(off.contains("5th exit"), "{off}");
            assert_eq!(
                remote.down(),
                Some(Downed {
                    state: DownState::Stopped,
                    reason: off
                })
            );
        });
    }

    /// A closed call stamps a row from the inputs at or before it, an answer with
    /// no mapped rows floors every row, and a call that consumed nothing has none.
    #[test]
    fn a_closed_call_stamps_each_row_from_the_inputs_at_or_before_it() {
        let owns = Owns::default();
        let idle = owns.open(None);
        assert!(idle.close().is_none());
        let (call, other) = (owns.open(None), owns.open(None));
        owns.consumed(&[], 50, Some(&[]));
        owns.consumed(&[], 60, Some(&[(1_000, 12), (2_000, 11), (3_000, 20)]));
        let known = call.close().unwrap();
        assert_eq!(known.steps, [(1_000, 12), (2_000, 12), (3_000, 20)]);
        assert_eq!(known.at(0, 999), 0, "before every input");
        assert_eq!(known.at(1, 1_999), 12);
        assert_eq!(known.at(2, 2_999), 12);
        assert_eq!(known.at(30, 3_999), 30, "its own instant, when later");
        owns.consumed(&[], 70, None);
        let floored = other.close().unwrap();
        assert_eq!(floored.at(0, 999), 70);
        assert_eq!(floored.at(1, 1_999), 70);
        assert!(owns.open(None).close().is_none());
    }
}
