//! The kernel's indicator instances. Every binding is one instance per
//! (definition and params, series, frozen pane, `origin`), built from its
//! `Def` with the bar's session fields filled, and shared by every binding on
//! that key. A registered column (`crate::series`) is one too, keyed by its
//! dataset version and name, whose step walks the column's released rows. A
//! built-in's `source` setting is a bar field or a plot of another item on its
//! pane; its key names that item's key, never its id, so identical
//! compositions share. `origin` starts computation at the first bar at or
//! after it. A `calc` above the chart's interval is the same recipe on that
//! series (fed by a pane or a holder; a plot source read as its newest row
//! closed by each bar's end), each row copied onto the first chart
//! bar it is the newest row closed by, other bars null; with
//! `calc_closes` off, every chart bar copies the newest row closed by its
//! end and the forming chart bar the forming row. Ends come from the
//! symbol's calendar.
//! `offset` shifts every plot as drawn and `style` is the binding's [`Look`]
//! (kinds, colours, widths, levels, visibility, precision); neither is part of
//! the key, so an edit resends the look and recomputes nothing. A painted
//! output or fill holds a palette slot per row (a built-in's by its `Paint`
//! rule, a custom's by its `next`'s `colors`), served as a `UInt8` column
//! beside the values; an instance's lines, labels, boxes, polylines, tables,
//! cards and bars panel are its `drawings`, one JSON string read after each step.
//! Each pipeline message on a series feeds every live instance on it once,
//! snapshot by snapshot in ascending depth so an upstream's row exists before
//! its reader reads it, with the bars of the loaded live pane on that series
//! whose first bar is earliest: a tick moves the forming row from committed
//! state, a close appends and commits, a close repeating the last with equal
//! values is a no-op, and any other bar event, or one that breaks the order
//! rules, recomputes from those bars, after any upstream that did. Every
//! instance counts its committed closes and recomputes (`generation`); a pass
//! recomputes, upstreams first, every reader whose upstream moved since it
//! last computed, so a reader on another series converges whatever order the
//! two series' messages arrived in. A frozen pane's instance is its own: never
//! fed, recomputed when the pane's bars differ from those it was built from.
//! Liveness is derived each pass from the active Desk's bindings and columns,
//! and the alert operands the kernel sets ([`Watched`]), whose plot source
//! names a binding on a chart of the alert's Desk, shown or not
//! ([`DeskBinding`]); an instance none
//! reads for [`GRACE`] is dropped, at once if its recompute carried over to a
//! later turn, and an upstream is read whenever its reader
//! is. A series an instance read this pass is on and no live pane carries is
//! fed by the store's own pipeline listener on it, opened and dropped by the
//! pass, its first load reaching back the sessions its instances'
//! `min_sessions` ask; the pipeline holds one history per key, so its bars
//! are any pane's on that key. A Desk's custom definition is an instance too, computed by the wasm
//! lane one batch per history and one call per event, over feeds the store
//! computes per bar: a source input as a built-in's source, an anchor input
//! off the session dates, and a `data` entry's newest closed bar off a bars
//! instance on its series (one more upstream), chosen by bar end as a `calc`
//! copy is, never a finer series. A binding whose settings or source refuse,
//! or a custom that faults, holds no rows and names why in `fault`. A
//! built-in anchored on an event and a custom's `data.events` entry read
//! their symbol's events off the pass ([`read_actions`]: dividends and splits
//! off `corporate_actions`, earnings off `earnings`, from the earliest bar
//! held, again each session): an anchor marks each on every bar of its
//! session date, an entry serves the newest dated by the bar's close, a
//! report only once out ([`Dated::knowable`]). Until they arrive the binding
//! waits ([`waiting`]), "reading corporate actions" or "reading earnings", and
//! its key carries their digest, so new events are a new instance. A custom's `data.product` entry reads a
//! `Keyed::Product` instance every reader of that product and words shares,
//! its rows read off the pass ([`read_product`], the wire's own read, paged)
//! and each served to the bar whose close reaches its knowable instant. Two
//! reads fill it, neither waiting for the other. The read back, from its
//! readers' first bar, moves how far back it has been read when it answers
//! ([`ProductRead::reach`]), and a reader has rows from the first bar at or
//! after that alone; until one answers it waits, "reading
//! taji-orderflow.delta back to 09:30 ET", and one refused is asked again a
//! wait later ([`reread`]), or, over [`PRODUCT_ROWS_MAX`] rows, never. The
//! read on asks from the newest row's `ts_utc` and replaces that second on
//! ([`ProductRows::read_on`]), prompted by a bar opening or a row on the
//! product's stream, which the instance holds while read ([`watch_product`]),
//! or [`REREAD`] after it refused, had a provider still reading behind, or
//! found no stream; a reader recomputes when a row changed. An alert's
//! product operand is a `Keyed::Pick` of one column over that same instance: each bar its newest row knowable by the bar's
//! close ([`ProductRows::as_of`]), carried across bars with no new row.
//! [`Sinks`] carries each binding's changed rows to
//! `/ws/market`'s `indicators` streams.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use arrow::array::{
    ArrayRef, Float64Array, RecordBatch, TimestampMicrosecondArray, UInt8Array, UInt32Array,
};
use arrow::datatypes::{DataType, Field, Schema, TimeUnit};

use serde_json::{Value, json};
use taji_brokerage::{DataProduct, EquitySession, Subject};
use taji_chart::{ChartEngine, PaneId};
use taji_chart_objects::DeskId;
use taji_chart_objects::ObjectId;
use taji_indicators::anchor::{self, Period};
use taji_indicators::defs::{self, Between, Candle, Daily, Dash, Def, Legend, Paint};
use taji_indicators::manifest::{
    Anchoring, Asof, Data, Feed, Manifest, ManifestPane, PRODUCT_WIDTH, Plot, bars_row, bars_width,
    event_fields, fold,
};
use taji_indicators::stream::{Bar, Step};
use taji_indicators_host::compute::{
    HistogramColorRule, HistogramStyle, LineStyle, MarkerShape, OutputRenderKind, Point, Series,
    Style,
};
use taji_indicators_host::customs::Version;
use taji_indicators_host::{
    Calendars, Found, IndicatorBinding, IndicatorHost, Session, SessionSpec, Sessions, nests,
    settings,
};
use taji_script::{FaultKind, InstanceId, Lane, NO_DRAWINGS, faulted_at};
use taji_types::{BarSnapshot, INTERVAL_WORDS, OHLCV, Timeframe, px};
use tokio::sync::mpsc::UnboundedSender;

use crate::data::{DataMessage, SubscriptionHandle, SubscriptionKey};

/// An instance no binding has read for this long is dropped.
pub const GRACE: Duration = Duration::from_secs(60);

/// A pipeline message's effect on the bars of its series.
pub enum Event {
    /// The held bars moved as a whole (a load, history).
    Reload,
    /// Live snapshots in order, each `(bar, closed)`.
    Bars(Vec<(OHLCV, bool)>),
}

impl Event {
    /// What `msg` does to its recipient's bars; `loaded` is whether that pane
    /// held its load before it, which the engine keeps over a second load.
    #[must_use]
    pub fn of(msg: &DataMessage, loaded: bool) -> Option<Self> {
        match msg {
            DataMessage::BarUpdate { snapshots, .. } => Some(Self::Bars(
                snapshots.iter().map(|s| (s.bar, s.is_closed)).collect(),
            )),
            DataMessage::AtomicLoad { .. } => (!loaded).then_some(Self::Reload),
            DataMessage::DeepHistory { bars, .. }
            | DataMessage::HistoricalExtension { bars, .. } => {
                (!bars.is_empty()).then_some(Self::Reload)
            }
            _ => None,
        }
    }

    /// What `msg` does to the store through the panes holding its
    /// `request_id`, `loads` whether each held its load before it: nothing
    /// when none does, as no pane applied it (a dropped holder's or pane's
    /// late message).
    #[must_use]
    pub fn of_panes(msg: &DataMessage, loads: &[bool]) -> Option<Self> {
        if loads.is_empty() {
            return None;
        }
        Self::of(msg, loads.iter().all(|&loaded| loaded))
    }
}

/// `o` in floats, `span` seconds long, in session `s`.
#[must_use]
pub fn bar(o: &OHLCV, span: i64, s: &Session) -> Bar {
    Bar {
        time: o.time,
        open: px::to_f64(o.open),
        high: px::to_f64(o.high),
        low: px::to_f64(o.low),
        close: px::to_f64(o.close),
        volume: px::to_f64(o.volume),
        span,
        date: s.date,
        phase: s.phase,
        regular_open: s.regular_open,
        opens: s.opens,
        events: 0,
    }
}

fn bars_of(sessions: &mut Sessions, span: i64, bars: &[OHLCV]) -> Vec<Bar> {
    bars.iter()
        .map(|o| bar(o, span, &sessions.classify(o.time, span)))
        .collect()
}

/// When each of `bars` on `series` closes, from its symbol's calendar.
fn ends_of(sessions: &mut Sessions, series: &SubscriptionKey, bars: &[Bar]) -> Vec<i64> {
    bars.iter()
        .map(|b| sessions.bar_end(b.time, series.timeframe))
        .collect()
}

/// The engine whose first bar is earliest; one with no bars sorts last.
pub fn earliest<'a>(engines: impl IntoIterator<Item = &'a ChartEngine>) -> Option<&'a ChartEngine> {
    engines
        .into_iter()
        .min_by_key(|e| e.bars().first().map_or(i64::MAX, |o| o.time))
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Keyed {
    Indicator {
        /// The `Def`'s name.
        definition: &'static str,
        /// Canonical (`serde_json`'s maps are sorted): the def's params over
        /// its defaults, and `source` (a def that reads one) as its word or
        /// `"@<i>.<plot>"` for plot `<plot>` of `Key::sources[i]`; a refused
        /// binding's raw params.
        params: String,
        /// The digest of an event anchor's dates ([`digest`]), so new dates
        /// are a new instance; `None` for any other.
        events: Option<u64>,
    },
    /// `Key::sources[0]`, the same recipe on the `calc` series, copied onto
    /// this series by bar end; `closes` its `calc_closes`.
    Projected { closes: bool },
    Column {
        dataset_id: String,
        /// `<dataset>.<column>`.
        name: String,
    },
    Script {
        /// `None`: a plugin's script.
        desk: Option<DeskId>,
        /// A Desk custom's `name@N`, a plugin's script's bare `name`.
        definition: String,
        /// Its source's digest ([`code_of`]): a plugin re-seated with new code
        /// under the same name is a new instance.
        code: u64,
        /// The manifest's canonical params, a plot source as `"@<i>.<plot>"`
        /// of `Key::sources[i]`, else the binding's raw ones.
        params: String,
        /// The digest of the events its `data.events` entries read, as a
        /// built-in's `events`.
        events: Option<u64>,
    },
    /// Its series' bars, one output per OHLCV field: a script's `data` entry.
    Bars,
    /// The rows of `product` on its series' symbol under `words` (canonical:
    /// sorted, a plugin product's defaults filled): a script's `data.product`
    /// entry.
    Product { product: String, words: String },
    /// Column `column` of `Key::sources[0]`, a `Keyed::Product`, its newest
    /// row knowable by each bar's close: an alert's product operand.
    Pick { column: String },
    /// A binding whose definition resolves to nothing, by its definition.
    Held { definition: String },
    /// A plugin layer's binding, computed by nothing: `read` its product
    /// read's query, or why it draws nothing.
    Layer {
        definition: String,
        read: Result<String, String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub keyed: Keyed,
    pub series: SubscriptionKey,
    /// A frozen pane's own instance; `None` the pipeline's.
    pub frozen: Option<PaneId>,
    /// The instances it reads: its plot sources then a script's `data`
    /// series, or its projection's upstream.
    pub sources: Vec<Key>,
    /// UTC seconds: it computes from the first bar at or after it.
    pub origin: Option<i64>,
}

impl Key {
    /// 0 with no sources, else one past the deepest.
    fn depth(&self) -> usize {
        self.sources
            .iter()
            .map(|s| s.depth() + 1)
            .max()
            .unwrap_or(0)
    }

    /// Whether it reads `up`, itself or through a source.
    fn reads(&self, up: &Self) -> bool {
        self.sources.iter().any(|s| s == up || s.reads(up))
    }
}

/// How a binding draws, the fields the window reads beside its columns: its
/// definition's look under the binding's `style`.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// The `Def`'s short name, a column's dataset.
    pub name: String,
    /// The `Def`'s `name@version`, a plugin's script's bare `name`, empty for
    /// a column.
    pub definition: String,
    /// `overlay` or `subplot`.
    pub pane: &'static str,
    /// The legend's inputs after the name: text, and the param it prints.
    pub legend: Vec<(String, Option<String>)>,
    pub levels: Vec<Level>,
    pub fills: Vec<Fill>,
    /// In column order.
    pub outputs: Vec<Output>,
    /// Its key's `origin`.
    pub origin: Option<i64>,
    /// Its live row copies a forming `calc` row (`calc_closes` off), or its
    /// script read a `data` series' forming bar.
    pub repaints: bool,
    pub show: Show,
    /// Decimals its values print with; `None` the default.
    pub precision: Option<u8>,
    /// A plugin layer's product reads, JSON `[{product, query}]`; `None` on
    /// any other binding and on a faulted layer.
    pub reads: Option<String>,
    /// A plugin layer's declared shader path.
    pub shader: Option<String>,
    /// A Desk custom's binding: `origin: yours`.
    pub yours: bool,
}

/// A layer's product words as a query string's tail, each `&<word>=<value>`.
#[must_use]
pub fn layer_query(words: &std::collections::BTreeMap<String, Value>) -> String {
    (words.iter())
        .map(|(word, v)| match v.as_str() {
            Some(s) => format!("&{word}={s}"),
            None => format!("&{word}={v}"),
        })
        .collect()
}

/// Colours here and in [`Output`] and [`Fill`] are lowercase words: `accent`,
/// `up`, `down`, `""` (the window's palette slot), `#rrggbb` or `#rrggbbaa`.
#[derive(Clone, Debug, PartialEq)]
pub struct Level {
    /// The level's title; empty where the definition names none.
    pub title: String,
    pub value: f64,
    pub color: String,
    /// `solid`, `dashed` or `dotted`.
    pub line: &'static str,
    pub visible: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fill {
    pub between: Between,
    /// Its Style row.
    pub title: String,
    /// A painted fill's palette, else its one colour.
    pub colors: Vec<String>,
    /// Its rows carry a palette slot column, or with `computed` an RGBA one.
    pub painted: bool,
    pub computed: bool,
    pub alpha: f64,
    pub visible: bool,
}

/// The Style tab's switches, and whether the chart's interval shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Show {
    pub values: bool,
    pub inputs: bool,
    pub scale_labels: bool,
    pub lines: bool,
    pub boxes: bool,
    pub labels: bool,
    pub tables: bool,
    pub interval: bool,
}

impl Show {
    fn of(style: &settings::Style, chart: Timeframe) -> Self {
        let s = &style.show;
        Self {
            values: s.values.unwrap_or(true),
            inputs: s.inputs.unwrap_or(true),
            scale_labels: s.scale_labels.unwrap_or(true),
            lines: s.lines.unwrap_or(true),
            boxes: s.boxes.unwrap_or(true),
            labels: s.labels.unwrap_or(true),
            tables: s.tables.unwrap_or(true),
            interval: style.shown_on(chart),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    pub name: String,
    pub title: String,
    /// One of `settings::KINDS`, or a script's `marker`.
    pub kind: &'static str,
    /// A painted output's palette slot 0.
    pub color: String,
    /// The palette a painted output's slot column indexes; empty unpainted.
    pub colors: Vec<String>,
    /// Its definition paints it: its rows carry a palette slot column, or
    /// with `computed` an RGBA one.
    pub painted: bool,
    pub computed: bool,
    /// 1 to 4.
    pub width: u8,
    /// `solid`, `dashed` or `dotted`.
    pub line: &'static str,
    /// A line across the pane at the last value.
    pub price_line: bool,
    /// Bars its values draw after the bar they were computed on.
    pub offset: i32,
    /// Its line joins across nulls (a `calc` binding with `calc_closes` on).
    pub bridge: bool,
    /// A `char`'s character, or a `marker`'s shape, and where it draws:
    /// `above`, `below` or (a `char`) `value`.
    pub glyph: Option<(String, String)>,
    pub visible: bool,
    /// A plot's `unit`, which the window formats its values by.
    pub unit: Option<String>,
}

impl Output {
    /// `self` under its row of `style`, skipping a field the definition no
    /// longer takes: a bare custom follows its latest version, whose palettes
    /// may differ from those the style was checked against.
    fn styled(mut self, style: &settings::Style) -> Self {
        if let Some(given) = style.plots.get(&self.name) {
            if let Some(colors) = &given.colors
                && self.painted
                && colors.len() == self.colors.len()
            {
                self.colors.clone_from(colors);
            }
            if let Some(color) = &given.color {
                self.color.clone_from(color);
            }
            if let Some(width) = given.width {
                self.width = width;
            }
            if let Some(kind) = given.kind.as_deref()
                && settings::KINDS[..settings::STYLES].contains(&self.kind)
            {
                self.kind = settings::KINDS
                    .iter()
                    .find(|w| **w == kind)
                    .expect("split took the kind");
            }
            if let Some(line) = given.line.as_deref() {
                self.line = dash(line);
            }
            if let Some(price_line) = given.price_line {
                self.price_line = price_line;
            }
            if let Some(visible) = given.visible {
                self.visible = visible;
            }
        }
        if let Some(first) = self.colors.first() {
            self.color.clone_from(first);
        }
        self
    }
}

/// The served word of a checked line word.
fn dash(word: &str) -> &'static str {
    settings::LINES
        .iter()
        .find(|w| **w == word)
        .expect("split took the line")
}

/// `levels`, each `(value, colour, title, dash)`, under `style`'s level rows.
fn styled_levels<'a>(
    levels: impl Iterator<Item = (f64, &'a str, &'a str, Dash)>,
    style: &settings::Style,
) -> Vec<Level> {
    levels
        .enumerate()
        .map(|(k, (value, color, title, base))| {
            let given = style.levels.get(k).and_then(Option::as_ref);
            Level {
                title: title.to_string(),
                value: given.and_then(|l| l.value).unwrap_or(value),
                color: given
                    .and_then(|l| l.color.clone())
                    .unwrap_or_else(|| color.to_ascii_lowercase()),
                line: given
                    .and_then(|l| l.line.as_deref())
                    .map_or_else(|| base.word(), dash),
                visible: given.and_then(|l| l.visible).unwrap_or(true),
            }
        })
        .collect()
}

/// A chart pane as a pass reads it. A pane off the pipeline (not `live`) is
/// a frozen window: its bars are one load no message moves.
pub struct Pane<'a> {
    pub id: PaneId,
    pub series: SubscriptionKey,
    pub engine: &'a ChartEngine,
    pub live: bool,
}

/// A registered column drawn on a pane (`crate::series`): not a chart object,
/// listed beside the pane's bindings and read by an instance.
pub struct Column {
    pub pane: PaneId,
    pub id: ObjectId,
    /// Its dataset, the name it lists under.
    pub dataset: String,
    pub dataset_id: String,
    /// `tree::series_name`: the column's output.
    pub name: String,
    /// The column's own word, the legend's input after its dataset.
    pub column: String,
    pub released: Arc<[(i64, f64)]>,
}

/// Where a def's source value comes from each bar.
#[derive(Clone)]
enum Src {
    Field(defs::Source),
    /// Output `output` of `Key::sources[dep]` at the bar's time; `by_end`
    /// (a `calc` reader, on another series than its upstream's), its newest
    /// row closed by the bar's end, on a forming bar its forming row begun
    /// inside it.
    Up {
        dep: usize,
        output: usize,
        by_end: bool,
    },
}

/// One of a script's [`Feed`]s, as the store computes it each bar.
#[derive(Clone)]
enum Fed {
    Src(Src),
    Anchor(Period),
    /// A time anchor: one period from the first bar opening at or after this
    /// UTC millisecond ([`anchor::since`]).
    Since(Option<i64>),
    /// `Key::sources[dep]`, a `Keyed::Bars`, chosen by bar end (by bar
    /// open, `open`): its columns per [`bars_width`] at `depth`; `nests`
    /// whether the computing series' bars nest in its, `finer` whether its
    /// bars are the [`intrabars`] of the computing series' instead, each set
    /// by [`Resolved::on`].
    Bars {
        dep: usize,
        depth: u16,
        open: bool,
        nests: bool,
        finer: bool,
    },
    /// The symbol's `event`s as [`Store::evented`] read them: the newest
    /// dated on or before the bar's close, a report only once knowable by
    /// it, per [`event_fields`].
    Events {
        event: anchor::Event,
        dated: Arc<[Dated]>,
    },
    /// `Key::sources[dep]`, a `Keyed::Product` named `name` in the script,
    /// cut at the bar's close (its open, `open`), per [`PRODUCT_WIDTH`]; its
    /// served columns.
    Product {
        name: String,
        dep: usize,
        open: bool,
        columns: Arc<[(String, Served)]>,
    },
}

/// A built-in's [`defs::Read`] or an alert's product operand
/// ([`product_column`]): `Key::sources[dep]`, a `Keyed::Product`, cut at the
/// bar's close; `columns` the product's served columns, `pick` the read's
/// among them, each a number or a bool.
#[derive(Clone)]
pub(crate) struct Picked {
    dep: usize,
    /// What [`ProductRows::of`] reads the product's rows on.
    pub(crate) columns: Arc<[(String, Served)]>,
    pick: Arc<[usize]>,
}

impl Picked {
    /// A one-pick read's cell of `row`, one row as the pool holds it
    /// ([`ProductRows::as_of`]); NaN for none.
    pub(crate) fn one(&self, row: Option<&[f64]>) -> f64 {
        let mut out = Vec::with_capacity(1);
        self.cut(row.unwrap_or_default(), &mut out);
        out.first().copied().unwrap_or(f64::NAN)
    }

    /// `pool`'s rows, laid out per [`PRODUCT_WIDTH`], cut to `pick` onto `out`.
    fn cut(&self, mut pool: &[f64], out: &mut Vec<f64>) {
        let mut starts = Vec::with_capacity(self.columns.len());
        while !pool.is_empty() {
            starts.clear();
            let mut at = 0;
            for (_, served) in self.columns.iter() {
                starts.push(at);
                // A null list is its NaN length alone.
                at += match served {
                    Served::List => 1 + pool[at] as usize,
                    Served::Number | Served::Bool => 1,
                };
            }
            out.extend(self.pick.iter().map(|&c| pool[starts[c]]));
            pool = &pool[at..];
        }
    }
}

/// What an instance computes: a `Def` over its params (the settings split
/// off), its source and its product reads, a column's rows read by release
/// instant, a Desk's custom definition over its params as its manifest
/// resolved them and its feeds, a series' bars, or a copy of its upstream,
/// which computes the inner recipe on the `calc` series, with its
/// `calc_closes`.
#[derive(Clone)]
enum Recipe {
    Def(&'static Def, Value, Src, Arc<[Picked]>),
    Released(Arc<[(i64, f64)]>),
    Script {
        /// `None`: a plugin's script.
        desk: Option<DeskId>,
        version: Arc<Version>,
        params: Result<Value, String>,
        /// Empty once faulted.
        feeds: Vec<Fed>,
    },
    Bars,
    /// A product's rows as last read: computed by nothing, read by its readers' feeds.
    Product(Arc<ProductRows>),
    /// One column of its product's rows ([`Keyed::Pick`]), copied off its feed.
    Pick(Picked),
    Projected(Box<Recipe>, bool),
    /// No columns: a binding whose definition resolves to nothing (faulted),
    /// or a plugin layer's, which its window draws off a product read.
    Held,
}

impl Recipe {
    fn step(&self) -> Result<Box<dyn Step>, String> {
        match self {
            Self::Script { .. } => Err("a script runs on the wasm lane".into()),
            Self::Projected(..) => Err("a projection copies its upstream".into()),
            Self::Held => Err("a held binding computes nothing".into()),
            Self::Product(_) => Err("a product's rows are read".into()),
            Self::Pick(_) => Err("a pick copies its product's row".into()),
            Self::Bars => Ok(Box::new(Ohlcv([f64::NAN; 6]))),
            Self::Def(def, params, ..) => (def.make)(params),
            Self::Released(rows) => Ok(Box::new(Walk {
                rows: rows.clone(),
                working: Cursor::default(),
                committed: Cursor::default(),
                out: [f64::NAN],
            })),
        }
    }

    /// How many columns it computes: `Def.plots` and a manifest's outputs
    /// are one-to-one with the stream's outputs.
    fn outputs(&self) -> usize {
        match self {
            Self::Def(def, ..) => def.plots.len(),
            Self::Script { version, .. } => {
                version.manifest.iter().flat_map(Manifest::outputs).count()
            }
            Self::Released(_) | Self::Pick(_) => 1,
            Self::Bars => 6,
            Self::Projected(up, _) => up.outputs(),
            Self::Held | Self::Product(_) => 0,
        }
    }

    /// How many slot columns it computes: each painted output's, then each
    /// painted fill's.
    fn paints(&self) -> usize {
        match self {
            Self::Def(def, ..) => def.paints.len(),
            Self::Script { version, .. } => {
                version.manifest.as_ref().map_or(0, |m| m.slot_keys().len())
            }
            Self::Projected(up, _) => up.paints(),
            Self::Released(_) | Self::Bars | Self::Held | Self::Product(_) | Self::Pick(_) => 0,
        }
    }

    /// How many columns [`Store::feed`] gives a step of it, before any
    /// intrabars.
    fn width(&self) -> usize {
        match self {
            Self::Def(def, params, _, reads) => {
                1 + usize::from(def.reads_daily(params)) + PRODUCT_WIDTH * reads.len()
            }
            Self::Script { feeds, .. } => feeds
                .iter()
                .map(|fed| match fed {
                    Fed::Src(_) => 1,
                    Fed::Anchor(_) | Fed::Since(_) => 2,
                    Fed::Bars { depth, .. } => bars_width(*depth),
                    Fed::Events { event, .. } => event_fields(*event).len() + 2,
                    Fed::Product { .. } => PRODUCT_WIDTH,
                })
                .sum(),
            Self::Released(_) | Self::Bars | Self::Held | Self::Product(_) => 0,
            Self::Pick(_) => 1,
            Self::Projected(up, _) => up.outputs() + up.paints() + 1,
        }
    }

    /// How many values a def's [`Store::feed`] row holds past its width,
    /// `header` the width's: its daily bars', then each read's held rows'.
    fn pooled(&self, header: &[f64]) -> usize {
        let Self::Def(def, params, _, reads) = self else {
            return 0;
        };
        let daily = usize::from(def.reads_daily(params));
        let days = if daily == 1 {
            header[1] as usize * DAILY
        } else {
            0
        };
        let held = |k: usize| header[2 + daily + PRODUCT_WIDTH * k] as usize;
        days + (reads.iter().enumerate())
            .map(|(k, read)| held(k) * read.pick.len())
            .sum::<usize>()
    }

    /// The column of output `name`.
    fn plot(&self, name: &str) -> Option<usize> {
        match self {
            Self::Def(def, ..) => def.plots.iter().position(|p| p.name == name),
            Self::Script { version, .. } => {
                (version.manifest.iter().flat_map(Manifest::outputs)).position(|(n, _)| n == name)
            }
            Self::Released(_) | Self::Bars | Self::Held | Self::Product(_) => None,
            Self::Pick(read) => (read.columns[read.pick[0]].0 == name).then_some(0),
            Self::Projected(up, _) => up.plot(name),
        }
    }

    /// Why a native's `make` refuses it, known before it is made.
    fn refusal(&self) -> Option<String> {
        match self {
            Self::Def(..) => self.step().err(),
            Self::Projected(up, _) => up.refusal(),
            Self::Released(_)
            | Self::Script { .. }
            | Self::Bars
            | Self::Held
            | Self::Product(_)
            | Self::Pick(_) => None,
        }
    }
}

/// The fault of a plot source that leads back to its reader, and of any
/// reader of such a one.
const CYCLE: &str = "source: cycle";

/// The fault of a plugin layer on a pane drawn off time.
const UNTIMED: &str = "a plugin layer draws on time charts only";

/// Why a binding computes nothing, served as `fault`: `kind` a custom's
/// script's (`threw`, `budget`, `memory`, `compile`), `waiting` a read still
/// out ([`waiting`]), absent on a refusal;
/// `at` the bar it faulted on, UTC seconds; `line` and `column` in its
/// source. Displayed as one line for a log, an alert and a reader.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Fault {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<&'static str>,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column: Option<u32>,
}

impl From<String> for Fault {
    fn from(message: String) -> Self {
        Self {
            kind: waiting(&message).then_some("waiting"),
            message,
            at: None,
            line: None,
            column: None,
        }
    }
}

impl From<taji_script::Fault> for Fault {
    fn from(f: taji_script::Fault) -> Self {
        Self {
            kind: Some(match f.kind {
                FaultKind::Threw => "threw",
                FaultKind::Budget => "budget",
                FaultKind::Memory => "memory",
            }),
            message: f.message,
            at: f.at,
            line: f.line,
            column: f.column,
        }
    }
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let at = self.at.and_then(|t| jiff::Timestamp::from_second(t).ok());
        match (self.kind, at) {
            (None | Some("waiting"), _) => f.write_str(&self.message)?,
            (Some("compile"), _) => write!(f, "compile: {}", self.message)?,
            (Some("threw"), Some(t)) => write!(f, "threw at {t}: {}", self.message)?,
            (Some("threw"), None) => write!(f, "threw in setup: {}", self.message)?,
            (Some(_), Some(t)) => f.write_str(&faulted_at(&self.message, &format!("at {t}")))?,
            (Some(_), None) => f.write_str(&faulted_at(&self.message, "in setup"))?,
        }
        if let (Some(line), Some(column)) = (self.line, self.column) {
            write!(f, " (line {line}:{column})")?;
        }
        Ok(())
    }
}

/// Why a reader of the study `name` has nothing to read: the wait `fault` is,
/// the reader's too, else that its source faulted.
fn unsourced(name: &str, fault: &Fault) -> String {
    if fault.kind == Some("waiting") {
        return fault.message.clone();
    }
    format!("source: {name} faulted: {fault}")
}

/// A binding's params as a pane item or an alert slot keys them, before its
/// series.
struct Resolved {
    keyed: Keyed,
    sources: Vec<Key>,
    recipe: Recipe,
    /// What the legend prints for a built-in's source.
    word: String,
    /// What the legend prints for a custom's plot source inputs, by input.
    words: Vec<(String, String)>,
    /// A custom's `data.bars` entries: name, symbol and interval, each
    /// `None` the computing series'.
    data: Vec<(String, Option<Subject>, Option<Timeframe>)>,
    /// A custom's `data.product` entries: each `Keyed::Product` and its
    /// symbol, `None` the computing series'.
    products: Vec<(Keyed, Option<Subject>)>,
    /// Why it computes nothing: its settings or its source refused.
    fault: Option<Fault>,
    calc: Option<Timeframe>,
    /// `calc_closes`, read only with `calc`.
    closes: bool,
    /// Bars every plot draws late, outside the key as `style` is.
    offset: i32,
    origin: Option<i64>,
    style: settings::Style,
    /// Its `keyed` once faulted: over the raw params, so it shares no
    /// instance that computes.
    raw: Keyed,
}

impl Resolved {
    /// Its key on `series`, `frozen` a frozen pane's: a `calc` above the
    /// chart's interval projects this recipe on that interval, the chart's
    /// symbol, basis and session, a plot source read by bar end; one it
    /// cannot project faults. Each `data.bars` entry reads a `Keyed::Bars` on
    /// its series beside the computing one, with the chart's basis, the
    /// computing series' session and its reader's origin; one finer than the computing
    /// interval serves its intrabars where they nest in it by the calendar
    /// (one calendar), and faults where they do not.
    fn on(
        mut self,
        series: &SubscriptionKey,
        frozen: Option<PaneId>,
    ) -> (Key, Recipe, Option<Fault>) {
        let series_on = |tf: Timeframe, item: &Subject| {
            SubscriptionKey::new(item.clone(), tf)
                .adjustment(series.adjustment)
                .session(series.session)
        };
        let chart = series.timeframe;
        let calc = self.calc.filter(|tf| *tf != chart);
        if self.fault.is_some() {
            let plain = Key {
                keyed: self.keyed,
                series: series.clone(),
                frozen,
                sources: self.sources,
                origin: self.origin,
            };
            return (plain, self.recipe, self.fault);
        }
        // A frozen built-in reads no daily bars: Pivot Points fold their own;
        // Prior Day Levels, the vendor's daily bar alone, refuse.
        let prior = frozen.is_some()
            && matches!(&self.recipe, Recipe::Def(def, ..) if def.daily == Daily::Prior);
        if frozen.is_some() && matches!(self.recipe, Recipe::Def(..)) {
            self.data.clear();
        }
        let on = calc.unwrap_or(chart);
        let spec = SessionSpec::of_item(&series.symbol);
        // The computing series' session: a day or longer is regular hours on
        // any chart, so are its intrabars; a stock's alone has hours past it.
        let session = series_on(on, &series.symbol).session;
        let regular = series.symbol.class() != Some(taji_brokerage::InstrumentClass::Equity)
            || session == EquitySession::Regular;
        let finer = self.data.iter().find_map(|(name, symbol, interval)| {
            let tf = interval.filter(|tf| tf.seconds() < on.seconds())?;
            match symbol {
                Some(s) if SessionSpec::of_item(s).calendar != spec.calendar => Some(format!(
                    "data {name}: {s} trades on another calendar than {}",
                    series.symbol
                )),
                _ => (!nests(spec, tf, on, regular))
                    .then(|| format!("data {name}: {tf} does not nest in the {on} it computes on")),
            }
        });
        let refusal = if let Some(tf) = calc {
            if tf.seconds() < chart.seconds() {
                Some(format!("calc {tf} is below the chart's {chart}"))
            } else if frozen.is_some() {
                Some("calc needs a live chart".into())
            } else {
                finer
            }
        } else if prior {
            Some("daily bars need a live chart".into())
        } else if frozen.is_some() && !(self.data.is_empty() && self.products.is_empty()) {
            Some("data needs a live chart".into())
        } else {
            finer
        };
        if refusal.is_some() {
            let key = Key {
                keyed: self.raw,
                series: series.clone(),
                frozen,
                sources: Vec::new(),
                origin: None,
            };
            return (key, self.recipe, refusal.map(Fault::from));
        }
        let computing = calc.map_or_else(|| series.clone(), |tf| series_on(tf, &series.symbol));
        let mut sources = self.sources;
        sources.extend(self.data.iter().map(|(_, symbol, interval)| {
            Key {
                keyed: Keyed::Bars,
                series: series_on(
                    interval.unwrap_or(computing.timeframe),
                    symbol.as_ref().unwrap_or(&computing.symbol),
                )
                .session(session),
                frozen: None,
                sources: Vec::new(),
                origin: self.origin,
            }
        }));
        sources.extend(self.products.into_iter().map(|(keyed, symbol)| {
            Key {
                keyed,
                series: series_on(
                    computing.timeframe,
                    symbol.as_ref().unwrap_or(&computing.symbol),
                )
                .session(session),
                frozen: None,
                sources: Vec::new(),
                origin: None,
            }
        }));
        let mut recipe = self.recipe;
        match &mut recipe {
            Recipe::Def(_, _, Src::Up { by_end, .. }, _) => *by_end = calc.is_some(),
            Recipe::Script { feeds, .. } => {
                let spec = SessionSpec::of_item(&computing.symbol);
                let regular = computing.symbol.class()
                    != Some(taji_brokerage::InstrumentClass::Equity)
                    || computing.session == EquitySession::Regular;
                for fed in feeds {
                    match fed {
                        Fed::Src(Src::Up { by_end, .. }) => *by_end = calc.is_some(),
                        Fed::Bars {
                            dep,
                            nests: n,
                            finer,
                            ..
                        } => {
                            let up = &sources[*dep].series;
                            *n = up.symbol == computing.symbol
                                && nests(spec, computing.timeframe, up.timeframe, regular);
                            *finer = up.timeframe.seconds() < computing.timeframe.seconds();
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        let inner = Key {
            keyed: self.keyed,
            series: computing,
            frozen,
            sources,
            origin: self.origin,
        };
        if calc.is_none() {
            return (inner, recipe, None);
        }
        let key = Key {
            keyed: Keyed::Projected {
                closes: self.closes,
            },
            series: series.clone(),
            frozen: None,
            sources: vec![inner],
            origin: self.origin,
        };
        (key, Recipe::Projected(Box::new(recipe), self.closes), None)
    }

    /// What a binding resolves to when its settings or a source refuse it:
    /// `keyed` over the raw params, nothing fed.
    fn faulted(keyed: Keyed, recipe: Recipe, word: String, fault: Fault) -> Self {
        Self {
            raw: keyed.clone(),
            keyed,
            sources: Vec::new(),
            recipe,
            word,
            words: Vec::new(),
            data: Vec::new(),
            products: Vec::new(),
            fault: Some(fault),
            calc: None,
            closes: true,
            offset: 0,
            origin: None,
            style: settings::Style::default(),
        }
    }
}

/// `def` over `params`, its settings split off. `up` resolves a plot source
/// to the upstream's key, that plot's column, and its legend word.
fn built_in(
    def: &'static Def,
    params: &Value,
    up: impl FnOnce(&str, &str) -> Result<(Key, usize, String), String>,
) -> Resolved {
    let keyed = |params: &Value| Keyed::Indicator {
        definition: def.name,
        params: params.to_string(),
        events: None,
    };
    let refused = |raw: Keyed, fault: String| {
        Resolved::faulted(
            raw,
            Recipe::Def(def, params.clone(), Src::Field(def.source), Arc::default()),
            def.source.word().to_string(),
            fault.into(),
        )
    };
    let (rest, chosen) = match settings::split(Some(def), params) {
        Ok((rest, chosen)) => (settings::filled(def, rest), chosen),
        Err(e) => return refused(keyed(params), e),
    };
    let raw = keyed(&unstyled(params));
    let field = |f: defs::Source| {
        (
            Src::Field(f),
            Vec::new(),
            f.word().to_string(),
            json!(f.word()),
        )
    };
    let (src, sources, word, written) = match chosen.source {
        None => field(def.source),
        Some(settings::Src::Field(f)) => field(f),
        Some(settings::Src::Plot { binding, plot }) => match up(&binding, &plot) {
            Ok((key, output, word)) => (
                Src::Up {
                    dep: 0,
                    output,
                    by_end: false,
                },
                vec![key],
                word,
                json!(format!("@0.{plot}")),
            ),
            Err(e) => {
                return Resolved {
                    style: chosen.style.unwrap_or_default(),
                    ..refused(raw, e)
                };
            }
        },
    };
    let data = if def.reads_daily(&rest) {
        vec![("daily".into(), None, Some(Timeframe::Daily))]
    } else {
        Vec::new()
    };
    // The products follow the plot source and the daily bars in `Key::sources`.
    let (mut products, mut reads) = (Vec::new(), Vec::new());
    for read in (def.products)(&rest) {
        let words = read.words.as_object().cloned().unwrap_or_default();
        let picked =
            product_entry(read.product, read.product, &words).and_then(|(served, words)| {
                let pick = (read.columns.iter())
                    .map(|&c| {
                        served
                            .iter()
                            .position(|(n, s)| n == c && *s != Served::List)
                            .ok_or_else(|| format!("{}: no number column {c}", read.product))
                    })
                    .collect::<Result<_, _>>()?;
                Ok((served, words, pick))
            });
        let (served, words, pick) = match picked {
            Ok(picked) => picked,
            Err(e) => {
                return Resolved {
                    style: chosen.style.unwrap_or_default(),
                    ..refused(raw, e)
                };
            }
        };
        reads.push(Picked {
            dep: sources.len() + data.len() + products.len(),
            columns: served.into(),
            pick,
        });
        products.push((
            Keyed::Product {
                product: read.product.to_string(),
                words,
            },
            None,
        ));
    }
    let mut canonical = rest.clone();
    if let Value::Object(map) = &mut canonical
        && settings::reads_source(def)
    {
        map.insert("source".into(), written);
    }
    Resolved {
        keyed: Keyed::Indicator {
            definition: def.name,
            params: canonical.to_string(),
            events: None,
        },
        sources,
        data,
        products,
        recipe: Recipe::Def(def, rest, src, reads.into()),
        word,
        words: Vec::new(),
        fault: None,
        calc: chosen.calc,
        closes: chosen.calc_closes.unwrap_or(true),
        offset: chosen.offset.unwrap_or(0),
        origin: chosen.origin,
        style: chosen.style.unwrap_or_default(),
        raw,
    }
}

/// `params` without `style`, which is no part of a key once it parsed.
fn unstyled(params: &Value) -> Value {
    let mut params = params.clone();
    if let Value::Object(map) = &mut params {
        map.remove("style");
    }
    params
}

/// The open of the newest `sessions` sessions of `series` at `now`, UTC
/// seconds (UTC days with no calendar): a holder's first load reaches it, as
/// a pane's history floor fetches its bindings' `min_sessions`. `None` for
/// none, and on a daily or coarser series, which the floor skips too.
fn reach(series: &SubscriptionKey, sessions: u32, now: jiff::Timestamp) -> Option<i64> {
    if sessions == 0 || !series.timeframe.is_intraday() {
        return None;
    }
    crate::data::sessions_open(&series.symbol, sessions, now.as_second())
}

/// A daily bar's time, open, high, low, close, volume and session date: a
/// built-in that reads daily bars ([`Def::reads_daily`]) has one `data` entry
/// on the daily series, the bars it closed since the bar before fed beside
/// the source as these values each (`Step::daily`).
const DAILY: usize = 7;

/// [`taji_trading::quotes::day_before`] the session date `date`, both
/// `yyyymmdd`.
fn day_before(item: &Subject, date: f64) -> Option<f64> {
    let (y, m, d) = taji_indicators::primitives::civil::ymd(date)?;
    let day = jiff::civil::Date::new(
        i16::try_from(y).ok()?,
        i8::try_from(m).ok()?,
        i8::try_from(d).ok()?,
    )
    .ok()?;
    taji_trading::quotes::day_before(item, day).map(taji_indicators_host::yyyymmdd)
}

/// A Desk's custom definition over a binding's raw params, its settings
/// split off before its manifest reads the rest. Its feeds in
/// [`Manifest::feeds`](taji_indicators::manifest::Manifest::feeds) order: a
/// field word, a plot source `up` resolves as a built-in's, a period, and a
/// `data` entry's series, read in [`Resolved::on`].
fn custom(
    desk: Option<DeskId>,
    version: &Arc<Version>,
    raw: &Value,
    mut up: impl FnMut(&str, &str) -> Result<(Key, usize, String), String>,
) -> Resolved {
    let code = code_of(&version.source);
    let keyed = |params: &Value| Keyed::Script {
        desk,
        definition: version.named(desk),
        code,
        params: params.to_string(),
        events: None,
    };
    let (rest, chosen, mut fault) = match settings::split(None, raw) {
        Ok((rest, chosen)) => (rest, chosen, None),
        Err(e) => (
            raw.clone(),
            settings::Settings::default(),
            Some(Fault::from(e)),
        ),
    };
    let raw = &match fault {
        None => unstyled(raw),
        Some(_) => raw.clone(),
    };
    let Some(declared) = &version.manifest else {
        let recipe = Recipe::Script {
            desk,
            version: version.clone(),
            params: Ok(rest),
            feeds: Vec::new(),
        };
        return Resolved {
            style: chosen.style.unwrap_or_default(),
            ..Resolved::faulted(keyed(raw), recipe, String::new(), uncompiled(version))
        };
    };
    let params = declared.bindable(&rest);
    let (mut sources, mut feeds, mut words, mut data, mut products) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut canonical = params.clone();
    let manifest = match (fault.is_none(), &params) {
        (true, Ok(params)) => match bound(version, declared, params) {
            Ok(manifest) => manifest,
            Err(e) => {
                fault = Some(e);
                Cow::Borrowed(declared)
            }
        },
        _ => Cow::Borrowed(declared),
    };
    if let (None, Ok(params), Ok(canonical)) = (&fault, &params, &mut canonical) {
        for feed in manifest.feeds() {
            let fed = match feed {
                Feed::Source(n) => match &params[n] {
                    Value::String(w) => Fed::Src(Src::Field(
                        defs::Source::from_word(w).expect("the manifest took the word"),
                    )),
                    v => {
                        let plot = v["plot"].as_str().unwrap_or_default();
                        match up(v["binding"].as_str().unwrap_or_default(), plot) {
                            Ok((key, output, word)) => {
                                let dep = sources.len();
                                canonical[n] = json!(format!("@{dep}.{plot}"));
                                sources.push(key);
                                words.push((n.to_string(), word));
                                Fed::Src(Src::Up {
                                    dep,
                                    output,
                                    by_end: false,
                                })
                            }
                            Err(e) => {
                                fault = Some(e.into());
                                break;
                            }
                        }
                    }
                },
                Feed::Anchor(n) => match manifest.anchoring(n, params) {
                    Some(Anchoring::Period(period)) => Fed::Anchor(period),
                    Some(Anchoring::Since(at)) => Fed::Since(at),
                    None => unreachable!("the manifest took the word"),
                },
                Feed::Bars(n, depth) => {
                    let Some((
                        _,
                        Data::Bars {
                            interval,
                            symbol,
                            asof,
                            ..
                        },
                    )) = manifest.data.iter().find(|(d, _)| d == n)
                    else {
                        unreachable!("a feed names a declared data entry");
                    };
                    let interval = match interval.as_deref() {
                        None => None,
                        Some(w) => match Timeframe::from_word(w) {
                            Some(tf) => Some(tf),
                            None => {
                                fault = Some(
                                    format!("data {n}: interval {w}: {INTERVAL_WORDS}").into(),
                                );
                                break;
                            }
                        },
                    };
                    let symbol = match symbol.as_deref().map(taji_brokerage::parse_item) {
                        None => None,
                        Some(Ok(item)) => Some(item),
                        Some(Err(why)) => {
                            fault = Some(format!("data {n}: symbol {why}").into());
                            break;
                        }
                    };
                    data.push((n.to_string(), symbol, interval));
                    Fed::Bars {
                        dep: data.len() - 1,
                        depth,
                        open: *asof == Some(Asof::Open),
                        nests: false,
                        finer: false,
                    }
                }
                Feed::Events(_, event) => Fed::Events {
                    event,
                    dated: Arc::from([]),
                },
                Feed::Product(n) => {
                    let Some((
                        _,
                        Data::Product {
                            product,
                            words,
                            symbol,
                            asof,
                        },
                    )) = manifest.data.iter().find(|(d, _)| d == n)
                    else {
                        unreachable!("a feed names a declared data entry");
                    };
                    let checked = product_entry(n, product, words);
                    let symbol = match symbol.as_deref().map(taji_brokerage::parse_item) {
                        None => None,
                        Some(Ok(item)) => Some(item),
                        Some(Err(why)) => {
                            fault = Some(format!("data {n}: symbol {why}").into());
                            break;
                        }
                    };
                    let (served, words) = match checked {
                        Ok(checked) => checked,
                        Err(why) => {
                            fault = Some(why.into());
                            break;
                        }
                    };
                    products.push((
                        Keyed::Product {
                            product: product.clone(),
                            words,
                        },
                        symbol,
                    ));
                    Fed::Product {
                        name: n.to_string(),
                        dep: products.len() - 1,
                        open: *asof == Some(Asof::Open),
                        columns: served.into(),
                    }
                }
            };
            feeds.push(fed);
        }
        // The `data` series follow the plot sources in `Key::sources`, the
        // products follow them.
        for fed in &mut feeds {
            match fed {
                Fed::Bars { dep, .. } => *dep += sources.len(),
                Fed::Product { dep, .. } => *dep += sources.len() + data.len(),
                _ => {}
            }
        }
    }
    if let Some(fault) = fault {
        let recipe = Recipe::Script {
            desk,
            version: version.clone(),
            params,
            feeds: Vec::new(),
        };
        return Resolved {
            style: chosen.style.unwrap_or_default(),
            ..Resolved::faulted(keyed(raw), recipe, String::new(), fault)
        };
    }
    Resolved {
        keyed: canonical.as_ref().map_or_else(|_| keyed(raw), keyed),
        sources,
        recipe: Recipe::Script {
            desk,
            version: version.clone(),
            params,
            feeds,
        },
        word: String::new(),
        words,
        data,
        products,
        fault: None,
        calc: chosen.calc,
        closes: chosen.calc_closes.unwrap_or(true),
        offset: chosen.offset.unwrap_or(0),
        origin: chosen.origin,
        style: chosen.style.unwrap_or_default(),
        raw: keyed(raw),
    }
}

#[derive(Clone, Copy)]
struct Cursor {
    next: usize,
    held: f64,
}

impl Default for Cursor {
    fn default() -> Self {
        Self {
            next: 0,
            held: f64::NAN,
        }
    }
}

/// A column's step: the newest row released at or before the bar, `NaN` before
/// the first.
struct Walk {
    rows: Arc<[(i64, f64)]>,
    working: Cursor,
    committed: Cursor,
    out: [f64; 1],
}

impl Step for Walk {
    fn next(&mut self, bar: &Bar, _src: f64) {
        let c = &mut self.working;
        while let Some(&(at, value)) = self.rows.get(c.next)
            && at <= bar.time
        {
            c.held = value;
            c.next += 1;
        }
        self.out[0] = c.held;
    }
    fn commit(&mut self) {
        self.committed = self.working;
    }
    fn restore(&mut self) {
        self.working = self.committed;
    }
    fn outputs(&self) -> &[f64] {
        &self.out
    }
}

/// A `Keyed::Bars` step: the bar's open, high, low, close and volume, and
/// its session date, which places it in a coarser bar ([`intrabars`]).
struct Ohlcv([f64; 6]);

impl Step for Ohlcv {
    fn next(&mut self, bar: &Bar, _src: f64) {
        self.0 = [bar.open, bar.high, bar.low, bar.close, bar.volume, bar.date];
    }
    fn commit(&mut self) {}
    fn restore(&mut self) {}
    fn outputs(&self) -> &[f64] {
        &self.0
    }
}

/// `a` and `b` row for row, values by bits.
fn same_rows(a: &Arc<[(i64, f64)]>, b: &Arc<[(i64, f64)]>) -> bool {
    Arc::ptr_eq(a, b)
        || (a.len() == b.len()
            && a.iter()
                .zip(b.iter())
                .all(|(x, y)| x.0 == y.0 && x.1.to_bits() == y.1.to_bits()))
}

/// A binding's rows: `times[i]` and each column's `[i]`, `NaN` na.
pub struct Read<'a> {
    pub times: &'a [i64],
    pub columns: Vec<&'a [f64]>,
    /// Each painted output's palette slot per row, then each painted
    /// fill's, `NaN` none.
    pub paints: Vec<&'a [f64]>,
    pub look: &'a Look,
    /// Why a custom definition computes nothing.
    pub fault: Option<Fault>,
    /// The last row is a forming bar's.
    pub forming: bool,
    /// A script's or a built-in's drawings and tables now, the wire's `drawings` JSON; `None` none.
    pub drawings: Option<Arc<str>>,
    /// The providers its `data.product` reads were answered by, sorted.
    pub providers: Vec<String>,
}

impl Read<'_> {
    /// The rows at or after `from`, owned.
    #[must_use]
    pub fn slice(&self, binding: ObjectId, from: i64) -> Slice {
        let at = self.times.partition_point(|&t| t < from);
        Slice {
            binding,
            times: self.times[at..].to_vec(),
            columns: self.columns.iter().map(|c| c[at..].to_vec()).collect(),
            paints: self.paints.iter().map(|c| c[at..].to_vec()).collect(),
            look: self.look.clone(),
            fault: self.fault.clone(),
            drawings: self.drawings.clone(),
            providers: self.providers.clone(),
        }
    }

    /// The rows inside `from..=to`, either end open, as one Arrow IPC stream.
    #[must_use]
    pub fn ipc(&self, binding: ObjectId, from: Option<i64>, to: Option<i64>) -> Vec<u8> {
        let mut slice = self.slice(binding, from.unwrap_or(i64::MIN));
        let end = to.map_or(slice.times.len(), |to| {
            slice.times.partition_point(|&t| t <= to)
        });
        slice.times.truncate(end);
        for column in slice.columns.iter_mut().chain(&mut slice.paints) {
            column.truncate(end);
        }
        slice.ipc(0..end)
    }
}

/// A binding's rows from its first `start_dt` on, which replace every row a
/// client holds of it at or after that time.
#[derive(Clone, Debug, PartialEq)]
pub struct Slice {
    pub binding: ObjectId,
    pub times: Vec<i64>,
    pub columns: Vec<Vec<f64>>,
    /// As [`Read::paints`], row for row with `columns`.
    pub paints: Vec<Vec<f64>>,
    pub look: Look,
    pub fault: Option<Fault>,
    /// As [`Read::drawings`], the binding's whole set as of its last row.
    pub drawings: Option<Arc<str>>,
    /// As [`Read::providers`].
    pub providers: Vec<String>,
}

impl Slice {
    /// `later` over this: the rows before its first kept, then its rows.
    pub fn merge(&mut self, later: Slice) {
        let at = later
            .times
            .first()
            .map_or(0, |&from| self.times.partition_point(|&t| t < from));
        if at == 0
            || self.columns.len() != later.columns.len()
            || self.paints.len() != later.paints.len()
        {
            *self = later;
            return;
        }
        self.times.truncate(at);
        self.times.extend(later.times);
        for (column, rows) in self.columns.iter_mut().zip(later.columns) {
            column.truncate(at);
            column.extend(rows);
        }
        for (column, rows) in self.paints.iter_mut().zip(later.paints) {
            column.truncate(at);
            column.extend(rows);
        }
        self.look = later.look;
        self.fault = later.fault;
        self.drawings = later.drawings;
        self.providers = later.providers;
    }

    /// `rows` as one Arrow IPC stream, the `GET /get/indicators` row of
    /// `wire/mod.rs`'s header.
    #[must_use]
    pub fn ipc(&self, rows: std::ops::Range<usize>) -> Vec<u8> {
        let look = &self.look;
        let mut fields = vec![Field::new(
            "start_dt",
            DataType::Timestamp(TimeUnit::Microsecond, Some("UTC".into())),
            false,
        )];
        fields.extend(look.outputs.iter().map(|o| {
            let mut meta = HashMap::from([
                ("kind".to_string(), o.kind.to_string()),
                ("title".to_string(), o.title.clone()),
                ("color".to_string(), o.color.clone()),
                ("width".to_string(), o.width.to_string()),
                ("line".to_string(), o.line.to_string()),
                ("price_line".to_string(), o.price_line.to_string()),
            ]);
            if !o.colors.is_empty() {
                meta.insert("colors".to_string(), json!(o.colors).to_string());
            }
            if o.offset != 0 {
                meta.insert("offset".to_string(), o.offset.to_string());
            }
            if o.bridge {
                meta.insert("bridge".to_string(), "true".to_string());
            }
            if let Some((glyph, at)) = &o.glyph {
                let key = if o.kind == "marker" { "shape" } else { "char" };
                meta.insert(key.to_string(), glyph.clone());
                meta.insert("at".to_string(), at.clone());
            }
            if o.computed {
                meta.insert("computed".to_string(), "true".to_string());
            }
            if !o.visible {
                meta.insert("visible".to_string(), "false".to_string());
            }
            if let Some(unit) = &o.unit {
                meta.insert("unit".to_string(), unit.clone());
            }
            Field::new(&o.name, DataType::Float64, true).with_metadata(meta)
        }));
        // The colour columns: (name, palette length, the value column that
        // nulls it, computed), each painted output's then each painted fill's.
        let slots: Vec<(String, usize, Option<usize>, bool)> = look
            .outputs
            .iter()
            .enumerate()
            .filter(|(_, o)| o.painted)
            .map(|(i, o)| {
                let name = format!("{}:color", o.name);
                (name, o.colors.len(), Some(i), o.computed)
            })
            .chain(
                look.fills
                    .iter()
                    .enumerate()
                    .filter(|(_, f)| f.painted)
                    .map(|(k, f)| (format!("fill:{k}"), f.colors.len(), None, f.computed)),
            )
            .collect();
        fields.extend(slots.iter().map(|(name, _, of, computed)| {
            let of = of.map_or_else(|| name.clone(), |i| look.outputs[i].name.clone());
            let kind = match computed {
                true => DataType::UInt32,
                false => DataType::UInt8,
            };
            Field::new(name, kind, true).with_metadata(HashMap::from([("of".to_string(), of)]))
        }));
        let legend: Vec<Value> = look
            .legend
            .iter()
            .map(|(text, key)| match key {
                Some(key) => json!({"text": text, "key": key}),
                None => json!({"text": text}),
            })
            .collect();
        let levels: Vec<Value> = look
            .levels
            .iter()
            .map(|l| {
                let mut level = json!({"value": l.value, "color": l.color, "line": l.line});
                if !l.title.is_empty() {
                    level["title"] = json!(l.title);
                }
                if !l.visible {
                    level["visible"] = json!(false);
                }
                level
            })
            .collect();
        let fills: Vec<Value> = look
            .fills
            .iter()
            .map(|f| {
                let mut fill = json!({"between": f.between.wire(), "title": f.title, "colors": f.colors, "alpha": f.alpha});
                if f.computed {
                    fill["computed"] = json!(true);
                }
                if !f.visible {
                    fill["visible"] = json!(false);
                }
                fill
            })
            .collect();
        let show = look.show;
        let show = json!({
            "values": show.values,
            "inputs": show.inputs,
            "scale_labels": show.scale_labels,
            "lines": show.lines,
            "boxes": show.boxes,
            "labels": show.labels,
            "tables": show.tables,
            "interval": show.interval,
        });
        let mut meta: HashMap<String, String> = [
            ("name".to_string(), look.name.clone()),
            ("definition".to_string(), look.definition.clone()),
            ("pane".to_string(), look.pane.to_string()),
            ("legend".to_string(), Value::Array(legend).to_string()),
            ("levels".to_string(), Value::Array(levels).to_string()),
            ("fills".to_string(), Value::Array(fills).to_string()),
            ("show".to_string(), show.to_string()),
        ]
        .into();
        if let Some(precision) = look.precision {
            meta.insert("precision".to_string(), precision.to_string());
        }
        if let Some(reads) = &look.reads {
            meta.insert("reads".to_string(), reads.clone());
        }
        if let Some(shader) = &look.shader {
            meta.insert("shader".to_string(), shader.clone());
        }
        if let Some(fault) = &self.fault {
            meta.insert("fault".to_string(), json!(fault).to_string());
        }
        if let Some(drawings) = &self.drawings {
            meta.insert("drawings".to_string(), drawings.to_string());
        }
        if !self.providers.is_empty() {
            meta.insert("provider".to_string(), json!(self.providers).to_string());
        }
        if let Some(origin) = look.origin {
            meta.insert("origin".to_string(), origin.to_string());
        }
        if look.repaints {
            meta.insert("repaints".to_string(), "true".to_string());
        }
        if look.yours {
            meta.insert("yours".to_string(), "true".to_string());
        }
        if let Some((calc, _)) = look
            .legend
            .iter()
            .find(|(_, key)| key.as_deref() == Some("calc"))
        {
            meta.insert("calc".to_string(), calc.clone());
        }
        let schema = Arc::new(Schema::new(fields).with_metadata(meta));
        let start: ArrayRef = Arc::new(
            TimestampMicrosecondArray::from_iter_values(
                self.times[rows.clone()].iter().map(|t| t * 1_000_000),
            )
            .with_timezone("UTC"),
        );
        let columns = std::iter::once(start).chain(self.columns.iter().map(|column| {
            Arc::new(Float64Array::from_iter(
                column[rows.clone()]
                    .iter()
                    .map(|v| v.is_finite().then_some(*v)),
            )) as ArrayRef
        }));
        // A slot outside its palette, or where its plot has no value, is null;
        // a computed colour is 0, alpha 0, where `next` gave none.
        let slot_columns = slots
            .iter()
            .enumerate()
            .map(|(j, (_, palette, of, computed))| {
                let paint = self.paints.get(j);
                if *computed {
                    return Arc::new(UInt32Array::from_iter_values(rows.clone().map(|r| {
                        // NaN, none, casts to 0.
                        paint.and_then(|p| p.get(r)).map_or(0, |&rgba| rgba as u32)
                    }))) as ArrayRef;
                }
                let value = of.and_then(|i| self.columns.get(i));
                Arc::new(UInt8Array::from_iter(rows.clone().map(|r| {
                    let slot = *paint?.get(r)?;
                    if value.is_some_and(|v| !v.get(r).is_some_and(|v| v.is_finite())) {
                        return None;
                    }
                    (slot.fract() == 0.0 && (0.0..*palette as f64).contains(&slot))
                        .then_some(slot as u8)
                }))) as ArrayRef
            });
        let columns = columns.chain(slot_columns);
        let batch =
            RecordBatch::try_new(schema, columns.collect()).expect("the columns are the schema's");
        taji_brokerage::read::encode_ipc(&batch)
    }
}

/// What an `indicators` stream hears from the kernel.
#[derive(Debug)]
pub enum Pushed {
    /// A binding's rows from its first `start_dt`, over what the client holds.
    Rows(Slice),
    /// A binding resent whole: the client drops what it holds of it first,
    /// since a later first row would leave its older rows standing.
    Whole(Slice),
    /// The binding is gone from the chart.
    Dropped(ObjectId),
    /// The chart names no pane.
    NotListed(String),
}

struct Sink {
    chart: String,
    tx: UnboundedSender<Pushed>,
    /// The bindings last sent whole; `None` before the first.
    sent: Option<Vec<ObjectId>>,
}

/// The sockets' `indicators` streams, each on one chart, shared between the
/// kernel, which pushes into them once a turn, and the sockets.
#[derive(Default)]
pub struct Sinks(Mutex<Vec<Sink>>);

impl Sinks {
    /// `chart` (`desk/<id>/chart[/<pane>]`) into `tx` until `tx` closes: every
    /// binding whole at the next push.
    pub fn watch(&self, chart: String, tx: UnboundedSender<Pushed>) {
        self.lock().push(Sink {
            chart,
            tx,
            sent: None,
        });
    }

    /// One turn's changes out of `store`. `resolve` names a chart's pane:
    /// `None` no such chart, `Some(None)` one off the active Desk, which
    /// streams nothing. A new sink hears every binding; one whose pane's
    /// bindings or looks moved hears a `Dropped` for each gone and every
    /// binding `Whole`; else each changed binding's rows from its first changed
    /// one, `Whole` when that is its first row. The slices are built outside
    /// the lock the sockets' `watch` takes.
    pub fn push(&self, store: &mut Store, resolve: impl Fn(&str) -> Option<Option<PaneId>>) {
        let changed = store.drain_changed();
        let relisted = std::mem::take(&mut store.relisted);
        let sinks: Vec<_> = {
            let mut sinks = self.lock();
            sinks.retain(|sink| !sink.tx.is_closed());
            sinks
                .iter()
                .map(|sink| (sink.chart.clone(), sink.tx.clone(), sink.sent.clone()))
                .collect()
        };
        let mut gone = Vec::new();
        let mut sent_now = Vec::new();
        for (chart, tx, sent) in sinks {
            let Some(pane) = resolve(&chart) else {
                let _ = tx.send(Pushed::NotListed(chart));
                gone.push(tx);
                continue;
            };
            let Some(pane) = pane else {
                continue;
            };
            match sent {
                Some(sent) if !relisted.contains(&pane) => {
                    for (id, from) in &changed {
                        if sent.contains(id)
                            && let Some(read) = store.read(*id)
                        {
                            let slice = read.slice(*id, *from);
                            // From its first row (a reload, fewer rows): what
                            // the client holds before that row must go too.
                            let _ = tx.send(if slice.times.len() == read.times.len() {
                                Pushed::Whole(slice)
                            } else {
                                Pushed::Rows(slice)
                            });
                        }
                    }
                }
                sent => {
                    let ids = store.listed(pane);
                    for gone in sent.iter().flatten().filter(|id| !ids.contains(id)) {
                        let _ = tx.send(Pushed::Dropped(*gone));
                    }
                    for id in &ids {
                        if let Some(read) = store.read(*id) {
                            let slice = read.slice(*id, i64::MIN);
                            let _ = tx.send(match sent {
                                Some(_) => Pushed::Whole(slice),
                                None => Pushed::Rows(slice),
                            });
                        }
                    }
                    sent_now.push((tx, ids));
                }
            }
        }
        let mut sinks = self.lock();
        sinks.retain(|sink| !gone.iter().any(|tx| tx.same_channel(&sink.tx)));
        for (tx, ids) in sent_now {
            if let Some(sink) = sinks.iter_mut().find(|sink| sink.tx.same_channel(&tx)) {
                sink.sent = Some(ids);
            }
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Sink>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.lock().len()
    }
}

/// A native step, a script's instance on the lane, or a projection's copy of
/// its feed; `Inert` once faulted.
enum Compute {
    Native(Box<dyn Step>),
    Script(Running),
    Copy,
    Inert,
}

/// A script instance, dropped on the lane with it.
struct Running(InstanceId);

impl Drop for Running {
    fn drop(&mut self) {
        Lane::shared().drop_instance(self.0);
    }
}

/// `version` on `lane`, or the fault naming why not.
fn compiled(lane: &Lane, version: &Version) -> Result<taji_script::DefId, Fault> {
    lane.compile(&version.source).map(|c| c.def).map_err(|d| {
        let first = d.first();
        let placed = first.filter(|d| d.line > 0);
        Fault {
            kind: Some("compile"),
            message: first.map_or_else(String::new, |d| d.message.clone()),
            at: None,
            line: placed.map(|d| d.line),
            column: placed.map(|d| d.column),
        }
    })
}

/// The `compile` fault of `version`, held on no manifest: its `held`
/// sentence where it never compiles, else the compiler's.
pub(crate) fn uncompiled(version: &Version) -> Fault {
    if let Some(held) = &version.held {
        return Fault {
            kind: Some("compile"),
            message: held.clone(),
            at: None,
            line: None,
            column: None,
        };
    }
    // It failed at boot for a reason since gone (a full disk, the compiler's wall): its manifest is read at the next.
    compiled(Lane::shared(), version).err().unwrap_or(Fault {
        kind: Some("compile"),
        message: "did not compile when Taji started and does now: restart Taji to load it".into(),
        at: None,
        line: None,
        column: None,
    })
}

/// `version`'s `declared` manifest with its `data` under `params`: a
/// function-form `data` evaluated on the lane.
fn bound<'v>(
    version: &Version,
    declared: &'v Manifest,
    params: &Value,
) -> Result<Cow<'v, Manifest>, Fault> {
    if !declared.computed {
        return Ok(Cow::Borrowed(declared));
    }
    Lane::shared()
        .bound(compiled(Lane::shared(), version)?, params)
        .map(Cow::Owned)
        .map_err(Fault::from)
}

/// `version` compiled and instanced over `params` on the shared lane, or
/// the fault naming why not.
fn start(
    version: &Version,
    desk: Option<DeskId>,
    params: &Result<Value, String>,
    feeds: &[Fed],
) -> Result<Running, Fault> {
    instanced(Lane::shared(), version, desk, params, feeds).map(Running)
}

/// `version` compiled and instanced over `params` on `lane`, its
/// `data.product` entries handed their columns, or the fault naming why not.
fn instanced(
    lane: &Lane,
    version: &Version,
    desk: Option<DeskId>,
    params: &Result<Value, String>,
    feeds: &[Fed],
) -> Result<InstanceId, Fault> {
    let params = params
        .as_ref()
        .map_err(|e| Fault::from(format!("params: {e} ({})", version.named(desk))))?;
    let id = lane.instance(compiled(lane, version)?, params)?;
    let entries: Vec<_> = (feeds.iter())
        .filter_map(|fed| match fed {
            Fed::Product { name, columns, .. } => Some((name.clone(), &columns[..])),
            _ => None,
        })
        .collect();
    let columns = lane_columns(&entries);
    if !columns.is_null()
        && let Err(fault) = lane.columns(id, &columns)
    {
        lane.drop_instance(id);
        return Err(fault.into());
    }
    Ok(id)
}

/// Instance `id`'s batch on `lane` over `bars`, `info` its `ctx.syminfo`.
fn history(
    lane: &Lane,
    id: InstanceId,
    info: &Value,
    bars: &[Bar],
    feeds: &[Vec<f64>],
    tail_forming: bool,
) -> Result<taji_script::Batch, taji_script::Fault> {
    lane.syminfo(id, info)
        .and_then(|()| lane.history(id, bars, feeds, tail_forming))
}

/// `bars` on `series` with their session fields, and when each closes: what
/// [`series`] reads.
pub fn classified_on(series: &SubscriptionKey, bars: &[OHLCV]) -> (Vec<Bar>, Vec<i64>) {
    let mut calendars = Calendars::default();
    let sessions = calendars.of(&series.symbol, series.session);
    let bars = bars_of(sessions, series.timeframe.seconds(), bars);
    let ends = ends_of(sessions, series, &bars);
    (bars, ends)
}

/// Why [`series`] computes nothing for a definition that reads more than
/// its bars' own fields.
pub const NOT_YET: &str = "script inputs in a study: not yet";

/// `definition` over `params` on `series`' `bars`, every one closed and
/// closing at `ends`, with no pane and no store: each output's name and its
/// rows, a row per bar, as a chart binding over the same bars computes them,
/// a script's on `lane`. One reading a plot source, a `data` entry or
/// product, an event or time anchor or daily bars, or with a `calc` or an
/// `origin`, is [`NOT_YET`]; one that refuses or faults says why.
#[allow(clippy::too_many_arguments)]
pub fn series(
    host: &IndicatorHost,
    desk: Option<DeskId>,
    definition: &str,
    params: &Value,
    series: &SubscriptionKey,
    bars: &[Bar],
    ends: &[i64],
    lane: &Lane,
) -> Result<Vec<(String, Vec<f64>)>, String> {
    let refuse = |_: &str, _: &str| Err(NOT_YET.to_string());
    let resolved = match host.resolve(desk, definition) {
        Ok(Found::Def(def)) => built_in(def, params, refuse),
        // A function-form `data` is evaluated on the shared lane, and reads data.
        Ok(Found::Script(_, version)) if version.manifest.as_ref().is_some_and(|m| m.computed) => {
            return Err(NOT_YET.into());
        }
        Ok(Found::Script(desk, version)) => custom(desk, &version, params, refuse),
        Ok(Found::Layer(_)) => return Err(format!("{definition} is a layer: it has no plot")),
        Err(missing) => return Err(missing.why(definition)),
    };
    if let Some(fault) = resolved.fault {
        return Err(fault.to_string());
    }
    let feeds = fields(&resolved.recipe, bars)
        .filter(|_| {
            resolved.calc.is_none_or(|tf| tf == series.timeframe)
                && resolved.origin.is_none()
                && wants(&resolved.recipe).is_empty()
        })
        .ok_or(NOT_YET)?;
    let info = syminfo(series, bars.last().map(|b| b.close));
    match resolved.recipe {
        Recipe::Script {
            desk,
            version,
            params,
            feeds: fed,
        } => {
            let id = instanced(lane, &version, desk, &params, &fed).map_err(|f| f.to_string())?;
            let batch = history(lane, id, &info, bars, &feeds, false);
            lane.drop_instance(id);
            let values = batch.map_err(|f| Fault::from(f).to_string())?.values;
            let names =
                (version.manifest.iter().flat_map(Manifest::outputs)).map(|(n, _)| n.to_string());
            Ok(names.zip(values).collect())
        }
        recipe @ Recipe::Def(def, ..) => {
            let mut inst = Instance::new(recipe, None)?;
            inst.recompute(bars, false, &feeds, ends, &[], &info);
            if let Some(fault) = inst.fault {
                return Err(fault.to_string());
            }
            let names = def.plots.iter().map(|p| p.name.to_string());
            Ok(names.zip(inst.cols).collect())
        }
        _ => unreachable!("a definition resolves to a built-in or a script"),
    }
}

/// `recipe`'s feeds over `bars` where it reads its bars' own fields alone, a
/// column each ([`Store::feed`]'s, with no row built per bar); `None` where
/// it reads more.
fn fields(recipe: &Recipe, bars: &[Bar]) -> Option<Vec<Vec<f64>>> {
    let sources: Vec<defs::Source> = match recipe {
        Recipe::Def(def, params, Src::Field(source), reads)
            if !def.reads_daily(params) && reads.is_empty() =>
        {
            vec![*source]
        }
        Recipe::Script { feeds, .. } => feeds
            .iter()
            .map(|fed| match fed {
                Fed::Src(Src::Field(source)) => Some(*source),
                _ => None,
            })
            .collect::<Option<_>>()?,
        _ => return None,
    };
    Some(
        (sources.iter())
            .map(|source| bars.iter().map(|b| source.of(b)).collect())
            .collect(),
    )
}

/// `entries`' served columns as a lane takes them: `{name: [[column, kind], …]}`,
/// `Null` for none.
pub(crate) fn lane_columns(entries: &[(String, &[(String, Served)])]) -> Value {
    let columns: serde_json::Map<String, Value> = (entries.iter())
        .map(|(name, columns)| {
            let cols: Vec<Value> = (columns.iter())
                .map(|(c, cell)| json!([c, cell.word()]))
                .collect();
            (name.clone(), cols.into())
        })
        .collect();
    if columns.is_empty() {
        Value::Null
    } else {
        columns.into()
    }
}

/// `series`' `ctx.syminfo` off Taji's tables, null where they hold nothing
/// (an equity's stock or fund, a futures symbol's zone): the
/// `syminfo.*` names, `mintick` the ladder's rung at `close`.
fn syminfo(series: &SubscriptionKey, close: Option<f64>) -> Value {
    use rust_decimal::prelude::FromPrimitive;
    use taji_brokerage::InstrumentClass as C;
    let key = series.symbol.key();
    // A series has no spec, so every field off one is null.
    let spec = taji_trading::instrument::of_item(&series.symbol);
    let class = spec.as_ref().map(|spec| spec.class);
    let pair = matches!(class, Some(C::Crypto | C::Forex))
        .then(|| key.split_once('/'))
        .flatten();
    json!({
        "tickerid": series.symbol,
        "type": match class {
            Some(C::Index) => Some("index"),
            Some(C::Future) => Some("futures"),
            Some(C::Crypto) => Some("crypto"),
            Some(C::Forex) => Some("forex"),
            _ => None,
        },
        "currency": pair.map(|(_, quote)| quote),
        "mintick": close
            .and_then(rust_decimal::Decimal::from_f64)
            .and_then(|c| spec.as_ref()?.tick_at(c))
            .map(px::to_f64),
        "pointvalue": spec.as_ref().and_then(|spec| spec.facts.multiplier).map(px::to_f64),
        "timezone": match class {
            Some(C::Equity | C::Option | C::Index) => Some("America/New_York"),
            Some(C::Crypto) => Some("Etc/UTC"),
            _ => None,
        },
        "session": series.session.wire(),
    })
}

struct Instance {
    recipe: Recipe,
    compute: Compute,
    /// A built-in's [`painted`], one per slot column, found once rather than
    /// per bar.
    painted: Vec<&'static Paint>,
    /// Set once it faulted: the instance stays inert until its key changes
    /// or it is evicted, since a retried budget fault would block the
    /// kernel's turn on every reload.
    fault: Option<Fault>,
    /// The instances it reads.
    upstreams: Vec<Key>,
    /// 0 with no upstreams, else one past the deepest: an event moves a
    /// series' instances in ascending depth.
    depth: usize,
    /// The second its rows start at: [`Store::start`] at its last recompute.
    start: Option<i64>,
    /// Bumped by each committed close and recompute.
    generation: u64,
    /// Bumped by every row write ([`Self::changed`]) and a recompute's clear:
    /// with `born` and `generation`, what [`Store::series`] memoizes on.
    writes: u64,
    /// The first row each write touched, by `writes`: what [`Store::series`]
    /// rebuilds a memoized series' tail from. Never drained, unlike
    /// `changed_from`.
    written: Written,
    /// Bumped by each reload of its series ([`Event::Reload`]) that rewrote
    /// its rows: an alert reading it re-baselines rather than fire on re-read
    /// history. One that rewrote none made no cross, so a live move beside
    /// it (a product's new row) still fires.
    reloads: u64,
    /// This instance among every one the process built ([`BIRTHS`]): one
    /// rebuilt on a key, its rows another source's, re-baselines an alert too.
    born: u64,
    /// Each upstream's `generation` when it last computed.
    generations: Vec<u64>,
    times: Vec<i64>,
    /// When each row's bar closes.
    ends: Vec<i64>,
    cols: Vec<Vec<f64>>,
    /// Each painted output's palette slot, then each painted fill's, row
    /// for row with `cols`, `NaN` none.
    paints: Vec<Vec<f64>>,
    /// Its lines, labels and tables now, as [`Read::drawings`].
    drawings: Option<Arc<str>>,
    /// A script read a `data` series' forming bar since its last recompute.
    repaints: bool,
    last_closed: Option<i64>,
    /// The last closed bar's session date and feed row, which a script's
    /// or a copy's next feed reads.
    before: Option<(f64, Vec<f64>)>,
    /// The last closed bar's close, which a [`defs::Rule::Candle`] paint reads; NaN none.
    closed_close: f64,
    /// The last bar advanced, to know a repeated close or implicitly close a forming bar.
    last_bar: Option<Bar>,
    /// The last row is a forming bar's.
    dirty: bool,
    seen: Instant,
    changed_from: Option<i64>,
    /// The pane bars it was last recomputed from in a pass: a frozen pane
    /// rebound to another window keeps its key, not its bars.
    built: Shape,
    #[cfg(test)]
    recomputes: usize,
}

/// Bars' first time, last time and length.
type Shape = (Option<i64>, Option<i64>, usize);

/// The writes an instance made, each `(writes, from)`: its count after the
/// write and the first row it touched, kept only where no later write reached
/// further back, so the froms rise with the counts; past [`WRITTEN`] entries
/// the oldest go and `floor` says how far back it still answers.
#[derive(Debug, Default)]
struct Written {
    floor: u64,
    kept: Vec<(u64, i64)>,
}

/// The most writes a [`Written`] keeps: a forming tick replaces the last one,
/// so each closed bar adds one.
const WRITTEN: usize = 1_024;

impl Written {
    fn push(&mut self, writes: u64, from: i64) {
        while self.kept.last().is_some_and(|&(_, f)| f >= from) {
            self.kept.pop();
        }
        self.kept.push((writes, from));
        if self.kept.len() > WRITTEN {
            self.floor = self.kept.remove(0).0;
        }
    }

    /// The first row any write after the `then`th touched, `i64::MAX` none;
    /// `None` when that is no longer kept.
    fn since(&self, then: u64) -> Option<i64> {
        if then < self.floor {
            return None;
        }
        let at = self.kept.partition_point(|&(w, _)| w <= then);
        Some(self.kept.get(at).map_or(i64::MAX, |&(_, from)| from))
    }
}

fn shape(bars: &[OHLCV]) -> Shape {
    (
        bars.first().map(|o| o.time),
        bars.last().map(|o| o.time),
        bars.len(),
    )
}

/// The event order rules (0a) were broken: recompute.
struct OutOfOrder;

/// `a` and `b` field by field, floats by bits: `Bar`'s derived `==` is false
/// on a NaN `phase` or `regular_open`.
fn same(a: &Bar, b: &Bar) -> bool {
    let f = |x: f64, y: f64| x.to_bits() == y.to_bits();
    a.time == b.time
        && f(a.open, b.open)
        && f(a.high, b.high)
        && f(a.low, b.low)
        && f(a.close, b.close)
        && f(a.volume, b.volume)
        && a.span == b.span
        && f(a.date, b.date)
        && f(a.phase, b.phase)
        && f(a.regular_open, b.regular_open)
        && a.opens == b.opens
        && a.events == b.events
}

/// How many instances the process has built: each one's [`Instance::born`].
static BIRTHS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

impl Instance {
    /// `fault` set, or a script that cannot start, is a faulted instance;
    /// a native whose `make` refuses is an error.
    fn new(recipe: Recipe, fault: Option<Fault>) -> Result<Self, String> {
        let (outputs, paints) = (recipe.outputs(), recipe.paints());
        let (compute, fault) = match (&recipe, fault) {
            (_, Some(fault)) => (Compute::Inert, Some(fault)),
            (
                Recipe::Script {
                    desk,
                    version,
                    params,
                    feeds,
                },
                None,
            ) => match start(version, *desk, params, feeds) {
                Ok(running) => (Compute::Script(running), None),
                Err(fault) => (Compute::Inert, Some(fault)),
            },
            (Recipe::Projected(..) | Recipe::Pick(_), None) => (Compute::Copy, None),
            (Recipe::Product(_) | Recipe::Held, None) => (Compute::Inert, None),
            (_, None) => (Compute::Native(recipe.step()?), None),
        };
        let faulted = fault.is_some();
        let painted = match &recipe {
            Recipe::Def(def, ..) => painted(def).collect(),
            _ => Vec::new(),
        };
        let mut inst = Self {
            recipe,
            compute,
            painted,
            fault,
            upstreams: Vec::new(),
            depth: 0,
            start: None,
            generation: 0,
            writes: 0,
            written: Written::default(),
            reloads: 0,
            born: BIRTHS.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            generations: Vec::new(),
            times: Vec::new(),
            ends: Vec::new(),
            cols: vec![Vec::new(); outputs],
            paints: vec![Vec::new(); paints],
            drawings: None,
            repaints: false,
            last_closed: None,
            before: None,
            closed_close: f64::NAN,
            last_bar: None,
            dirty: false,
            seen: Instant::now(),
            changed_from: None,
            built: shape(&[]),
            #[cfg(test)]
            recomputes: 0,
        };
        if faulted {
            inst.changed(i64::MIN);
        }
        Ok(inst)
    }

    /// The script faulted: its rows go, and it computes nothing more.
    fn fail(&mut self, fault: Fault) {
        log::warn!("indicators: {fault}");
        self.fault = Some(fault);
        self.compute = Compute::Inert;
        self.times.clear();
        self.ends.clear();
        for col in self.cols.iter_mut().chain(&mut self.paints) {
            col.clear();
        }
        self.drawings = None;
        self.last_closed = None;
        self.before = None;
        self.closed_close = f64::NAN;
        self.last_bar = None;
        self.dirty = false;
        self.changed(i64::MIN);
    }

    /// `feed` is the step's [`Store::feed`] row (a native reads `feed[0]`, a
    /// copy and a script all of it), `end` when the bar closes, `gens` what it records of its
    /// upstreams' generations. A bar before its start adds no row, and so
    /// leaves nothing to catch up on.
    fn advance(
        &mut self,
        bar: &Bar,
        closed: bool,
        feed: &[f64],
        end: i64,
        gens: &[u64],
    ) -> Result<(), OutOfOrder> {
        if self.start.is_some_and(|start| bar.time < start) {
            gens.clone_into(&mut self.generations);
            return Ok(());
        }
        if closed
            && self.last_closed == Some(bar.time)
            && self.last_bar.as_ref().is_some_and(|last| same(last, bar))
        {
            return Ok(());
        }
        if !closed && self.last_closed == Some(bar.time) {
            return Ok(());
        }
        if self.last_closed.is_some_and(|t| bar.time <= t)
            || (self.dirty && self.times.last() != Some(&bar.time))
        {
            return Err(OutOfOrder);
        }
        if self.fault.is_some() || matches!(self.compute, Compute::Inert) {
            return Ok(());
        }
        gens.clone_into(&mut self.generations);
        // Plain loops below: this runs per bar of a recompute, and iterator
        // adapters cost several times as much unoptimized (a debug boot).
        if self.dirty {
            if let Compute::Native(step) = &mut self.compute {
                step.restore();
            }
        } else {
            self.times.push(bar.time);
            self.ends.push(end);
            for col in &mut self.cols {
                col.push(f64::NAN);
            }
            for col in &mut self.paints {
                col.push(f64::NAN);
            }
        }
        let row: Cow<'_, [f64]> = match &mut self.compute {
            Compute::Native(step) => {
                if let Recipe::Def(def, params, _, reads) = &self.recipe {
                    hand(step.as_mut(), def.reads_daily(params), reads, feed);
                }
                step.next(bar, feed.first().copied().unwrap_or(f64::NAN));
                Cow::Borrowed(step.outputs())
            }
            Compute::Copy => {
                let slots = feed.get(self.cols.len()..).unwrap_or_default();
                for (col, &v) in self.paints.iter_mut().zip(slots) {
                    *col.last_mut().expect("a row for this bar") = v;
                }
                Cow::Borrowed(feed)
            }
            Compute::Inert => return Ok(()),
            Compute::Script(running) => match Lane::shared().step(running.0, bar, feed, closed) {
                Ok(stepped) => {
                    for (col, v) in self.paints.iter_mut().zip(stepped.paints) {
                        *col.last_mut().expect("a row for this bar") = v;
                    }
                    if let Some(drawings) = stepped.drawings {
                        self.drawings = drawn(drawings);
                    }
                    self.repaints = stepped.repaints;
                    Cow::Owned(stepped.values)
                }
                Err(fault) => {
                    self.fail(fault.into());
                    return Ok(());
                }
            },
        };
        let i = self.times.len() - 1;
        for c in 0..self.cols.len().min(row.len()) {
            self.cols[c][i] = row[c];
        }
        if let (Compute::Native(_), Recipe::Def(_, params, ..)) = (&self.compute, &self.recipe) {
            let candle = Candle {
                open: bar.open,
                close: bar.close,
                prev_close: self.closed_close,
                src: feed.first().copied().unwrap_or(f64::NAN),
            };
            for p in 0..self.paints.len().min(self.painted.len()) {
                self.paints[p][i] = self.painted[p]
                    .slot(&self.cols, candle, params, i)
                    .map_or(f64::NAN, f64::from);
            }
        }
        if closed {
            self.closed_close = bar.close;
            if let Compute::Native(step) = &mut self.compute {
                step.commit();
            }
            self.last_closed = Some(bar.time);
            // A def's product reads count their rows from the bar before's.
            let reads = matches!(&self.recipe, Recipe::Def(.., reads) if !reads.is_empty());
            if reads || matches!(self.compute, Compute::Script(_) | Compute::Copy) {
                let (date, row) = self.before.get_or_insert_with(Default::default);
                *date = bar.date;
                row.clear();
                row.extend_from_slice(&feed[..self.recipe.width()]);
            }
            self.generation += 1;
        }
        self.last_bar = Some(*bar);
        self.dirty = !closed;
        self.changed(bar.time);
        Ok(())
    }

    /// Over `bars`, which start at or after its start, when unfaulted; a
    /// forming tail is a tick. `feeds` are [`Store::feeds`] over `bars`,
    /// `ends` when each bar closes, `gens` its upstreams' generations now. A
    /// script's is one batch on the lane, leaving the state the native loop
    /// would, over `info` as its `ctx.syminfo`.
    fn recompute(
        &mut self,
        bars: &[Bar],
        tail_forming: bool,
        feeds: &[Vec<f64>],
        ends: &[i64],
        gens: &[u64],
        info: &Value,
    ) {
        #[cfg(test)]
        {
            self.recomputes += 1;
        }
        let tail = tail_forming && !bars.is_empty();
        self.times.clear();
        self.ends.clear();
        self.times.reserve(bars.len());
        self.ends.reserve(bars.len());
        for col in self.cols.iter_mut().chain(&mut self.paints) {
            col.clear();
            col.reserve(bars.len());
        }
        self.drawings = None;
        self.last_closed = None;
        self.before = None;
        self.closed_close = f64::NAN;
        self.last_bar = None;
        self.dirty = false;
        // Its rows are gone even where nothing refills them (an inert one).
        self.wrote(i64::MIN);
        match &mut self.compute {
            Compute::Inert => return,
            Compute::Script(running) => {
                match history(Lane::shared(), running.0, info, bars, feeds, tail) {
                    Ok(batch) => {
                        self.times = bars.iter().map(|b| b.time).collect();
                        self.ends = ends.to_vec();
                        self.cols = batch.values;
                        self.paints = batch.paints;
                        self.drawings = drawn(batch.drawings);
                        self.repaints = batch.repaints;
                        let closed = bars.len() - usize::from(tail);
                        self.last_closed = closed.checked_sub(1).map(|i| bars[i].time);
                        let width = self.recipe.width();
                        self.before = closed
                            .checked_sub(1)
                            .map(|i| (bars[i].date, feeds[..width].iter().map(|c| c[i]).collect()));
                        self.last_bar = bars.last().copied();
                        self.dirty = tail;
                    }
                    Err(fault) => {
                        self.fail(fault.into());
                        return;
                    }
                }
            }
            Compute::Native(step) => {
                *step = self
                    .recipe
                    .step()
                    .expect("the recipe that made it remakes it");
                step.tick(info["mintick"].as_f64().unwrap_or(f64::NAN));
            }
            Compute::Copy => {}
        }
        if matches!(self.compute, Compute::Native(_) | Compute::Copy) {
            let width = self.recipe.width();
            let (mut row, mut pooled) = (Vec::with_capacity(width), 0);
            for (i, b) in bars.iter().enumerate() {
                let closed = !(tail && i + 1 == bars.len());
                row.clear();
                for column in &feeds[..width] {
                    row.push(column[i]);
                }
                let n = self.recipe.pooled(&row);
                if n > 0 {
                    row.extend_from_slice(&feeds[width][pooled..pooled + n]);
                    pooled += n;
                }
                // The engine holds bars sorted and unique; one that is not is skipped.
                let _ = self.advance(b, closed, &row, ends[i], gens);
            }
            self.draw();
        }
        gens.clone_into(&mut self.generations);
        self.generation += 1;
        self.changed_from = None;
        self.changed(bars.first().map_or(i64::MIN, |b| b.time));
    }

    /// Whether its rows are `times` and `cols`, bit for bit.
    fn rows_are(&self, times: &[i64], cols: &[Vec<f64>]) -> bool {
        self.times == times
            && self.cols.len() == cols.len()
            && (self.cols.iter().zip(cols)).all(|(a, b)| {
                a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
            })
    }

    fn changed(&mut self, from: i64) {
        self.wrote(from);
        self.changed_from = Some(self.changed_from.map_or(from, |t| t.min(from)));
    }

    /// A write of its rows from `from` on.
    fn wrote(&mut self, from: i64) {
        self.writes += 1;
        self.written.push(self.writes, from);
    }

    /// A native's drawings now: once per event, not per bar of a recompute.
    fn draw(&mut self) {
        if let Compute::Native(step) = &self.compute {
            self.drawings = step.drawings().map(Into::into);
        }
    }
}

/// A script's `drawings` JSON, `None` when it holds no line or table.
fn drawn(json: String) -> Option<Arc<str>> {
    (json != NO_DRAWINGS).then(|| json.into())
}

/// `drawings` served off a `calc` series placed on the chart's bars `times`:
/// an x the lane served off its series (its `off`) is on the chart bar at
/// its time, else its bars off the chart's first or last bar on that end's
/// spacing; `first` and `last` are the chart's.
fn placed(drawings: &Arc<str>, times: &[i64]) -> Arc<str> {
    let (Some(&first), Some(&last)) = (times.first(), times.last()) else {
        return drawings.clone();
    };
    if !drawings.contains(r#""off":"#) {
        return drawings.clone();
    }
    let Ok(mut d) = serde_json::from_str::<Value>(drawings) else {
        return drawings.clone();
    };
    let n = times.len();
    let spacing = |a: usize| (n > 1).then(|| (times[a + 1] - times[a]) as f64);
    let (head, end) = (spacing(0), spacing(n.saturating_sub(2)));
    let (first, last) = (first as f64, last as f64);
    let (mut before, mut past) = (false, false);
    for kind in ["lines", "labels", "boxes", "polylines"] {
        for rec in d[kind].as_array_mut().into_iter().flatten() {
            let Some(Value::Object(off)) = rec.get("off").cloned() else {
                continue;
            };
            let mut kept = serde_json::Map::new();
            for key in off.keys() {
                let x = match key.parse::<usize>() {
                    Ok(i) => rec["points"][i][0].as_f64(),
                    Err(_) => rec[key].as_f64(),
                };
                let bars = x.and_then(|x| match x {
                    x if x > last => end.map(|s| (x - last) / s),
                    x if x < first => head.map(|s| (x - first) / s),
                    _ => None,
                });
                if let Some(bars) = bars {
                    before |= bars < 0.0;
                    past |= bars > 0.0;
                    kept.insert(key.clone(), bars.into());
                }
            }
            let rec = rec.as_object_mut().expect("a drawing is an object");
            if kept.is_empty() {
                rec.remove("off");
            } else {
                rec.insert("off".into(), kept.into());
            }
        }
    }
    let top = d.as_object_mut().expect("drawings are an object");
    top.remove("first");
    top.remove("last");
    if before {
        top.insert("first".into(), times[0].into());
    }
    if past {
        top.insert("last".into(), times[n - 1].into());
    }
    d.to_string().into()
}

/// A binding or column on a pane, before its source resolves.
struct Raw<'a, 'p> {
    pane: &'a Pane<'p>,
    id: ObjectId,
    /// The binding's, `Null` for a column.
    params: Value,
    what: What<'a>,
}

enum What<'a> {
    Def(&'static Def),
    Script(Option<DeskId>, Arc<Version>),
    Column(&'a Column),
    Layer(Arc<taji_indicators_host::Layer>),
    /// A binding of `definition` that resolves to nothing, and why.
    Held {
        definition: String,
        why: String,
    },
}

/// A binding or column on a pane, as a pass reads it.
struct Item<'a, 'p> {
    pane: &'a Pane<'p>,
    id: ObjectId,
    key: Key,
    recipe: Recipe,
    /// Why it computes nothing, known before it computes.
    fault: Option<Fault>,
    look: Look,
}

struct Bound {
    key: Key,
    look: Look,
}

/// One indicator operand of an alert: slot 0 its source, 1 and 2 its bounds.
pub struct Watched {
    pub watch: uuid::Uuid,
    pub slot: u8,
    pub desk: DeskId,
    pub series: SubscriptionKey,
    pub reads: Reads,
}

/// What a watched slot reads on its series.
pub enum Reads {
    /// A definition's plot, over its params.
    Plot { definition: String, params: Value },
    /// A product's column ([`Keyed::Pick`]).
    Product(taji_pane_layout::ProductColumn),
}

/// An instance a watched slot reads through a plot source: its key,
/// recipe and why it computes nothing.
type Made = (Key, Recipe, Option<Fault>);

/// An indicator binding on a chart of a Desk, on or off screen: what an
/// alert's plot source names.
pub struct DeskBinding {
    pub id: ObjectId,
    pub series: SubscriptionKey,
    pub definition: String,
    pub params: Value,
}

/// The store's own listener on a series no live pane carries, and its bars.
struct Held {
    handle: SubscriptionHandle,
    engine: ChartEngine,
    loaded: bool,
    /// Live bars that arrived before the load.
    pending: Vec<BarSnapshot>,
    /// A scroll-back of [`Store::reach_held`]'s is out.
    asking: bool,
    /// The history answered its end or a refusal.
    ended: bool,
}

impl Held {
    /// `msg` on the engine as `turn` applies it to a pane's, the view aside.
    fn apply(&mut self, msg: &DataMessage, series: &SubscriptionKey) {
        if let DataMessage::DeepHistory {
            scroll: true,
            more: false,
            exhausted,
            refused,
            ..
        } = msg
        {
            self.asking = false;
            self.ended = *exhausted || refused.is_some();
        }
        let engine = &mut self.engine;
        match msg {
            DataMessage::AtomicLoad { bars, .. } if !self.loaded => {
                engine.set_data(bars.clone());
                crate::kernel::reopen_forming(engine, Some(series));
                for s in self.pending.drain(..) {
                    crate::kernel::apply_snapshot(engine, &s);
                }
                self.loaded = true;
            }
            DataMessage::HistoricalExtension { bars, .. }
            | DataMessage::DeepHistory { bars, .. }
                if !bars.is_empty() =>
            {
                engine.merge_historical(bars.clone());
            }
            DataMessage::BarUpdate { snapshots, .. } if self.loaded => {
                for s in snapshots {
                    crate::kernel::apply_snapshot(engine, s);
                }
            }
            DataMessage::BarUpdate { snapshots, .. } => self.pending.extend(snapshots.clone()),
            DataMessage::Error { error, .. } => {
                let message = taji_trading::hub::reason(error);
                if crate::data::no_source(error) {
                    log::info!(target: "taji", "pipeline: {message}");
                } else {
                    log::error!(target: "taji", "pipeline error: {message}");
                }
            }
            _ => {}
        }
    }
}

/// One dividend, split or earnings report of a symbol: its session date
/// (`yyyymmdd`), when it is known (`knowable_utc`; a report no sooner than
/// it is out), and its
/// [`event_fields`] in order, NaN where the row holds none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dated {
    pub date: f64,
    pub knowable: i64,
    pub values: [f64; 4],
}

/// Each event's occurrences, ascending by date.
pub type Dates = HashMap<anchor::Event, Arc<[Dated]>>;

/// The hub read a symbol's events come off: `corporate_actions` (dividends
/// and splits) or `earnings`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EventRead {
    Actions,
    Earnings,
}

impl EventRead {
    fn of(event: anchor::Event) -> Self {
        match event {
            anchor::Event::Earnings => Self::Earnings,
            anchor::Event::Dividends | anchor::Event::Splits => Self::Actions,
        }
    }

    /// The fault of a binding until its read arrives.
    fn waiting(self) -> &'static str {
        match self {
            Self::Actions => WAITING,
            Self::Earnings => WAITING_EARNINGS,
        }
    }

    /// What its refusal is prefixed with.
    fn words(self) -> &'static str {
        match self {
            Self::Actions => "corporate actions",
            Self::Earnings => "earnings",
        }
    }
}

/// What reads a symbol's events of one hub read from a UTC second on, run off
/// the pass: [`read_actions`] over the kernel's hub.
pub type ReadActions = Arc<dyn Fn(&Subject, i64, EventRead) -> Result<Dates, String> + Send + Sync>;

/// The fault of a binding on a dividend or split until its symbol's
/// corporate actions arrive: an alert on one waits, as on its bars.
pub(crate) const WAITING: &str = "reading corporate actions";
/// [`WAITING`] for its earnings.
const WAITING_EARNINGS: &str = "reading earnings";
/// What each wait on a read starts with: [`WAITING`], its earnings' and a
/// product's ([`ProductRead::unanswered`]).
const READING: &str = "reading ";
/// How long after a read ended it is asked again with nothing to prompt it: a
/// refused one ([`reread`]), one answered with a provider still reading
/// behind, and a product's with no stream ([`ProductRows::read_on`]).
pub(crate) const REREAD: Duration = Duration::from_secs(60);
const REREAD_MAX: Duration = Duration::from_secs(3_600);

/// How long after the last of `refusals` in a row a read is asked again:
/// [`REREAD`], doubling with each up to [`REREAD_MAX`].
fn reread(refusals: u32) -> Duration {
    let doubled = REREAD.saturating_mul(1 << refusals.saturating_sub(1).min(16));
    doubled.min(REREAD_MAX)
}

/// Whether `fault` is a binding's wait on a read: an alert on it waits.
pub(crate) fn waiting(fault: &str) -> bool {
    fault.starts_with(READING)
}

/// One hub read of a symbol's events as its readers read them.
#[derive(Default)]
struct Actions {
    dates: Dates,
    /// Why the last read refused, while no dates are held.
    refused: Option<String>,
    /// Reads refused in a row: how long the next waits.
    refusals: u32,
    reading: Option<std::sync::mpsc::Receiver<Result<Dates, String>>>,
    /// The last read's first second and the New York day it was asked on (one
    /// a session later is asked again).
    asked: Option<(i64, chrono::NaiveDate)>,
    /// When a refused one is asked again: [`reread`] after the refusal.
    again: Option<Instant>,
}

impl Actions {
    /// The bit of each event onto every bar whose sessions hold its date:
    /// from the bar's session date through its close's New York date (`ends`),
    /// so a week or a month carries the events inside it.
    fn mark(&self, bars: &mut [Bar], ends: &[i64]) {
        for (bar, &end) in bars.iter_mut().zip(ends) {
            let Some(last) = last_date(end) else {
                continue;
            };
            for (event, dates) in &self.dates {
                let at = dates.partition_point(|d| d.date < bar.date);
                if dates.get(at).is_some_and(|d| d.date <= last) {
                    bar.events |= event.bit();
                }
            }
        }
    }
}

/// The New York date (`yyyymmdd`) of the last second before `end`: a bar's
/// close's.
fn last_date(end: i64) -> Option<f64> {
    let d = jiff::Timestamp::from_second(end - 1)
        .ok()?
        .in_tz("America/New_York")
        .ok()?
        .date();
    let date = chrono::NaiveDate::from_ymd_opt(
        i32::from(d.year()),
        u32::from(d.month().unsigned_abs()),
        u32::from(d.day().unsigned_abs()),
    )?;
    Some(yyyymmdd(date))
}

fn yyyymmdd(date: chrono::NaiveDate) -> f64 {
    use chrono::Datelike;
    f64::from(date.year()) * 10_000.0 + f64::from(date.month()) * 100.0 + f64::from(date.day())
}

/// A digest of `lists`, every field of every event: a key carries it, so
/// new or restated events are a new instance.
fn digest<'a>(lists: impl IntoIterator<Item = &'a [Dated]>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for list in lists {
        list.len().hash(&mut hasher);
        for d in list {
            d.date.to_bits().hash(&mut hasher);
            d.knowable.hash(&mut hasher);
            for v in d.values {
                v.to_bits().hash(&mut hasher);
            }
        }
    }
    hasher.finish()
}

/// A digest of a script's `source`, as its key carries it.
fn code_of(source: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    source.hash(&mut hasher);
    hasher.finish()
}

/// The event `params` anchor `def` on; `Err` why they fail its schema.
fn event_of(def: &'static Def, params: &Value) -> Option<Result<anchor::Event, String>> {
    let event = params
        .get("anchor")?
        .as_str()
        .and_then(anchor::Event::from_word)?;
    Some(settings::validate(def, params).map(|()| event))
}

/// The events `recipe` reads: a valid event anchor's, and each `data.events`
/// entry's.
fn wants(recipe: &Recipe) -> Vec<anchor::Event> {
    match recipe {
        Recipe::Def(def, params, ..) => event_of(def, params)
            .and_then(Result::ok)
            .into_iter()
            .collect(),
        Recipe::Script { feeds, .. } => feeds
            .iter()
            .filter_map(|fed| match fed {
                Fed::Events { event, .. } => Some(*event),
                _ => None,
            })
            .collect(),
        Recipe::Projected(up, _) => wants(up),
        Recipe::Released(_)
        | Recipe::Bars
        | Recipe::Held
        | Recipe::Product(_)
        | Recipe::Pick(_) => Vec::new(),
    }
}

/// The hub's products whose row is one instant of one item, which
/// `data.product` reads beside every plugin product.
pub(crate) const ROW_PRODUCTS: [DataProduct; 7] = [
    DataProduct::Trades,
    DataProduct::OptionFlow,
    DataProduct::Quotes,
    DataProduct::IndexDaily,
    DataProduct::Statistics,
    DataProduct::Imbalance,
    DataProduct::Status,
];

/// The words the kernel sets on a `data.product` read.
const KERNEL_WORDS: [&str; 7] = [
    "symbols",
    "from",
    "to",
    "limit",
    "at",
    "store_only",
    "cursor",
];

/// The script's word keeping one statistic of `statistics`'s rows: the
/// kernel reads them all and keeps that one's.
const STAT: &str = "stat";

/// The most rows `.rows` holds a bar, the newest kept.
const PRODUCT_ROWS: usize = 4_096;

/// The column a row's knowable instant is read off, the first a product
/// has, and how many nanoseconds one of its integers is: `knowable_utc`,
/// else the wire's `knowable`, else its time (a tick's receive instant
/// `ts_init`, a plugin row's `ts_utc` or `ts_ms`).
const KNOWABLE: [(&str, i64); 5] = [
    ("knowable_utc", 1_000_000_000),
    ("knowable", 1_000),
    ("ts_init", 1),
    ("ts_utc", 1_000_000_000),
    ("ts_ms", 1_000_000),
];

/// How a served product column reaches a script.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Served {
    /// An int, float or decimal; a date as `yyyymmdd`; an instant as UTC seconds.
    Number,
    Bool,
    /// Of numbers, a `Float64Array`.
    List,
}

impl Served {
    /// `None` for a string column or a list of strings: not served.
    fn of(dtype: &DataType) -> Option<Self> {
        match dtype {
            DataType::Boolean => Some(Self::Bool),
            DataType::List(item) => {
                (Self::of(item.data_type()) == Some(Self::Number)).then_some(Self::List)
            }
            d if d.is_numeric() || matches!(d, DataType::Date32 | DataType::Timestamp(..)) => {
                Some(Self::Number)
            }
            _ => None,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Number => "number",
            Self::Bool => "bool",
            Self::List => "list",
        }
    }
}

/// Query `words` reading the recorder's tape (`tape=1s`): a row a second a
/// stream at most.
pub(crate) fn taped<V: PartialEq<str>>(words: &std::collections::BTreeMap<String, V>) -> bool {
    words.get("tape").is_some_and(|t| t.eq("1s"))
}

/// The schema `product`'s rows answer on under its query `words`
/// ([`query_words`]): a `trades` read of the tape (`tape=1s`) answers its
/// seconds, not its prints.
fn product_schema(
    product: DataProduct,
    words: &std::collections::BTreeMap<String, String>,
) -> Option<arrow::datatypes::SchemaRef> {
    match product {
        DataProduct::Quotes => Some(taji_brokerage::read::quotes_schema()),
        DataProduct::Trades if taped(words) => Some(taji_brokerage::read::trades_tape_schema()),
        product => taji_trading::hub::reference::schema(product),
    }
}

/// `data` entry `n`'s product and words checked ([`product_checked`]).
///
/// # Errors
/// The sentence naming the entry, the product or the word.
pub(crate) fn product_entry(
    n: &str,
    product: &str,
    words: &serde_json::Map<String, Value>,
) -> Result<(Vec<(String, Served)>, String), String> {
    product_checked(product, words).map_err(|e| format!("data {n}: {e}"))
}

/// `product` and `words` checked: a product whose row is one instant of one
/// item, each word one it declares (a plugin product's typed `words`, in
/// their type and bounds; a hub product's query words but those the kernel
/// sets). Its served columns, and its words canonical: sorted, a plugin
/// product's defaults filled.
///
/// # Errors
/// The sentence naming the product or word.
fn product_checked(
    product: &str,
    words: &serde_json::Map<String, Value>,
) -> Result<(Vec<(String, Served)>, String), String> {
    let p = DataProduct::of_wire(product).ok_or_else(|| format!("no product {product}"))?;
    if matches!(p, DataProduct::Chains | DataProduct::Depth) {
        return Err(format!(
            "`{product}` is a snapshot, many rows an instant: a product is read a row an instant."
        ));
    }
    let undeclared = |w: &String| format!("{product} takes no word {w}");
    let canonical: std::collections::BTreeMap<String, Value> = match p {
        DataProduct::Registered(_) => {
            let declared = crate::plugin::product_words(product)
                .ok_or_else(|| format!("no product {product}"))?;
            if let Some(w) = words
                .keys()
                .find(|w| !declared.iter().any(|d| d.name == **w))
            {
                return Err(undeclared(w));
            }
            declared
                .iter()
                .map(|d| {
                    let v = words.get(&d.name).unwrap_or(&d.default);
                    taji_indicators_host::taken(d, v)
                        .map(|()| (d.name.clone(), v.clone()))
                        .map_err(|e| format!("word {}: {e}", d.name))
                })
                .collect::<Result<_, _>>()?
        }
        p if ROW_PRODUCTS.contains(&p) => {
            let stat = |w: &str| p == DataProduct::Statistics && w == STAT;
            if let Some(w) = words.keys().find(|w| {
                KERNEL_WORDS.contains(&w.as_str()) || !(p.takes().contains(&w.as_str()) || stat(w))
            }) {
                return Err(undeclared(w));
            }
            if let Some(v) = words.get(STAT).filter(|_| stat(STAT))
                && v.as_str()
                    .and_then(taji_brokerage::reference::Stat::of_word)
                    .is_none()
            {
                return Err(format!(
                    "word stat: {v} is no statistic; one of {}",
                    taji_brokerage::reference::Stat::WORDS.join(", ")
                ));
            }
            words.iter().map(|(w, v)| (w.clone(), v.clone())).collect()
        }
        _ => {
            return Err(format!(
                "a `{product}` row is not one instant of one item: a product is read a row an instant."
            ));
        }
    };
    let canonical = json!(canonical).to_string();
    let schema = product_schema(p, &query_words(&canonical))
        .ok_or_else(|| format!("no product {product}"))?;
    if !KNOWABLE
        .iter()
        .any(|(c, _)| schema.field_with_name(c).is_ok())
    {
        return Err(format!("{product} has no knowable or time column"));
    }
    Ok((served(&schema), canonical))
}

/// Where `column` sits in `served` if it is a number or a bool: the one rule
/// for a product column an alert, a badge or a watchlist takes.
fn pickable(served: &[(String, Served)], column: &str) -> Option<usize> {
    served
        .iter()
        .position(|(n, s)| n == column && *s != Served::List)
}

/// The columns of `product` a watchlist, an alert or a badge takes, by
/// [`product_column`]'s rule: none where the product is no row product.
pub(crate) fn watch_columns(product: &str) -> Vec<String> {
    let Ok((served, _)) = product_checked(product, &serde_json::Map::new()) else {
        return Vec::new();
    };
    (served.iter())
        .filter(|(n, _)| pickable(&served, n).is_some())
        .map(|(n, _)| n.clone())
        .collect()
}

/// `column`'s read checked ([`product_checked`]) and its column a number or a
/// bool the product serves: the one-pick read of an alert's product operand,
/// and its words canonical.
///
/// # Errors
/// The sentence naming the product, the word or the column.
pub(crate) fn product_column(
    column: &taji_pane_layout::ProductColumn,
) -> Result<(Picked, String), String> {
    let words = (column.words.iter())
        .map(|(w, v)| (w.clone(), v.clone()))
        .collect();
    let (served, words) = product_checked(&column.name, &words)?;
    let pick = pickable(&served, &column.column).ok_or_else(|| {
        format!(
            "{}: no number or bool column {}",
            column.name, column.column
        )
    })?;
    let picked = Picked {
        dep: 0,
        columns: served.into(),
        pick: [pick].into(),
    };
    Ok((picked, words))
}

/// `column` checked ([`product_column`]), its words made canonical in place
/// and its label the kernel's: the column in words, then each word not its
/// default (`Call wall (rate_pct 4.5)`), led by the product's name where
/// `shared`, another column beside it of another product taking the same
/// column word. The one check an alert's operand, a watchlist column, a
/// badge and a recipe take, so one column is one set of words everywhere.
///
/// # Errors
/// As [`product_column`]'s.
pub(crate) fn checked_column(
    column: &mut taji_pane_layout::ProductColumn,
    shared: bool,
) -> Result<Picked, String> {
    let (picked, words) = product_column(column)?;
    column.words = serde_json::from_str(&words).map_err(|why| why.to_string())?;
    let declared = crate::plugin::product_words(&column.name).unwrap_or_default();
    let said: Vec<String> = (column.words.iter())
        .filter(|(w, v)| {
            !(declared.iter())
                .any(|d| d.name == **w && (d.default == **v || same_number(&d.default, v)))
        })
        .map(|(w, v)| match v {
            Value::String(word) => format!("{w} {word}"),
            v => format!("{w} {v}"),
        })
        .collect();
    let mut label = crate::table::label(&column.column);
    if shared {
        label = format!("{} · {label}", column.name);
    }
    if !said.is_empty() {
        label = format!("{label} ({})", said.join(", "));
    }
    column.label = Some(label);
    Ok(picked)
}

/// `words` of `product` as an add holds them ([`product_checked`]): sorted,
/// a plugin product's defaults filled; words the check refuses (a product
/// gone, a query's untyped word) as given, so a stored column still names
/// what it named.
pub(crate) fn canonical_words(
    product: &str,
    words: &std::collections::BTreeMap<String, Value>,
) -> std::collections::BTreeMap<String, Value> {
    let given = (words.iter())
        .map(|(w, v)| (w.clone(), v.clone()))
        .collect();
    (product_checked(product, &given).ok())
        .and_then(|(_, canonical)| serde_json::from_str(&canonical).ok())
        .unwrap_or_else(|| words.clone())
}

/// Two JSON numbers of one value, `4` and `4.0`.
pub(crate) fn same_number(a: &Value, b: &Value) -> bool {
    a.as_f64().zip(b.as_f64()).is_some_and(|(a, b)| a == b)
}

/// `schema`'s served columns, in order ([`Served::of`]).
fn served(schema: &Schema) -> Vec<(String, Served)> {
    (schema.fields().iter())
        .filter_map(|f| Some((f.name().clone(), Served::of(f.data_type())?)))
        .collect()
}

/// Each `data.product` entry of `manifest`'s served columns as [`lane_columns`] takes them,
/// or the sentence of the first whose product or words [`product_entry`] refuses: what a write refuses.
pub(crate) fn product_columns(manifest: &Manifest) -> Result<Value, String> {
    let mut entries = Vec::new();
    for (n, d) in &manifest.data {
        if let Data::Product { product, words, .. } = d {
            entries.push((n.clone(), product_entry(n, product, words)?.0));
        }
    }
    let entries: Vec<_> = entries.iter().map(|(n, c)| (n.clone(), &c[..])).collect();
    Ok(lane_columns(&entries))
}

/// A def's [`Store::feed`] row to `step` before its `next`: its daily bars,
/// then each read that moved, its newest row and those new in the bar.
fn hand(step: &mut dyn Step, daily: bool, reads: &[Picked], feed: &[f64]) {
    let daily = usize::from(daily);
    let width = 1 + daily + PRODUCT_WIDTH * reads.len();
    let Some(mut pool) = feed.get(width..) else {
        return;
    };
    if daily == 1 {
        let days;
        (days, pool) = pool.split_at(feed[1] as usize * DAILY);
        if !days.is_empty() {
            step.daily(days);
        }
    }
    for (k, read) in reads.iter().enumerate() {
        let cells = &feed[1 + daily + PRODUCT_WIDTH * k..];
        let (n, held, w) = (cells[0] as usize, cells[1] as usize, read.pick.len());
        let rows;
        (rows, pool) = pool.split_at(held * w);
        if held > 0 {
            step.product(k, &rows[(held - 1) * w..], &rows[(held - n) * w..]);
        }
    }
}

/// A product's three cells of one bar (rows pushed, rows held, rows known by
/// it) onto `row`, and the held rows onto `pooled`. `time` and `end` are the
/// bar's open and close, `open` which of them a row is cut at; `was` is the
/// previous bar's `known` cell.
pub(crate) fn product_cells(
    rows: Option<&ProductRows>,
    open: bool,
    time: i64,
    end: i64,
    was: Option<f64>,
    row: &mut Vec<f64>,
    pooled: &mut Vec<f64>,
) {
    let by = if open { time } else { end };
    let known = rows.map_or(0, |r| r.known_by(by));
    // On the first bar, rows knowable before it opened are not this bar's.
    let from = was.map_or_else(|| rows.map_or(0, |r| r.known_by(time)), |k| k as usize);
    let changed = was.map_or(known > 0, |k| k as usize != known);
    let n = known.saturating_sub(from).min(PRODUCT_ROWS);
    // `.last` alone of a first bar's row from before it.
    let held = if n == 0 && changed && known > 0 { 1 } else { n };
    row.extend([n as f64, held as f64, known as f64]);
    if let Some(rows) = rows {
        pooled.extend_from_slice(rows.span(known - held..known));
    }
}

/// A product's rows as `data.product` reads them: by knowable instant (UTC
/// nanoseconds), oldest first, each row its served columns as
/// [`PRODUCT_WIDTH`] lays out the pool.
#[derive(Clone)]
pub(crate) struct ProductRows {
    knowable: Vec<i64>,
    /// Each row's `ts_utc` in UTC seconds, `i64::MIN` for a row with none:
    /// what a read's `from` selects on.
    ts: Vec<i64>,
    /// Where each row starts in `data`, then where the last ends.
    starts: Vec<usize>,
    data: Vec<f64>,
    /// The providers whose parts the rows came from, sorted.
    providers: Vec<String>,
    /// The read that answered them had a provider still reading behind.
    pending: bool,
}

impl Default for ProductRows {
    fn default() -> Self {
        Self {
            knowable: Vec::new(),
            ts: Vec::new(),
            starts: vec![0],
            data: Vec::new(),
            providers: Vec::new(),
            pending: false,
        }
    }
}

impl ProductRows {
    /// `batches`' rows on `columns`; a row with no knowable instant is left out.
    ///
    /// # Errors
    /// A batch without a column of `columns` or a knowable column.
    pub(crate) fn of(
        batches: &[RecordBatch],
        columns: &[(String, Served)],
    ) -> Result<Self, String> {
        use arrow::array::{Array, AsArray};
        use arrow::compute::cast;
        use arrow::datatypes::{Float64Type, Int64Type};
        let f64s = |col: &ArrayRef| -> Result<Vec<Option<f64>>, String> {
            let col = match col.data_type() {
                DataType::Timestamp(unit, _) => {
                    let per = match unit {
                        TimeUnit::Second => 1.0,
                        TimeUnit::Millisecond => 1e3,
                        TimeUnit::Microsecond => 1e6,
                        TimeUnit::Nanosecond => 1e9,
                    };
                    let ints = cast(col, &DataType::Int64).map_err(|e| e.to_string())?;
                    return Ok((ints.as_primitive::<Int64Type>().iter())
                        .map(|t| t.map(|t| t as f64 / per))
                        .collect());
                }
                DataType::Date32 => {
                    let epoch = chrono::NaiveDate::from_ymd_opt(1970, 1, 1).expect("a date");
                    return Ok((col.as_primitive::<arrow::datatypes::Date32Type>().iter())
                        .map(|d| {
                            d.and_then(|d| {
                                epoch.checked_add_signed(chrono::Duration::days(d.into()))
                            })
                            .map(yyyymmdd)
                        })
                        .collect());
                }
                _ => cast(col, &DataType::Float64).map_err(|e| e.to_string())?,
            };
            Ok(col.as_primitive::<Float64Type>().iter().collect())
        };
        let mut rows: Vec<(i64, i64, Vec<f64>)> = Vec::new();
        for batch in batches {
            let ts = ts_utc(batch)?;
            let knowable = knowable_ns(batch)?;
            let mut cells = Vec::with_capacity(columns.len());
            for (name, cell) in columns {
                let col =
                    (batch.column_by_name(name)).ok_or_else(|| format!("no column {name}"))?;
                cells.push(match cell {
                    Served::Number => (f64s(col)?, None),
                    Served::Bool => {
                        let b = col.as_boolean();
                        (
                            (0..b.len())
                                .map(|i| b.is_valid(i).then(|| f64::from(u8::from(b.value(i)))))
                                .collect(),
                            None,
                        )
                    }
                    Served::List => {
                        let list = cast(
                            col,
                            &DataType::List(Arc::new(Field::new_list_field(
                                DataType::Float64,
                                true,
                            ))),
                        )
                        .map_err(|e| e.to_string())?;
                        (Vec::new(), Some(list))
                    }
                });
            }
            for (i, k) in knowable.into_iter().enumerate() {
                let Some(k) = k else {
                    continue;
                };
                let mut row = Vec::new();
                for (values, list) in &cells {
                    match list {
                        None => row.push(values[i].unwrap_or(f64::NAN)),
                        Some(list) => {
                            let list = list.as_list::<i32>();
                            if list.is_null(i) {
                                row.push(f64::NAN);
                                continue;
                            }
                            let items = list.value(i);
                            let items = items.as_primitive::<Float64Type>();
                            row.push(items.len() as f64);
                            row.extend(items.iter().map(|x| x.unwrap_or(f64::NAN)));
                        }
                    }
                }
                rows.push((k, ts.as_ref().map_or(i64::MIN, |ts| ts[i]), row));
            }
        }
        rows.sort_by_key(|(k, _, _)| *k);
        let mut out = Self::default();
        for (k, ts, row) in rows {
            out.push(k, ts, &row);
        }
        Ok(out)
    }

    /// `product`'s rows on `symbol` under `words`, read on through `read`:
    /// from `newest`, the held rows' [`Self::newest`], else from `first`; that
    /// second, which they replace the held from ([`Self::replace_from`]), and
    /// them. The store's product instance and
    /// the watchlist's cells ([`crate::reach::Cells`]) each schedule this one
    /// read: a product with no stream every [`REREAD`].
    ///
    /// # Errors
    /// The read's refusal, or [`Self::answered`]'s.
    pub(crate) fn read_on(
        read: &ReadProducts,
        (symbol, product, words): (
            &Subject,
            DataProduct,
            &std::collections::BTreeMap<String, String>,
        ),
        columns: &[(String, Served)],
        newest: Option<i64>,
        first: i64,
    ) -> ReadOn {
        let from = newest.unwrap_or(first);
        let rows = Self::answered(read(symbol, product, words, from)?, columns)?;
        Ok((from, rows))
    }

    /// [`Self::of`] over `answer`'s batches, with its providers and pending.
    ///
    /// # Errors
    /// As [`Self::of`].
    pub(crate) fn answered(
        answer: ProductAnswer,
        columns: &[(String, Served)],
    ) -> Result<Self, String> {
        Ok(Self {
            providers: answer.providers,
            pending: answer.pending,
            ..Self::of(&answer.batches, columns)?
        })
    }

    fn push(&mut self, knowable: i64, ts: i64, row: &[f64]) {
        self.knowable.push(knowable);
        self.ts.push(ts);
        self.data.extend_from_slice(row);
        self.starts.push(self.data.len());
    }

    /// The newest row's `ts_utc`, what a later read asks from; `None` holding
    /// none, or rows without one.
    pub(crate) fn newest(&self) -> Option<i64> {
        self.ts.iter().copied().max().filter(|&t| t != i64::MIN)
    }

    /// Its rows from UTC second `from` on replaced by `new`, a read from
    /// `from` (`i64::MIN` a whole read, whose providers replace its own,
    /// else join them), all of them where it holds no second to keep any
    /// before; whether any row or provider changed.
    pub(crate) fn replace_from(&mut self, from: i64, new: &Self) -> bool {
        let from = self.newest().map_or(i64::MIN, |_| from);
        let mut providers = new.providers.clone();
        if from != i64::MIN {
            providers.extend(self.providers.iter().cloned());
            providers.sort_unstable();
            providers.dedup();
        }
        let rows = self.replace_rows(from, new);
        let moved = providers != self.providers;
        self.providers = providers;
        rows || moved
    }

    /// `back`, a read from before the held began, put under them: its rows take
    /// the held's place up to its own newest second, and the held after that
    /// stay. That second is whichever's holds the more rows, the held's where as
    /// many: either may have read it still filling. Of rows newer than the held's
    /// newest none is taken, that second on being the read on's, so what crosses
    /// there is a live move. Whether any row or provider changed.
    fn read_back(&mut self, back: &Self) -> bool {
        let (Some(newest), Some(held)) = (back.newest(), self.newest()) else {
            return self.newest().is_none() && self.replace_from(i64::MIN, back);
        };
        let of = |rows: &Self| rows.ts.iter().filter(|&&t| t == newest).count();
        let from = if newest < held && of(back) > of(self) {
            newest + 1
        } else {
            newest.min(held)
        };
        let mut after = Self {
            providers: self.providers.clone(),
            ..Self::default()
        };
        for i in (0..self.ts.len()).filter(|&i| self.ts[i] >= from) {
            after.push(self.knowable[i], self.ts[i], self.span(i..i + 1));
        }
        let mut rows = back.clone();
        rows.replace_from(from, &after);
        let moved = !self.same(&rows) || self.providers != rows.providers;
        *self = rows;
        moved
    }

    /// [`Self::replace_from`]'s rows; whether any changed.
    fn replace_rows(&mut self, from: i64, new: &Self) -> bool {
        let cut = self
            .ts
            .iter()
            .rposition(|&t| t < from)
            .map_or(0, |at| at + 1);
        let suffix = self.ts[..cut].iter().all(|&t| t < from);
        if suffix && self.at(cut..self.knowable.len()).same(new) {
            return false;
        }
        let appends =
            (new.knowable.first()).is_none_or(|&k| cut == 0 || self.knowable[cut - 1] <= k);
        if suffix && appends {
            self.knowable.truncate(cut);
            self.ts.truncate(cut);
            self.starts.truncate(cut + 1);
            self.data.truncate(self.starts[cut]);
            for i in 0..new.knowable.len() {
                self.push(new.knowable[i], new.ts[i], new.span(i..i + 1));
            }
            return true;
        }
        let mut rows: Vec<(i64, i64, &[f64])> = (0..self.knowable.len())
            .filter(|&i| self.ts[i] < from)
            .map(|i| (self.knowable[i], self.ts[i], self.span(i..i + 1)))
            .chain(
                (0..new.knowable.len()).map(|i| (new.knowable[i], new.ts[i], new.span(i..i + 1))),
            )
            .collect();
        rows.sort_by_key(|(k, _, _)| *k);
        let mut out = Self::default();
        for (k, ts, row) in rows {
            out.push(k, ts, row);
        }
        *self = out;
        true
    }

    /// Rows `rows` alone.
    fn at(&self, rows: std::ops::Range<usize>) -> Self {
        let mut out = Self::default();
        for i in rows {
            out.push(self.knowable[i], self.ts[i], self.span(i..i + 1));
        }
        out
    }

    /// How many rows are knowable by UTC second `by`.
    fn known_by(&self, by: i64) -> usize {
        let by = by.saturating_mul(1_000_000_000);
        self.knowable.partition_point(|&k| k <= by)
    }

    /// The newest row knowable by UTC second `end`, as the pool holds it
    /// (rows by knowable instant, ties in the order read); `None` before the
    /// first. A null cell is NaN: it holds nothing, never an earlier row's value.
    pub(crate) fn as_of(&self, end: i64) -> Option<&[f64]> {
        self.as_of_at(end).map(|(_, row)| row)
    }

    /// [`Self::as_of`]'s row and the UTC second it was knowable at.
    pub(crate) fn as_of_at(&self, end: i64) -> Option<(i64, &[f64])> {
        let known = self.known_by(end);
        let last = known.checked_sub(1)?;
        Some((
            self.knowable[last].div_euclid(1_000_000_000),
            self.span(last..known),
        ))
    }

    /// Every row older than [`Self::as_of`]`(end)` dropped: what a later
    /// `as_of` at or past `end` never reads.
    pub(crate) fn keep_from(&mut self, end: i64) {
        let Some(last) = self.known_by(end).checked_sub(1) else {
            return;
        };
        let providers = std::mem::take(&mut self.providers);
        *self = Self {
            providers,
            pending: self.pending,
            ..self.at(last..self.knowable.len())
        };
    }

    /// The one provider the rows came from; `None` for several or none.
    pub(crate) fn provider(&self) -> Option<&str> {
        match self.providers.as_slice() {
            [one] => Some(one),
            _ => None,
        }
    }

    /// Rows `rows`, as the pool holds them.
    fn span(&self, rows: std::ops::Range<usize>) -> &[f64] {
        &self.data[self.starts[rows.start]..self.starts[rows.end]]
    }

    /// The same rows, values by bits.
    fn same(&self, other: &Self) -> bool {
        self.knowable == other.knowable
            && self.ts == other.ts
            && self.starts == other.starts
            && (self.data.iter().zip(&other.data)).all(|(a, b)| a.to_bits() == b.to_bits())
    }
}

/// What reads a product's rows on an item from a UTC second through now,
/// under its query words, and the providers that answered, run off the pass:
/// [`read_product`] over the kernel's hub.
pub type ReadProducts = Arc<
    dyn Fn(
            &Subject,
            DataProduct,
            &std::collections::BTreeMap<String, String>,
            i64,
        ) -> Result<ProductAnswer, Refused>
        + Send
        + Sync,
>;

/// Why a product's read answered nothing.
#[derive(Clone, Debug, PartialEq)]
pub struct Refused {
    /// Its words.
    pub why: String,
    /// No read from the same second or before it will answer: over
    /// [`PRODUCT_ROWS_MAX`] rows.
    pub for_good: bool,
}

impl From<String> for Refused {
    fn from(why: String) -> Self {
        Self {
            why,
            for_good: false,
        }
    }
}

/// [`read_product`]'s answer.
#[derive(Default)]
pub struct ProductAnswer {
    pub batches: Vec<RecordBatch>,
    /// The providers the rows came from, sorted.
    pub providers: Vec<String>,
    /// A provider is still reading behind: the rows may lack its.
    pub pending: bool,
}

/// What opens a product's hub stream on an item under its query words:
/// [`watch_product`] over the kernel's hub.
pub type WatchProducts = Arc<
    dyn Fn(
            &Subject,
            DataProduct,
            &std::collections::BTreeMap<String, String>,
        ) -> Result<taji_trading::hub::Feed, String>
        + Send
        + Sync,
>;

/// What [`ProductRows::read_on`] answers: the UTC second its rows replace the
/// held from, and them.
type ReadOn = Result<(i64, ProductRows), Refused>;

/// One of a [`ProductRead`]'s two reads.
#[derive(Default)]
struct Reading {
    /// Its answer to come, while it is out.
    out: Option<std::sync::mpsc::Receiver<ReadOn>>,
    /// When it is asked again with nothing to prompt it.
    again: Option<Instant>,
}

impl Reading {
    /// Its answer, taken once it is in.
    fn answer(&mut self) -> Option<ReadOn> {
        use std::sync::mpsc::TryRecvError;
        let got = match self.out.as_ref()?.try_recv() {
            Ok(got) => got,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                Err("the read ended without an answer".to_string().into())
            }
        };
        self.out = None;
        Some(got)
    }

    fn due(&self, now: Instant) -> bool {
        self.again.is_some_and(|at| now >= at)
    }
}

/// One `Keyed::Product`'s reads.
#[derive(Default)]
struct ProductRead {
    /// The read back, from its readers' first bar.
    back: Reading,
    /// The read on, from the newest row, once a read back has answered.
    on: Reading,
    /// The UTC second its rows reach back to, which a read back's answer alone
    /// moves; `None` until one does. A reader computes over the bars starting
    /// at or after it alone ([`Store::start`]).
    reach: Option<i64>,
    /// The second the last read back was asked from, and its readers' newest
    /// bar then.
    asked: Option<(i64, i64)>,
    /// The last read back was answered with a provider still reading behind,
    /// so it is owed again.
    pending: bool,
    /// Why the last read back refused, until one answers.
    refused: Option<Refused>,
    /// Reads back refused in a row since one answered.
    refusals: u32,
    /// The product's stream, held while it is read; `None` where it refused.
    watch: Option<taji_trading::hub::Feed>,
    /// A row arrived on `watch` since the newest rows were last asked for.
    moved: bool,
    /// The newest reader bar the newest rows were last asked for at.
    at: Option<i64>,
}

impl ProductRead {
    /// The fault of a reader of `product` until a read of it answers: a wait,
    /// how far back it reads in exchange time (the date where not the newest
    /// bar's) and why the last refused, or the refusal alone where none will
    /// answer.
    fn unanswered(&self, product: &str) -> Option<Fault> {
        let (first, last) = self.asked.filter(|_| self.reach.is_none())?;
        let last_refused = match &self.refused {
            Some(refused) if refused.for_good => return Some(refused.why.clone().into()),
            Some(refused) => format!("; the last read refused: {}", refused.why),
            None => String::new(),
        };
        let ny = |at: i64| {
            let at = jiff::Timestamp::from_second(at).ok()?;
            at.in_tz("America/New_York").ok()
        };
        let (first, last) = (ny(first)?, ny(last)?);
        let form = if first.date() == last.date() {
            "%H:%M"
        } else {
            "%Y-%m-%d %H:%M"
        };
        let back = first.strftime(form);
        Some(format!("{READING}{product} back to {back} ET{last_refused}").into())
    }

    /// Whether a row or a reader's bar, its newest at `last`, came since the
    /// newest rows were last asked for.
    fn prompted(&self, last: i64) -> bool {
        self.moved || self.at.is_none_or(|at| last > at)
    }

    /// The second a read back is owed from at `now`, its readers' bars from
    /// `first` to `last`: one before what has answered, or the same again while
    /// a provider reads behind. It is asked at once from a second none was
    /// asked from, or, before any has answered, at a prompt, and else once
    /// [`Reading::due`]; one refused for good from a later second alone.
    fn owes(&self, first: i64, last: i64, now: Instant) -> Option<i64> {
        let from = self.reach.map_or(first, |reach| reach.min(first));
        let owed = self.back.out.is_none() && (self.pending || self.reach != Some(from));
        let refused_for_good = self.refused.as_ref().is_some_and(|r| r.for_good);
        let ask = match self.asked {
            None => true,
            Some((was, _)) if refused_for_good => from > was,
            Some((was, _)) => {
                from < was || self.back.due(now) || (self.reach.is_none() && self.prompted(last))
            }
        };
        (owed && ask).then_some(from)
    }
}

/// Over this many rows a product read refuses rather than hold them.
const PRODUCT_ROWS_MAX: usize = 2_000_000;

/// `product`'s rows on `item` from `from` through `now` under `words`, the
/// wire's read ([`crate::wire::data::answer`]) [`paged`], and the providers
/// they came from, sorted: the kept rows' `provider` where their batch has
/// one, else their part's; a `statistics` read's [`STAT`] keeps that
/// statistic's rows of the whole read. `pending` says a part of a page was
/// `ReadError::Pending`. Each page is read on `lane`.
///
/// # Errors
/// The read's refusal, in words, or [`paged`]'s.
pub fn read_product(
    item: &Subject,
    product: DataProduct,
    words: &std::collections::BTreeMap<String, String>,
    from: i64,
    hub: &dyn taji_trading::hub::HistoryPlane,
    lane: taji_brokerage::read::Lane,
    now: i64,
) -> Result<ProductAnswer, Refused> {
    use arrow::array::AsArray;
    let mut words = words.clone();
    let stat = stat_word(product, &mut words);
    let mut providers = std::collections::BTreeSet::new();
    let mut pending = false;
    let batches = paged(product.wire(), from, |from| {
        let g = taji_brokerage::Get {
            from: Some(from),
            limit: Some(taji_trading::hub::MAX_LIMIT),
            words: words.clone(),
            ..taji_brokerage::Get::new(
                product,
                vec![item.clone()],
                taji_brokerage::read::open_end(now),
            )
        };
        let policy = taji_brokerage::Policy {
            lane,
            ..taji_brokerage::Policy::default()
        };
        let answer = crate::wire::data::answer(&g, &policy, hub, now)
            .map_err(|refused| crate::wire::data::refusal_words(&refused, product.wire()))?;
        pending |= (answer.parts.iter())
            .any(|part| matches!(part.error, Some(taji_brokerage::ReadError::Pending { .. })));
        providers.extend(
            (answer.parts.iter())
                .filter(|part| {
                    (part.rows.batch()).is_none_or(|b| b.column_by_name("provider").is_none())
                })
                .filter_map(|part| Some(part.provider?.wire().to_string())),
        );
        let next = (answer.parts.iter())
            .filter(|part| part.clamped)
            .map(|part| part.through_utc.unwrap_or(from))
            .min();
        let rows = (answer.parts.iter())
            .filter_map(|part| part.rows.batch().cloned())
            .map(|batch| dated(product, &words, batch))
            .collect::<Result<_, _>>()?;
        Ok((rows, next))
    })?;
    let batches = of_stat(batches, stat)?;
    for column in batches.iter().filter_map(|b| b.column_by_name("provider")) {
        providers.extend(
            column
                .as_string::<i32>()
                .iter()
                .flatten()
                .map(str::to_string),
        );
    }
    Ok(ProductAnswer {
        batches,
        providers: providers.into_iter().collect(),
        pending,
    })
}

/// A product's canonical words ([`product_column`]'s) as a read asks them.
pub(crate) fn query_words(words: &str) -> std::collections::BTreeMap<String, String> {
    serde_json::from_str::<serde_json::Map<String, Value>>(words)
        .unwrap_or_default()
        .into_iter()
        .map(|(w, v)| (w, v.as_str().map_or_else(|| v.to_string(), str::to_string)))
        .collect()
}

/// A `statistics` read's [`STAT`] taken out of `words`, which the hub does
/// not take: [`of_stat`] keeps that statistic's rows.
pub(crate) fn stat_word(
    product: DataProduct,
    words: &mut std::collections::BTreeMap<String, String>,
) -> Option<String> {
    words
        .remove(STAT)
        .filter(|_| product == DataProduct::Statistics)
}

/// `batches`' rows of statistic `stat` ([`stat_word`]); all where `None`.
///
/// # Errors
/// A batch with no `stat` column.
pub(crate) fn of_stat(
    batches: Vec<RecordBatch>,
    stat: Option<String>,
) -> Result<Vec<RecordBatch>, String> {
    let Some(stat) = stat else {
        return Ok(batches);
    };
    let stat = arrow::array::StringArray::new_scalar(stat);
    (batches.iter())
        .map(|batch| {
            let column = batch
                .column_by_name("stat")
                .ok_or("statistics without stat")?;
            let keep =
                arrow::compute::kernels::cmp::eq(column, &stat).map_err(|e| e.to_string())?;
            arrow::compute::filter_record_batch(batch, &keep).map_err(|e| e.to_string())
        })
        .collect()
}

/// `page`'s rows from UTC second `from` on: each page's, and, where it is cut
/// ([`taji_brokerage::Part::clamped`], on a whole second, so under the limit it
/// was asked at), the next's from the second it names, until one is not.
///
/// # Errors
/// `page`'s, over [`PRODUCT_ROWS_MAX`] rows, or a cut page that names no later
/// second.
fn paged(
    product: &str,
    mut from: i64,
    mut page: impl FnMut(i64) -> Result<(Vec<RecordBatch>, Option<i64>), String>,
) -> Result<Vec<RecordBatch>, Refused> {
    let mut held: Vec<RecordBatch> = Vec::new();
    // Where the last page starts in `held`: only it can hold rows at `from`, a
    // part of it that ran past the second another was cut at.
    let mut last = 0;
    loop {
        let (got, next) = page(from)?;
        for batch in &mut held[last..] {
            let Some(ts) = ts_utc(batch)? else {
                continue;
            };
            let before: arrow::array::BooleanArray = ts.iter().map(|&t| Some(t < from)).collect();
            *batch =
                arrow::compute::filter_record_batch(batch, &before).map_err(|e| e.to_string())?;
        }
        last = held.len();
        held.extend(got);
        if held.iter().map(RecordBatch::num_rows).sum::<usize>() > PRODUCT_ROWS_MAX {
            return Err(Refused {
                why: format!("`{product}` has over 2,000,000 rows on this chart: load fewer bars"),
                for_good: true,
            });
        }
        match next {
            None => return Ok(held),
            Some(next) if next > from => from = next,
            Some(_) => {
                let why =
                    format!("`{product}` answered a part of its rows and not where the rest start");
                return Err(why.into());
            }
        }
    }
}

/// `batch`, `product`'s answer under `words`, each print or quote on the second it was received in
/// (`ts_init`), the one a span is cut and paged on, as its `ts_utc`. A tape's `ts_init` can repeat
/// under later seconds, so its rows get none.
fn dated(
    product: DataProduct,
    words: &std::collections::BTreeMap<String, String>,
    batch: RecordBatch,
) -> Result<RecordBatch, String> {
    if !matches!(product, DataProduct::Trades | DataProduct::Quotes) || taped(words) {
        return Ok(batch);
    }
    let seconds: arrow::array::Int64Array = (knowable_ns(&batch)?.into_iter())
        .map(|ns| ns.map(|ns| ns.div_euclid(1_000_000_000)))
        .collect();
    let mut fields = batch.schema().fields().to_vec();
    fields.push(Arc::new(Field::new("ts_utc", DataType::Int64, true)));
    let mut columns = batch.columns().to_vec();
    columns.push(Arc::new(seconds));
    RecordBatch::try_new(Arc::new(Schema::new(fields)), columns).map_err(|e| e.to_string())
}

/// `batch`'s `ts_utc` in UTC seconds, a null `i64::MIN`; `None` where it has
/// none.
fn ts_utc(batch: &RecordBatch) -> Result<Option<Vec<i64>>, String> {
    use arrow::array::AsArray;
    let Some(column) = batch.column_by_name("ts_utc") else {
        return Ok(None);
    };
    let per = match column.data_type() {
        DataType::Timestamp(TimeUnit::Millisecond, _) => 1_000,
        DataType::Timestamp(TimeUnit::Microsecond, _) => 1_000_000,
        DataType::Timestamp(TimeUnit::Nanosecond, _) => 1_000_000_000,
        _ => 1,
    };
    let ints = arrow::compute::cast(column, &DataType::Int64).map_err(|e| e.to_string())?;
    Ok(Some(
        (ints.as_primitive::<arrow::datatypes::Int64Type>().iter())
            .map(|t| t.map_or(i64::MIN, |t| t.div_euclid(per)))
            .collect(),
    ))
}

/// Each row's knowable instant in UTC nanoseconds, off the first column of
/// [`KNOWABLE`] `batch` has, a timestamp or an integer; `None` a null.
///
/// # Errors
/// A batch with none of them, or one that is neither.
pub(crate) fn knowable_ns(batch: &RecordBatch) -> Result<Vec<Option<i64>>, String> {
    use arrow::array::AsArray;
    let (column, per) = KNOWABLE
        .iter()
        .find_map(|&(c, per)| Some((batch.column_by_name(c)?, per)))
        .ok_or("no knowable or time column")?;
    let per = match column.data_type() {
        DataType::Timestamp(TimeUnit::Second, _) => 1_000_000_000,
        DataType::Timestamp(TimeUnit::Millisecond, _) => 1_000_000,
        DataType::Timestamp(TimeUnit::Microsecond, _) => 1_000,
        DataType::Timestamp(TimeUnit::Nanosecond, _) => 1,
        _ => per,
    };
    let ints = arrow::compute::cast(column, &DataType::Int64).map_err(|e| e.to_string())?;
    Ok((ints.as_primitive::<arrow::datatypes::Int64Type>().iter())
        .map(|k| k.map(|k| k.saturating_mul(per)))
        .collect())
}

/// `product`'s stream on `item` under those of `words` it declares, as a
/// `/ws/market` stream opens it.
///
/// # Errors
/// The stream's refusal.
pub fn watch_product(
    item: &Subject,
    product: DataProduct,
    words: &std::collections::BTreeMap<String, String>,
    hub: &dyn taji_trading::hub::HistoryPlane,
) -> Result<taji_trading::hub::Feed, String> {
    let ask = taji_brokerage::StreamAsk {
        product,
        symbols: vec![item.clone()],
        timeframe: None,
        since_utc: None,
        session: None,
        words: (product.own().map_or(&[][..], |own| own.words).iter())
            .filter_map(|word| Some((word.to_string(), words.get(*word)?.clone())))
            .collect(),
    };
    let policy = taji_brokerage::Policy {
        lagged: true,
        ..taji_brokerage::Policy::default()
    };
    hub.stream(&ask, &policy)
        .map_err(|refused| format!("{refused:?}"))
}

pub struct Store {
    sessions: Calendars,
    instances: HashMap<Key, Instance>,
    /// Bindings seen on the last pass.
    bound: HashMap<ObjectId, Bound>,
    /// Each pane's bindings and looks on the last pass, by id.
    listed: HashMap<PaneId, Vec<(ObjectId, Look)>>,
    /// Panes whose bindings or looks moved since [`Sinks::push`] last took them.
    relisted: HashSet<PaneId>,
    /// What a binding's definition resolves against, a custom on the active Desk.
    host: IndicatorHost,
    desk: Option<DeskId>,
    /// The panes drawn off time (Renko, Kagi, line break, point and figure,
    /// range), where a plugin layer faults.
    untimed: HashSet<PaneId>,
    /// What opens the holders; `None` opens none.
    subscriber: Option<crate::data::Subscriber>,
    watched: Vec<Watched>,
    /// Each Desk's bindings, which its alerts' plot sources resolve off.
    bindings: HashMap<DeskId, Vec<DeskBinding>>,
    /// Each watched slot's key on the last pass, else why it computes nothing.
    slots: HashMap<(uuid::Uuid, u8), Result<Key, String>>,
    held: HashMap<SubscriptionKey, Held>,
    /// The events of each symbol a binding reads, by hub read.
    actions: HashMap<(Subject, EventRead), Actions>,
    /// What reads them; `None` reads none.
    read_actions: Option<ReadActions>,
    /// Each product instance's read.
    products: HashMap<Key, ProductRead>,
    /// What reads them; `None` reads none.
    read_products: Option<ReadProducts>,
    /// What holds their streams; `None` holds none.
    watch_products: Option<WatchProducts>,
    /// Each binding's [`Self::series`] as last built. A `RefCell`: the Store
    /// is the loop's alone, borrowed here only inside `series`.
    drawn: RefCell<HashMap<ObjectId, Drawn>>,
    /// The points `series` has built, memo hits adding none.
    points_built: Cell<usize>,
    /// The last [`Self::pass`]'s [`PassSplit`], laid only when timed.
    clock: SplitClock,
    /// Stale keys whose recompute was carried over when [`Self::script_budget`] ran out.
    pending_recomputes: HashSet<Key>,
    /// Total script history recompute budget per message or pass.
    script_budget: Duration,
}

/// The wall time custom-script history recomputes share in a single message or pass.
const SCRIPT_HISTORY_BUDGET: Duration = Duration::from_secs(1);

/// The steps of a [`Store::pass`], in order; a recompute's (`bars`, `ends`,
/// `feeds`, `advance`) charged wherever it runs, the pass's own or `settle`'s.
#[derive(Debug, Clone, Copy)]
pub enum PassStage {
    Resolve,
    Instances,
    Bars,
    Ends,
    Feeds,
    Advance,
    Watched,
    Settle,
    Hold,
    List,
}

impl PassStage {
    const NAMES: [&'static str; 10] = [
        "resolve",
        "instances",
        "bars",
        "ends",
        "feeds",
        "advance",
        "watched",
        "settle",
        "hold",
        "list",
    ];
}

/// One pass's ms per [`PassStage`], the instances it recomputed and over how
/// many bars in all.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct PassSplit {
    pub ms: [f64; PassStage::NAMES.len()],
    pub recomputed: usize,
    pub bars: usize,
}

/// `resolve:0.01,…,list:0.00 recomputed=1 bars=11988`.
impl std::fmt::Display for PassSplit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (i, (name, ms)) in PassStage::NAMES.iter().zip(self.ms).enumerate() {
            write!(f, "{}{name}:{ms:.2}", if i == 0 { "" } else { "," })?;
        }
        write!(f, " recomputed={} bars={}", self.recomputed, self.bars)
    }
}

/// Laps a pass's [`PassStage`]s; off, and outside a pass, nothing reads the
/// clock.
#[derive(Default)]
struct SplitClock {
    last: Cell<Option<Instant>>,
    split: Cell<PassSplit>,
}

impl SplitClock {
    fn start(&self, on: bool) {
        self.last.set(on.then(Instant::now));
        self.split.set(PassSplit::default());
    }

    /// Charges `stage` the time since the start or the last lap.
    fn lap(&self, stage: PassStage) {
        let Some(last) = self.last.get() else {
            return;
        };
        let now = Instant::now();
        let mut split = self.split.get();
        split.ms[stage as usize] += (now - last).as_secs_f64() * 1000.0;
        self.split.set(split);
        self.last.set(Some(now));
    }

    fn recomputed(&self, bars: usize) {
        if self.last.get().is_none() {
            return;
        }
        let mut split = self.split.get();
        split.recomputed += 1;
        split.bars += bars;
        self.split.set(split);
    }
}

/// A binding's series and what they were built from: its instance's
/// `(born, generation, writes)` and its look's output names and kinds.
struct Drawn {
    key: (u64, u64, u64),
    outputs: Vec<(String, &'static str)>,
    series: Arc<Vec<Series>>,
}

impl Store {
    /// Also loads New York's zone, which every calendar's [`Sessions`]
    /// reads: its first load reads the system's tzdb, which the boot turn's
    /// first calendar read would otherwise pay; later ones are jiff's cache.
    #[must_use]
    pub fn new(host: IndicatorHost) -> Self {
        let _ = jiff::tz::TimeZone::get("America/New_York");
        Self {
            sessions: Calendars::default(),
            instances: HashMap::new(),
            bound: HashMap::new(),
            listed: HashMap::new(),
            relisted: HashSet::new(),
            host,
            desk: None,
            untimed: HashSet::new(),
            subscriber: None,
            watched: Vec::new(),
            bindings: HashMap::new(),
            slots: HashMap::new(),
            held: HashMap::new(),
            actions: HashMap::new(),
            read_actions: None,
            products: HashMap::new(),
            read_products: None,
            watch_products: None,
            drawn: RefCell::default(),
            points_built: Cell::new(0),
            clock: SplitClock::default(),
            pending_recomputes: HashSet::new(),
            script_budget: SCRIPT_HISTORY_BUDGET,
        }
    }

    /// Whether stale script recomputes are carried over to the next turn.
    #[must_use]
    pub fn has_pending(&self) -> bool {
        !self.pending_recomputes.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn set_script_budget(&mut self, budget: Duration) {
        self.script_budget = budget;
    }

    /// Where the last [`Self::pass`] spent its time; zeros unless it ran
    /// timed ([`crate::telemetry::timing_on`]).
    #[must_use]
    pub fn split(&self) -> PassSplit {
        self.clock.split.get()
    }

    /// The Desk whose customs the next [`Self::pass`] resolves against.
    pub fn set_desk(&mut self, desk: Option<DeskId>) {
        self.desk = desk;
    }

    /// The panes the next [`Self::pass`] holds drawn off time.
    pub fn set_untimed(&mut self, panes: HashSet<PaneId>) {
        self.untimed = panes;
    }

    pub fn set_subscriber(&mut self, subscriber: crate::data::Subscriber) {
        self.subscriber = Some(subscriber);
    }

    pub fn set_read_actions(&mut self, read: ReadActions) {
        self.read_actions = Some(read);
    }

    pub fn set_read_products(&mut self, read: ReadProducts) {
        self.read_products = Some(read);
    }

    pub fn set_watch_products(&mut self, watch: WatchProducts) {
        self.watch_products = Some(watch);
    }

    /// `symbol`'s `event` dates as held, for a test to hand the store.
    #[cfg(test)]
    pub(crate) fn set_dates(&mut self, item: &Subject, event: anchor::Event, dates: Vec<f64>) {
        let dated: Vec<Dated> = dates
            .into_iter()
            .map(|date| Dated {
                date,
                knowable: i64::MIN,
                values: [f64::NAN; 4],
            })
            .collect();
        let actions = self
            .actions
            .entry((item.clone(), EventRead::of(event)))
            .or_default();
        actions.dates.insert(event, dated.into());
    }

    /// The `event`s a binding on `symbol` reads, else why it computes
    /// nothing: it waits on their read, or the read refused.
    fn anchored(&self, item: &Subject, event: anchor::Event) -> Result<Arc<[Dated]>, String> {
        let read = EventRead::of(event);
        let actions = self.actions.get(&(item.clone(), read));
        match actions.and_then(|a| a.dates.get(&event)) {
            Some(dated) => Ok(dated.clone()),
            None => Err(actions.and_then(|a| a.refused.as_ref()).map_or_else(
                || read.waiting().into(),
                |why| format!("{}: {why}", read.words()),
            )),
        }
    }

    /// `r` on `symbol`, keyed by the events it reads (a built-in's event
    /// anchor, a custom's `data.events` entries, each fed them), or faulted
    /// while it cannot read them or a built-in's params fail their schema.
    fn evented(&self, mut r: Resolved, symbol: &Subject) -> Resolved {
        if r.fault.is_some() {
            return r;
        }
        let read = match &mut r.recipe {
            Recipe::Def(def, params, ..) => match event_of(def, params) {
                None => return r,
                Some(event) => event
                    .and_then(|e| self.anchored(symbol, e))
                    .map(|dated| digest([&dated[..]])),
            },
            Recipe::Script { feeds, .. } => {
                let mut lists = Vec::new();
                for fed in feeds.iter_mut() {
                    if let Fed::Events { event, dated } = fed {
                        match self.anchored(symbol, *event) {
                            Ok(read) => *dated = read,
                            Err(why) => {
                                r.fault = Some(why.into());
                                return r;
                            }
                        }
                        lists.push(dated.clone());
                    }
                }
                if lists.is_empty() {
                    return r;
                }
                Ok(digest(lists.iter().map(|l| &l[..])))
            }
            _ => return r,
        };
        match (read, &mut r.keyed) {
            (Ok(digest), Keyed::Indicator { events, .. } | Keyed::Script { events, .. }) => {
                *events = Some(digest)
            }
            (Ok(_), _) => {}
            (Err(why), _) => r.fault = Some(why.into()),
        }
        r
    }

    /// Each finished event read taken, and each of `wanted` started off the
    /// pass where none is held from the symbol's earliest bar on `panes` or
    /// its holders, a session went by since, or a refusal is [`reread`] old.
    /// Others' go.
    fn ask_actions(
        &mut self,
        wanted: HashSet<(Subject, EventRead)>,
        panes: &[Pane<'_>],
        now: Instant,
    ) {
        self.actions.retain(|key, _| wanted.contains(key));
        let today = chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now());
        for (symbol, read) in wanted {
            let first = panes
                .iter()
                .filter(|p| p.series.symbol == symbol)
                .map(|p| p.engine)
                .chain(
                    self.held
                        .iter()
                        .filter(|(series, h)| series.symbol == symbol && h.loaded)
                        .map(|(_, h)| &h.engine),
                )
                .filter_map(|engine| engine.bars().first().map(|o| o.time))
                .min();
            let actions = self.actions.entry((symbol.clone(), read)).or_default();
            let got = actions.reading.as_ref().and_then(|rx| match rx.try_recv() {
                Ok(got) => Some(got),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    Some(Err("the read ended without an answer".into()))
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
            });
            match got {
                Some(Ok(dates)) => {
                    actions.dates.extend(dates);
                    actions.refused = None;
                    actions.refusals = 0;
                    actions.reading = None;
                }
                Some(Err(why)) => {
                    log::warn!("indicators: {} of {symbol}: {why}", read.words());
                    actions.refusals += 1;
                    if actions.dates.is_empty() {
                        actions.refused = Some(why);
                        actions.again = Some(now + reread(actions.refusals));
                    }
                    actions.reading = None;
                }
                None => {}
            }
            let (Some(reader), Some(first), None) = (&self.read_actions, first, &actions.reading)
            else {
                continue;
            };
            let day = crate::watchlist::today(symbol.class(), today);
            let stale = actions
                .asked
                .is_none_or(|(from, asked)| first < from || day != asked)
                || actions.again.is_some_and(|at| now >= at);
            if !stale {
                continue;
            }
            let (tx, rx) = std::sync::mpsc::channel();
            let (reader, symbol) = (reader.clone(), symbol.clone());
            std::thread::spawn(move || {
                let _ = tx.send(reader(&symbol, first, read));
            });
            actions.reading = Some(rx);
            actions.asked = Some((first, day));
            actions.again = None;
        }
    }

    /// Each product instance's two reads at `now`, neither waiting for the
    /// other: what each answered taken (its readers recompute when a row
    /// changed, or how far back they reach did), then the read back asked where
    /// owed ([`ProductRead::owes`]) and, once one has answered, the read on
    /// where prompted or due. Each is a thread of its own, off the pass.
    /// Others' reads and streams go.
    fn ask_products(&mut self, panes: &[Pane<'_>], now: Instant) {
        let wanted: Vec<Key> = (self.instances.iter())
            .filter(|(key, inst)| inst.seen == now && matches!(key.keyed, Keyed::Product { .. }))
            .map(|(key, _)| key.clone())
            .collect();
        self.products.retain(|key, _| wanted.contains(key));
        let mut reworded = Vec::new();
        for key in wanted {
            let span = (self.instances.iter())
                .filter(|(_, inst)| inst.seen == now && inst.upstreams.contains(&key))
                .filter_map(|(reader, _)| {
                    let (bars, _) = self.bars_on(&reader.series, panes)?;
                    Some((bars.first()?.time, bars.last()?.time))
                })
                .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
            let Keyed::Product { product, words } = &key.keyed else {
                unreachable!("wanted a product");
            };
            let Some(product) = DataProduct::of_wire(product) else {
                continue;
            };
            let words = query_words(words);
            let read = match self.products.entry(key.clone()) {
                std::collections::hash_map::Entry::Occupied(held) => held.into_mut(),
                std::collections::hash_map::Entry::Vacant(new) => {
                    let watch = (self.watch_products.as_ref()).and_then(|watch| {
                        watch(&key.series.symbol, product, &words)
                            .inspect_err(|why| log::debug!("indicators: {key:?}: no stream: {why}"))
                            .ok()
                    });
                    new.insert(ProductRead {
                        watch,
                        ..ProductRead::default()
                    })
                }
            };
            if let Some(watch) = &mut read.watch {
                use taji_brokerage::Update;
                read.moved |= (watch.drain().iter()).any(|u| {
                    matches!(
                        u,
                        Update::Batch { .. } | Update::Quote(_) | Update::Trade(_)
                    )
                });
            }
            let inst = self.instances.get_mut(&key).expect("wanted above");
            let Recipe::Product(held) = &mut inst.recipe else {
                continue;
            };
            let streamless = read.watch.is_none();
            match read.on.answer() {
                Some(Ok((from, rows))) => {
                    read.on.again = (streamless || rows.pending).then(|| now + REREAD);
                    let moved = Arc::make_mut(held).replace_from(from, &rows);
                    inst.generation += u64::from(moved);
                }
                Some(Err(refused)) => {
                    log::warn!("indicators: {key:?}: {}", refused.why);
                    read.on.again = Some(now + REREAD);
                }
                None => {}
            }
            let mut said = false;
            match read.back.answer() {
                Some(Ok((_, rows))) => {
                    read.pending = rows.pending;
                    read.back.again = rows.pending.then(|| now + REREAD);
                    (read.refused, read.refusals) = (None, 0);
                    let held = Arc::make_mut(held);
                    let mut moved = if read.reach.is_none() || held.newest().is_none() {
                        read.on.again = streamless.then(|| now + REREAD);
                        // A read on still out was asked over other rows than these.
                        read.moved |= read.on.out.take().is_some();
                        held.replace_from(i64::MIN, &rows)
                    } else {
                        read.moved |= rows.newest() > held.newest();
                        held.read_back(&rows)
                    };
                    let reach = read.asked.map(|(from, _)| from);
                    moved |= std::mem::replace(&mut read.reach, reach) != reach;
                    if moved {
                        // Older rows restate a sum: an alert on a reader re-baselines.
                        inst.reloads = inst.reloads.wrapping_add(1);
                        inst.generation += 1;
                    }
                }
                Some(Err(refused)) => {
                    log::warn!("indicators: {key:?}: {}", refused.why);
                    said = read.reach.is_none();
                    read.refusals += u32::from(!said);
                    read.back.again = Some(now + reread(read.refusals));
                    read.refused = Some(refused);
                }
                None => {}
            }
            if let (Some(reader), Some((first, last))) = (&self.read_products, span) {
                let ask = |newest: Option<i64>, from: i64| {
                    let columns =
                        product_schema(product, &words).map_or_else(Vec::new, |s| served(&s));
                    let (tx, rx) = std::sync::mpsc::channel();
                    let (reader, item) = (reader.clone(), key.series.symbol.clone());
                    let words = words.clone();
                    std::thread::spawn(move || {
                        let read = (&item, product, &words);
                        let _ =
                            tx.send(ProductRows::read_on(&reader, read, &columns, newest, from));
                    });
                    Reading {
                        out: Some(rx),
                        again: None,
                    }
                };
                if let Some(from) = read.owes(first, last, now) {
                    let newest = read.reach.and(held.newest());
                    let same = newest.is_none() && read.reach.is_none_or(|reach| reach == from);
                    if same && read.on.out.is_none() {
                        // With no row held, the read on would ask the same.
                        (read.moved, read.at, read.on.again) = (false, Some(last), None);
                    }
                    read.refused.take_if(|refused| refused.for_good);
                    read.back = ask(None, from);
                    read.asked = Some((from, last));
                    said |= read.reach.is_none();
                }
                if let Some(reach) = read.reach
                    && read.on.out.is_none()
                    && (read.prompted(last) || read.on.due(now))
                {
                    read.on = ask(held.newest(), reach);
                    (read.moved, read.at) = (false, Some(last));
                }
            }
            if said {
                reworded.push(key);
            }
        }
        // Their sinks are told what their readers now wait on, no row moving.
        for (key, inst) in &mut self.instances {
            if reworded.iter().any(|product| key.reads(product)) {
                inst.changed(i64::MIN);
            }
        }
    }

    /// What the next pass computes for alerts; replaces the last list.
    pub fn set_watched(&mut self, watched: Vec<Watched>) {
        self.watched = watched;
    }

    /// Each Desk's bindings for its alerts' plot sources; replaces the last.
    pub fn set_bindings(&mut self, bindings: HashMap<DeskId, Vec<DeskBinding>>) {
        self.bindings = bindings;
    }

    /// The slot's `plot` column, oldest first, and whether its last row is a
    /// forming bar's; `None` until it has rows; `Err` why it computes nothing
    /// (no such indicator, no such plot, its fault).
    #[must_use]
    pub fn watched(
        &self,
        watch: uuid::Uuid,
        slot: u8,
        plot: &str,
    ) -> Option<Result<(&[f64], bool), String>> {
        let key = match self.slots.get(&(watch, slot))? {
            Ok(key) => key,
            Err(why) => return Some(Err(why.clone())),
        };
        let inst = self.instances.get(key)?;
        let fault = (inst.fault.clone())
            .or_else(|| self.upstream_fault(key))
            .or_else(|| self.waits(key));
        if let Some(fault) = fault {
            return Some(Err(fault.to_string()));
        }
        let Some(at) = inst.recipe.plot(plot) else {
            return Some(Err(format!("no plot {plot}")));
        };
        let column = inst.cols.get(at).filter(|c| !c.is_empty())?;
        Some(Ok((column.as_slice(), inst.dirty)))
    }

    /// A digest of every reload that rewrote rows under `watch`'s operands,
    /// their upstreams too (a calc's other timeframe, a script's `data`
    /// series), and of each instance's identity (one rebuilt off another
    /// source): a change since its last poll is history re-read, not a live
    /// move.
    #[must_use]
    pub fn reloads(&self, watch: uuid::Uuid) -> u64 {
        let mut seen = HashSet::new();
        let mut digest = 0u64;
        let mut stack: Vec<&Key> = (0..3u8)
            .filter_map(|slot| self.slots.get(&(watch, slot))?.as_ref().ok())
            .collect();
        while let Some(key) = stack.pop() {
            if !seen.insert(key) {
                continue;
            }
            let Some(inst) = self.instances.get(key) else {
                continue;
            };
            let one = inst.born.rotate_left(32) ^ inst.reloads;
            digest = digest.wrapping_mul(0x0000_0100_0000_01B3).wrapping_add(one);
            stack.extend(&inst.upstreams);
        }
        digest
    }

    /// Applies a message addressed to one of the store's own listeners; false
    /// for any other.
    pub fn hear(&mut self, msg: &DataMessage) -> bool {
        let Some(id) = msg.request_id() else {
            return false;
        };
        let Some(series) = self
            .held
            .iter()
            .find(|(_, held)| held.handle.request_id() == id)
            .map(|(series, _)| series.clone())
        else {
            return false;
        };
        let mut held = self.held.remove(&series).expect("found above");
        let was_loaded = held.loaded;
        held.apply(msg, &series);
        if held.loaded
            && let Some(event) = Event::of(msg, was_loaded)
        {
            let engine = &held.engine;
            self.event(&series, &event, engine.bars(), !engine.last_bar_is_closed());
        }
        self.held.insert(series, held);
        true
    }

    /// The bars an instance on `series` computes from, and whether the last
    /// is forming: the live pane on it whose first bar is earliest, else the
    /// series' holder once loaded.
    fn bars_on<'a>(
        &'a self,
        series: &SubscriptionKey,
        panes: &[Pane<'a>],
    ) -> Option<(&'a [OHLCV], bool)> {
        let on = panes
            .iter()
            .filter(|p| p.live && p.series == *series && !p.engine.bars().is_empty())
            .map(|p| p.engine);
        let engine = earliest(on).or_else(|| {
            self.held
                .get(series)
                .filter(|h| h.loaded)
                .map(|h| &h.engine)
        })?;
        Some((engine.bars(), !engine.last_bar_is_closed()))
    }

    /// Each watched slot's instance, made where missing and marked read: a
    /// key a pane binding holds is that very instance. Answers the events
    /// the slots read.
    fn resolve_watched(
        &mut self,
        panes: &[Pane<'_>],
        now: Instant,
    ) -> Vec<(Subject, anchor::Event)> {
        let watched = std::mem::take(&mut self.watched);
        self.slots.clear();
        let mut events = Vec::new();
        for w in &watched {
            let made = self.watched_key(w).and_then(|(key, recipe, fault, ups)| {
                for (key, recipe, fault) in ups.into_iter().chain([(key.clone(), recipe, fault)]) {
                    events.extend(
                        wants(&recipe)
                            .into_iter()
                            .map(|e| (w.series.symbol.clone(), e)),
                    );
                    self.ensure(&key, &recipe, fault, panes, now)?;
                }
                Ok(key)
            });
            self.slots.insert((w.watch, w.slot), made);
        }
        self.watched = watched;
        events
    }

    /// `w`'s definition over its params, keyed as a pane binding of it on
    /// its series is, and why it computes nothing; and the plot sources it
    /// reads, upstream first ([`Self::placed`]).
    /// A product's column is a [`Keyed::Pick`] over the `Keyed::Product` a
    /// script's `data.product` entry of that product and words on that series
    /// reads: one instance.
    fn watched_key(&self, w: &Watched) -> Result<(Key, Recipe, Option<Fault>, Vec<Made>), String> {
        let (definition, params) = match &w.reads {
            Reads::Plot { definition, params } => (definition, params),
            Reads::Product(column) => {
                let (picked, words) = product_column(column)?;
                let keyed = Keyed::Pick {
                    column: column.column.clone(),
                };
                let resolved = Resolved {
                    keyed: keyed.clone(),
                    sources: Vec::new(),
                    recipe: Recipe::Pick(picked),
                    word: String::new(),
                    words: Vec::new(),
                    data: Vec::new(),
                    products: vec![(
                        Keyed::Product {
                            product: column.name.clone(),
                            words,
                        },
                        None,
                    )],
                    fault: None,
                    calc: None,
                    closes: true,
                    offset: 0,
                    origin: None,
                    style: settings::Style::default(),
                    raw: keyed,
                };
                let (key, recipe, fault) = resolved.on(&w.series, None);
                return Ok((key, recipe, fault, Vec::new()));
            }
        };
        let mut ups = Vec::new();
        let (key, recipe, fault, _) =
            self.placed(w, definition, params, &mut ups, &mut Vec::new())?;
        Ok((key, recipe, fault, ups))
    }

    /// `definition` over `params` on `w`'s series, keyed as a pane binding of
    /// it there is, with its look. A plot source names a binding on a chart
    /// of `w`'s Desk on that series, shown or not ([`DeskBinding`]): it is
    /// resolved the same way and pushed onto `ups`; `path` the bindings
    /// being resolved.
    fn placed(
        &self,
        w: &Watched,
        definition: &str,
        params: &Value,
        ups: &mut Vec<Made>,
        path: &mut Vec<ObjectId>,
    ) -> Result<(Key, Recipe, Option<Fault>, Look), String> {
        let what = match self.host.resolve(Some(w.desk), definition) {
            Ok(Found::Def(def)) => What::Def(def),
            Ok(Found::Script(desk, version)) => What::Script(desk, version),
            Ok(Found::Layer(_)) => return Err(format!("{definition} is a layer: it has no plot")),
            Err(missing) => return Err(missing.why(definition)),
        };
        let (resolved, look) = self.described(&what, params, &w.series, |binding, plot| {
            self.placed_plot(w, binding, plot, ups, path)
        });
        let (key, recipe, fault) = resolved.on(&w.series, None);
        Ok((key, recipe, fault, look))
    }

    /// Plot `plot` of the binding `binding` names on `w`'s Desk, resolved
    /// first ([`Self::placed`]): its key, the plot's column and its legend
    /// word.
    fn placed_plot(
        &self,
        w: &Watched,
        binding: &str,
        plot: &str,
        ups: &mut Vec<Made>,
        path: &mut Vec<ObjectId>,
    ) -> Result<(Key, usize, String), String> {
        let b = uuid::Uuid::parse_str(binding)
            .ok()
            .and_then(|u| {
                self.bindings
                    .get(&w.desk)?
                    .iter()
                    .find(|b| b.id == ObjectId(u) && b.series == w.series)
            })
            .ok_or_else(|| {
                format!(
                    "source: no indicator {binding} on a {} {} chart",
                    w.series.symbol, w.series.timeframe
                )
            })?;
        if path.contains(&b.id) {
            return Err(CYCLE.into());
        }
        path.push(b.id);
        let made = self.placed(w, &b.definition, &b.params, ups, path);
        path.pop();
        let (key, recipe, fault, look) = made?;
        // As a pane's source: one refused, one whose `make` refuses, one
        // inert since a throw leaves its reader nothing to read.
        let fault = match (fault, self.instances.get(&key)) {
            (Some(cycle), _) if cycle.message == CYCLE => return Err(CYCLE.into()),
            (Some(fault), _) => Some(fault),
            (None, Some(inst)) => inst.fault.clone(),
            (None, None) => recipe.refusal().map(Fault::from),
        }
        .or_else(|| self.upstream_fault(&key));
        if let Some(fault) = fault {
            return Err(unsourced(&look.name, &fault));
        }
        let outputs = &look.outputs;
        let output = outputs
            .iter()
            .position(|o| o.name == plot)
            .ok_or_else(|| format!("source: {} has no plot {plot}", look.name))?;
        let word = format!("{}: {}", look.name, outputs[output].title);
        ups.push((key.clone(), recipe, None));
        Ok((key, output, word))
    }

    /// `key`'s instance, made where missing over [`Self::bars_on`], and
    /// marked read at `now`; its [`Self::ensure_sources`] first. `Err` a
    /// native whose `make` refuses.
    fn ensure(
        &mut self,
        key: &Key,
        recipe: &Recipe,
        fault: Option<Fault>,
        panes: &[Pane<'_>],
        now: Instant,
    ) -> Result<(), String> {
        self.ensure_sources(key, recipe, panes, now)?;
        // A fault that moved (waiting on corporate actions, then refused)
        // remakes the instance, as a pane binding's does.
        if self
            .instances
            .get(key)
            .is_none_or(|inst| fault.is_some() && inst.fault != fault)
        {
            let inst = Self::instance(key, recipe.clone(), fault)?;
            self.instances.insert(key.clone(), inst);
            if let Some((bars, forming)) = self.bars_on(&key.series, panes) {
                let bars = bars.to_vec();
                let (bars, ends) = self.classified(&key.series, &bars);
                self.recompute(key, &bars, &ends, forming);
            }
        }
        self.instances.get_mut(key).expect("held or made").seen = now;
        Ok(())
    }

    /// The upstreams of `key` no pane binding holds, [`Self::ensure`]d: a
    /// projection's, and a script's `data` series and products.
    fn ensure_sources(
        &mut self,
        key: &Key,
        recipe: &Recipe,
        panes: &[Pane<'_>],
        now: Instant,
    ) -> Result<(), String> {
        if let Recipe::Projected(up, _) = recipe {
            self.ensure(&key.sources[0], up, None, panes, now)?;
        }
        for up in key.sources.iter().filter(|up| up.keyed == Keyed::Bars) {
            self.ensure(up, &Recipe::Bars, None, panes, now)?;
        }
        for up in (key.sources.iter()).filter(|up| matches!(up.keyed, Keyed::Product { .. })) {
            self.ensure(up, &Recipe::Product(Arc::default()), None, panes, now)?;
        }
        Ok(())
    }

    /// A new instance on `key`, reading its sources.
    fn instance(key: &Key, recipe: Recipe, fault: Option<Fault>) -> Result<Instance, String> {
        let mut inst = Instance::new(recipe, fault)?;
        inst.upstreams = key.sources.clone();
        inst.depth = key.depth();
        inst.start = key.origin;
        Ok(inst)
    }

    /// The fault of a projection's upstream: its copy has nothing to copy.
    fn upstream_fault(&self, key: &Key) -> Option<Fault> {
        match key.keyed {
            Keyed::Projected { .. } => self.instances.get(&key.sources[0])?.fault.clone(),
            _ => None,
        }
    }

    /// `bars` on `series` with their session fields and corporate events,
    /// and when each closes.
    fn classified(&mut self, series: &SubscriptionKey, bars: &[OHLCV]) -> (Vec<Bar>, Vec<i64>) {
        let sessions = self.sessions.of(&series.symbol, series.session);
        let mut bars = bars_of(sessions, series.timeframe.seconds(), bars);
        self.clock.lap(PassStage::Bars);
        let ends = ends_of(sessions, series, &bars);
        for read in [EventRead::Actions, EventRead::Earnings] {
            if let Some(actions) = self.actions.get(&(series.symbol.clone(), read)) {
                actions.mark(&mut bars, &ends);
            }
        }
        self.clock.lap(PassStage::Ends);
        (bars, ends)
    }

    /// `key`'s instance, unless faulted, recomputed over `bars` from its
    /// [`Self::start`], read by [`Self::feeds`].
    fn recompute(&mut self, key: &Key, bars: &[Bar], ends: &[i64], forming: bool) {
        let inst = &self.instances[key];
        if inst.fault.is_some() || self.unread(&inst.upstreams) {
            return;
        }
        let start = self.start(key);
        let at = start.map_or(0, |start| bars.partition_point(|b| b.time < start));
        let (bars, ends) = (&bars[at..], &ends[at..]);
        let mut closes = extended_closes(&inst.upstreams, &key.series);
        let feeds = self.feeds(
            &inst.recipe,
            &inst.upstreams,
            bars,
            ends,
            forming,
            &mut closes,
        );
        let gens = self.generations(&inst.upstreams);
        let info = syminfo(&key.series, bars.last().map(|b| b.close));
        self.clock.lap(PassStage::Feeds);
        let inst = self.instances.get_mut(key).expect("held");
        inst.start = start;
        inst.recompute(bars, forming, &feeds, ends, &gens, &info);
        self.copy_drawings(key);
        self.clock.lap(PassStage::Advance);
        self.clock.recomputed(bars.len());
    }

    /// A `calc` copy's drawings: its upstream's, [`placed`] on its bars.
    fn copy_drawings(&mut self, key: &Key) {
        let Some(up) = key.sources.first() else {
            return;
        };
        let drawings = self.instances.get(up).and_then(|up| up.drawings.clone());
        let inst = self.instances.get_mut(key).expect("held");
        if matches!(inst.compute, Compute::Copy) {
            let drawings = drawings.map(|d| placed(&d, &inst.times));
            if drawings != inst.drawings {
                inst.drawings = drawings;
                if let Some(&last) = inst.times.last() {
                    inst.changed(last);
                }
            }
        }
    }

    /// What an advance on `series` records of `inst`'s upstreams'
    /// generations: the current one for an upstream on `series`, which this
    /// event fed first, else the one it last recomputed from, so its own bars
    /// never hide another series' close from [`Self::settle`].
    fn heard(&self, series: &SubscriptionKey, inst: &Instance) -> Vec<u64> {
        let current = self.generations(&inst.upstreams);
        inst.upstreams
            .iter()
            .zip(current)
            .enumerate()
            .map(|(i, (up, now))| {
                if up.series == *series {
                    now
                } else {
                    inst.generations.get(i).copied().unwrap_or(0)
                }
            })
            .collect()
    }

    /// Whether a product of `upstreams` has had no read answer: a reader of it computes
    /// nothing, never a value over no rows, and records no generation, so it is asked again.
    fn unread(&self, upstreams: &[Key]) -> bool {
        (upstreams.iter())
            .filter(|up| matches!(up.keyed, Keyed::Product { .. }))
            .any(|up| (self.products.get(up)).is_none_or(|read| read.reach.is_none()))
    }

    /// The second `key`'s rows start at: the later of its origin and how far back each product
    /// it reads has been read.
    fn start(&self, key: &Key) -> Option<i64> {
        (key.sources.iter())
            .filter_map(|up| self.products.get(up)?.reach)
            .chain(key.origin)
            .max()
    }

    /// Why `key`, holding no row, computes nothing yet: a product it reads, itself or through a
    /// source, that no read has answered ([`ProductRead::unanswered`]).
    fn waits(&self, key: &Key) -> Option<Fault> {
        let drawn = |key: &Key| (self.instances.get(key)).is_some_and(|i| !i.times.is_empty());
        (key.sources.iter()).find_map(|up| match &up.keyed {
            Keyed::Product { product, .. } if !drawn(key) => {
                self.products.get(up)?.unanswered(product)
            }
            _ => self.waits(up),
        })
    }

    /// Each upstream's `generation`, 0 for one gone.
    fn generations(&self, upstreams: &[Key]) -> Vec<u64> {
        upstreams
            .iter()
            .map(|up| self.instances.get(up).map_or(0, |up| up.generation))
            .collect()
    }

    /// What a step on `recipe` reads at `bar`, closing at `end`, after
    /// `before` (the instance's last closed bar's session date and feed row,
    /// `None` on its first) and its last closed bar's end `prev_end`, `closes`
    /// its [`extended_closes`]: its source
    /// field; its upstream's row at the bar's time ([`Src::Up`]), `NaN` where
    /// it has none (or no upstream: a faulted key keeps its recipe, not its
    /// sources); for
    /// a projection, its upstream's newest closed row ending by `end`
    /// ([`closed_by`]), values then slots then that row's time, `NaN`s before
    /// the first: with `calc_closes` on, values and slots `NaN` unless the row
    /// is newer than `before`'s; off, on a `forming` bar, its upstream's
    /// forming row begun by then; a script's feeds; nothing for a column or
    /// bars.
    #[allow(clippy::too_many_arguments)]
    fn feed(
        &self,
        recipe: &Recipe,
        upstreams: &[Key],
        bar: &Bar,
        end: i64,
        forming: bool,
        before: Option<(f64, &[f64])>,
        prev_end: Option<i64>,
        closes: &mut [Option<Sessions>],
    ) -> Vec<f64> {
        let mut closed = |dep: usize, up: &Instance, by: i64| {
            let tf = upstreams[dep].series.timeframe;
            closed_by(up, tf, by, closes.get_mut(dep).and_then(Option::as_mut))
        };
        let up = |dep: usize| upstreams.get(dep).and_then(|up| self.instances.get(up));
        let src = |src: &Src, closed: &mut dyn FnMut(usize, &Instance, i64) -> Option<usize>| {
            match *src {
                Src::Field(source) => source.of(bar),
                Src::Up {
                    dep,
                    output,
                    by_end,
                } => up(dep)
                    .and_then(|up| {
                        let last = up.times.len().wrapping_sub(1);
                        let at = if by_end && forming && up.dirty && up.times[last] >= bar.time {
                            last
                        } else if by_end {
                            closed(dep, up, end)?
                        } else {
                            up.times.binary_search(&bar.time).ok()?
                        };
                        up.cols.get(output)?.get(at).copied()
                    })
                    .unwrap_or(f64::NAN),
            }
        };
        match recipe {
            Recipe::Def(def, params, s, reads) => {
                let width = recipe.width();
                let (mut row, mut pooled) = (Vec::with_capacity(width), Vec::new());
                row.push(src(s, &mut closed));
                // The bar before on its date read the same daily bar.
                let same_day = before
                    .filter(|b| def.daily == Daily::Prior && b.0 == bar.date)
                    .and_then(|(_, b)| {
                        let n = *b.get(1)? as usize * DAILY;
                        Some((b[1], b.get(width..width + n)?))
                    });
                if let Some((count, days)) = same_day {
                    row.push(count);
                    pooled.extend_from_slice(days);
                } else if def.reads_daily(params) {
                    // Its daily bars, as a `data` entry's: their count, then
                    // each beyond the recipe's width. `Based`: those closed by
                    // the bar's end and not by the last closed bar's. `Prior`:
                    // the header's previous close's, the trading day before
                    // the bar's ([`taji_trading::quotes::day_before`]), once
                    // closed.
                    let dep = upstreams.iter().position(|k| k.keyed == Keyed::Bars);
                    let fresh = dep.and_then(|d| {
                        let up = up(d)?;
                        let to = closed(d, up, end)? + 1;
                        if def.daily == Daily::Prior {
                            let prior = day_before(&upstreams[d].series.symbol, bar.date)?;
                            let at = up.cols[DAILY - 2][..to]
                                .iter()
                                .rposition(|&date| date == prior)?;
                            return Some((up, at..at + 1));
                        }
                        let from = prev_end
                            .and_then(|prev| closed(d, up, prev))
                            .map_or(0, |i| i + 1);
                        Some((up, from..to.max(from)))
                    });
                    row.push(fresh.as_ref().map_or(0, |(_, r)| r.len()) as f64);
                    if let Some((up, rows)) = fresh {
                        for i in rows {
                            pooled.push(up.times[i] as f64);
                            pooled.extend(up.cols[..DAILY - 1].iter().map(|col| col[i]));
                        }
                    }
                }
                let mut held = Vec::new();
                for read in reads.iter() {
                    let rows = up(read.dep).and_then(|up| match &up.recipe {
                        Recipe::Product(rows) => Some(&**rows),
                        _ => None,
                    });
                    let was = before.and_then(|b| b.1.get(row.len() + 2)).copied();
                    held.clear();
                    product_cells(rows, false, bar.time, end, was, &mut row, &mut held);
                    read.cut(&held, &mut pooled);
                }
                row.extend(pooled);
                row
            }
            Recipe::Projected(inner, wait) => {
                let mut row = vec![f64::NAN; recipe.width()];
                let Some(up) = up(0) else {
                    return row;
                };
                let last = up.times.len().wrapping_sub(1);
                let at = if up.dirty && !wait && forming && up.times[last] <= bar.time {
                    Some(last)
                } else {
                    closed(0, up, end)
                };
                let Some(at) = at else {
                    return row;
                };
                let time = up.times[at] as f64;
                row[inner.outputs() + inner.paints()] = time;
                let seen = before
                    .and_then(|b| b.1.last())
                    .is_some_and(|t| t.to_bits() == time.to_bits());
                if !(*wait && seen) {
                    for (v, col) in row.iter_mut().zip(up.cols.iter().chain(&up.paints)) {
                        *v = col[at];
                    }
                }
                row
            }
            Recipe::Script { feeds, .. } => {
                let mut row = Vec::with_capacity(recipe.width());
                // The pool: every intrabar, then each product's rows.
                let (mut tail, mut pooled) = (Vec::new(), Vec::new());
                for fed in feeds {
                    match fed {
                        Fed::Src(s) => row.push(src(s, &mut closed)),
                        Fed::Bars {
                            dep,
                            depth,
                            finer: true,
                            ..
                        } => {
                            let held = up(*dep).map(|up| (up, intrabars(up, bar, end, INTRABARS)));
                            let n = held.as_ref().map_or(0, |(_, r)| r.len());
                            bars_row(&mut row, *depth, |_| None, false, None, false, Some(n));
                            if let Some((up, r)) = held {
                                for i in r {
                                    tail.push(up.times[i] as f64);
                                    tail.extend(up.cols[..5].iter().map(|c| c[i]));
                                }
                            }
                        }
                        Fed::Anchor(period) => {
                            let starts = anchor::starts(*period, before.map(|b| b.0), bar);
                            row.push(f64::from(u8::from(starts)));
                            row.push(anchor::period_of(*period, bar.date).unwrap_or(f64::NAN));
                        }
                        Fed::Since(at) => {
                            let held = before.and_then(|b| b.1.get(row.len() + 1)).copied();
                            let (starts, start) = anchor::since(*at, held, bar.time);
                            row.push(f64::from(u8::from(starts)));
                            row.push(start);
                        }
                        Fed::Bars {
                            dep,
                            depth,
                            open,
                            nests,
                            finer: false,
                        } => {
                            let by = if *open { bar.time } else { end };
                            let newest = up(*dep).and_then(|up| Some((up, closed(*dep, up, by)?)));
                            let at = |k: usize| {
                                let (up, i) = newest?;
                                let i = i.checked_sub(k)?;
                                Some(std::array::from_fn(|j| match j {
                                    0 => up.times[i] as f64,
                                    _ => up.cols[j - 1][i],
                                }))
                            };
                            let changed = at(0).is_some_and(|last: [f64; 6]| {
                                before
                                    .and_then(|b| b.1.get(row.len()))
                                    .is_none_or(|t| t.to_bits() != last[0].to_bits())
                            });
                            let f = row.len() + bars_width(*depth) - 8;
                            let forming = upstreams
                                .get(*dep)
                                .filter(|_| *nests)
                                .and_then(|up| opened_in(&up.series, bar))
                                .map(|t| {
                                    let t = t as f64;
                                    // The previous closed bar's fold, when it is of the same bar.
                                    let prior = before
                                        .and_then(|b| b.1.get(f..f + 6))
                                        .filter(|p| p[0].to_bits() == t.to_bits());
                                    fold(prior, t, bar)
                                });
                            bars_row(&mut row, *depth, at, changed, forming, *nests, None);
                        }
                        Fed::Events { event, dated } => {
                            let (start, k) = (row.len(), event_fields(*event).len());
                            // A dividend or split is announced ahead and
                            // trades ex at its date's open, as the anchor marks
                            // it; an earnings report is out when it is knowable.
                            let last = last_date(end).and_then(|day| {
                                let dated = &dated[..dated.partition_point(|d| d.date <= day)];
                                dated.iter().rev().find(|d| {
                                    *event != anchor::Event::Earnings || d.knowable <= end
                                })
                            });
                            match last {
                                Some(d) => {
                                    row.push(d.date);
                                    row.extend(&d.values[..k]);
                                }
                                None => row.extend(std::iter::repeat_n(f64::NAN, k + 1)),
                            }
                            let changed = last.is_some()
                                && before.and_then(|b| b.1.get(start..=start + k)).is_none_or(
                                    |was| {
                                        was.iter()
                                            .zip(&row[start..])
                                            .any(|(a, b)| a.to_bits() != b.to_bits())
                                    },
                                );
                            row.push(f64::from(u8::from(changed)));
                        }
                        Fed::Product { dep, open, .. } => {
                            let rows = up(*dep).and_then(|up| match &up.recipe {
                                Recipe::Product(rows) => Some(rows),
                                _ => None,
                            });
                            let was = before.and_then(|b| b.1.get(row.len() + 2)).copied();
                            let rows = rows.map(|r| &**r);
                            product_cells(rows, *open, bar.time, end, was, &mut row, &mut pooled);
                        }
                    }
                }
                row.extend(tail);
                row.extend(pooled);
                row
            }
            Recipe::Pick(read) => {
                let rows = up(read.dep).and_then(|up| match &up.recipe {
                    Recipe::Product(rows) => Some(&**rows),
                    _ => None,
                });
                vec![read.one(rows.and_then(|rows| rows.as_of(end)))]
            }
            Recipe::Released(_) | Recipe::Bars | Recipe::Held | Recipe::Product(_) => Vec::new(),
        }
    }

    /// [`Self::feed`] over `bars`, as columns: every bar but a forming tail
    /// (`tail_forming`) is closed, so each reads its previous one as `before`.
    /// The bars' intrabars, if any, are one more column.
    fn feeds(
        &self,
        recipe: &Recipe,
        upstreams: &[Key],
        bars: &[Bar],
        ends: &[i64],
        tail_forming: bool,
        closes: &mut [Option<Sessions>],
    ) -> Vec<Vec<f64>> {
        if let Some(cols) = fields(recipe, bars) {
            return cols;
        }
        let mut rows: Vec<Vec<f64>> = Vec::with_capacity(bars.len());
        for (i, (b, &end)) in bars.iter().zip(ends).enumerate() {
            let before = i.checked_sub(1).map(|p| (bars[p].date, rows[p].as_slice()));
            let prev_end = i.checked_sub(1).map(|p| ends[p]);
            let forming = tail_forming && i + 1 == bars.len();
            let row = self.feed(recipe, upstreams, b, end, forming, before, prev_end, closes);
            rows.push(row);
        }
        let width = recipe.width();
        let mut cols: Vec<Vec<f64>> = (0..width)
            .map(|j| rows.iter().map(|row| row[j]).collect())
            .collect();
        let pool: Vec<f64> = rows.iter().flat_map(|row| &row[width..]).copied().collect();
        if !pool.is_empty() {
            cols.push(pool);
        }
        cols
    }

    /// Whether `key`'s recompute must carry over to the next turn: either an
    /// upstream is still pending or a custom script ran past `script_budget`.
    fn defer_recompute(&self, key: &Key, ran_script: bool, script_spent: Duration) -> (bool, bool) {
        let inst = &self.instances[key];
        let is_script = matches!(inst.compute, Compute::Script(_)) && inst.fault.is_none();
        let upstream_pending = inst
            .upstreams
            .iter()
            .any(|up| self.pending_recomputes.contains(up));
        let defer =
            upstream_pending || (is_script && ran_script && script_spent >= self.script_budget);
        (defer, is_script)
    }

    /// Every live instance read at `now` whose upstream moved since it last
    /// computed (a close or reload on another series, a holder's load) or whose
    /// recompute carried over from an earlier turn, recomputed in full from its
    /// series' bars, upstreams first.
    fn settle(
        &mut self,
        panes: &[Pane<'_>],
        now: Instant,
        script_spent: &mut Duration,
        ran_script: &mut bool,
    ) {
        let mut keys: Vec<Key> = self
            .instances
            .iter()
            .filter(|(key, inst)| {
                inst.seen == now
                    && key.frozen.is_none()
                    && inst.fault.is_none()
                    && (!inst.upstreams.is_empty() || self.pending_recomputes.contains(*key))
            })
            .map(|(key, _)| key.clone())
            .collect();
        keys.sort_by_key(|key| self.instances[key].depth);
        for key in keys {
            let inst = &self.instances[&key];
            if !self.pending_recomputes.contains(&key)
                && self.generations(&inst.upstreams) == inst.generations
            {
                continue;
            }
            let (defer, is_script) = self.defer_recompute(&key, *ran_script, *script_spent);
            if defer {
                self.pending_recomputes.insert(key);
                continue;
            }
            let Some((bars, forming)) = self.bars_on(&key.series, panes) else {
                continue;
            };
            let bars = bars.to_vec();
            self.pending_recomputes.remove(&key);
            self.clock.lap(PassStage::Settle);
            let (bars, ends) = self.classified(&key.series, &bars);
            let started = is_script.then(Instant::now);
            self.recompute(&key, &bars, &ends, forming);
            if let Some(started) = started {
                *script_spent += started.elapsed();
                *ran_script = true;
            }
        }
        self.clock.lap(PassStage::Settle);
    }

    /// A listener on every series an instance read at `now` is on that no
    /// live pane carries, and none on any other; a product's rows are read,
    /// not its series' bars.
    fn hold(&mut self, panes: &[Pane<'_>], now: Instant) {
        let Some(subscriber) = &self.subscriber else {
            return;
        };
        let wanted: HashSet<&SubscriptionKey> = self
            .instances
            .iter()
            .filter(|(key, inst)| {
                inst.seen == now
                    && key.frozen.is_none()
                    && !matches!(key.keyed, Keyed::Product { .. })
                    && !panes.iter().any(|p| p.live && p.series == key.series)
            })
            .map(|(key, _)| &key.series)
            .collect();
        self.held.retain(|series, _| wanted.contains(series));
        let now = taji_types::clock::now();
        for series in wanted {
            if self.held.contains_key(series) {
                continue;
            }
            let sessions = self
                .instances
                .keys()
                .filter(|key| key.series == *series)
                .filter_map(|key| match &key.keyed {
                    Keyed::Indicator { definition, .. } => self.host.def(definition),
                    _ => None,
                })
                .map(|def| def.min_sessions)
                .max()
                .unwrap_or(0);
            let from = reach(series, sessions, now);
            self.held.insert(
                series.clone(),
                Held {
                    handle: subscriber.subscribe_to(
                        series.clone(),
                        from,
                        crate::data::Paint {
                            visible: 0,
                            warm: sessions,
                        },
                        crate::data::Sink::Main,
                    ),
                    engine: ChartEngine::new(1.0, 1.0),
                    loaded: false,
                    pending: Vec::new(),
                    asking: false,
                    ended: false,
                },
            );
        }
        self.reach_held(panes);
    }

    /// Each holder read past where a panned live pane looks, a viewport past it:
    /// its first load reaches only its own size, and an instance on it draws on
    /// that pane.
    fn reach_held(&mut self, panes: &[Pane<'_>]) {
        let Some(subscriber) = &self.subscriber else {
            return;
        };
        let looks = panes
            .iter()
            .filter(|p| p.live && !p.engine.auto_anchored_to_latest())
            .filter_map(|p| {
                let (left, right) = p.engine.viewport().visible_time_range();
                let back = (left - (right - left)).max(0.0) as usize;
                p.engine.bars().get(back).map(|bar| bar.time)
            })
            .min();
        let Some(looks) = looks else {
            return;
        };
        for (series, held) in &mut self.held {
            let short = held
                .engine
                .bars()
                .first()
                .is_some_and(|bar| bar.time > looks);
            if held.loaded && short && !held.asking && !held.ended {
                let count = crate::data::Paint::default().shown();
                let asker = held.handle.request_id();
                subscriber.load_deep_history(series, asker, Some(looks), count, None);
                held.asking = true;
            }
        }
    }

    #[cfg(test)]
    fn held_asking(&self, series: &SubscriptionKey) -> bool {
        self.held.get(series).is_some_and(|h| h.asking)
    }

    #[cfg(test)]
    fn held_request(&self, series: &SubscriptionKey) -> Option<u64> {
        self.held.get(series).map(|h| h.handle.request_id())
    }

    /// `event` on `series`, after its recipient's engine applied it; `bars`
    /// are the loaded live pane's on `series` whose first bar is earliest.
    pub fn event(
        &mut self,
        series: &SubscriptionKey,
        event: &Event,
        bars: &[OHLCV],
        tail_forming: bool,
    ) {
        let snapshots: Vec<(Bar, i64, bool)> = match event {
            Event::Reload => Vec::new(),
            Event::Bars(snapshots) => {
                let bars: Vec<OHLCV> = snapshots.iter().map(|(o, _)| *o).collect();
                let (bars, ends) = self.classified(series, &bars);
                bars.into_iter()
                    .zip(ends)
                    .zip(snapshots)
                    .map(|((b, end), (_, closed))| (b, end, *closed))
                    .collect()
            }
        };
        let mut keys: Vec<Key> = self
            .instances
            .keys()
            .filter(|key| key.series == *series && key.frozen.is_none())
            .cloned()
            .collect();
        keys.sort_by_key(|key| self.instances[key].depth);
        // Snapshot by snapshot, upstreams first, so a reader's feed is its
        // upstream's row for the same bar; one whose upstream goes stale
        // recomputes after it.
        let mut stale: HashSet<Key> = match event {
            Event::Reload => keys.iter().cloned().collect(),
            Event::Bars(_) => keys
                .iter()
                .filter(|key| self.pending_recomputes.contains(*key))
                .cloned()
                .collect(),
        };
        let mut closes: Vec<_> = keys
            .iter()
            .map(|key| extended_closes(&self.instances[key].upstreams, series))
            .collect();
        for (bar, end, closed) in &snapshots {
            for (k, key) in keys.iter().enumerate() {
                if stale.contains(key) {
                    continue;
                }
                let inst = &self.instances[key];
                if inst.upstreams.iter().any(|up| stale.contains(up))
                    || self.unread(&inst.upstreams)
                {
                    stale.insert(key.clone());
                    continue;
                }
                if inst.dirty && inst.times.last().is_some_and(|&t| bar.time > t) {
                    // Implicitly close the held forming bar with a freshly built
                    // `forming = false` feed so closed-only feeds (e.g. `calc`)
                    // match a full recompute.
                    let (Some(forming_bar), Some(&forming_end)) = (inst.last_bar, inst.ends.last())
                    else {
                        stale.insert(key.clone());
                        continue;
                    };
                    let before = inst.before.as_ref().map(|(d, f)| (*d, f.as_slice()));
                    let prev_end = inst.ends[..inst.times.len() - 1].last().copied();
                    let closing_feed = self.feed(
                        &inst.recipe,
                        &inst.upstreams,
                        &forming_bar,
                        forming_end,
                        false,
                        before,
                        prev_end,
                        &mut closes[k],
                    );
                    let closing_gens = self.heard(series, inst);
                    let inst = self.instances.get_mut(key).expect("listed above");
                    if inst
                        .advance(
                            &forming_bar,
                            true,
                            &closing_feed,
                            forming_end,
                            &closing_gens,
                        )
                        .is_err()
                    {
                        stale.insert(key.clone());
                        continue;
                    }
                }
                let inst = &self.instances[key];
                let before = inst.before.as_ref().map(|(d, f)| (*d, f.as_slice()));
                let prev_end = inst.ends[..inst.times.len() - usize::from(inst.dirty)]
                    .last()
                    .copied();
                let feed = self.feed(
                    &inst.recipe,
                    &inst.upstreams,
                    bar,
                    *end,
                    !*closed,
                    before,
                    prev_end,
                    &mut closes[k],
                );
                let gens = self.heard(series, inst);
                let inst = self.instances.get_mut(key).expect("listed above");
                if inst.advance(bar, *closed, &feed, *end, &gens).is_err() {
                    stale.insert(key.clone());
                }
            }
        }
        for key in keys.iter().filter(|key| !stale.contains(*key)) {
            if let Some(inst) = self.instances.get_mut(key) {
                inst.draw();
            }
        }
        if !stale.is_empty() {
            let (held, ends) = self.classified(series, bars);
            let mut script_spent = Duration::ZERO;
            let mut ran_script = false;
            for key in keys.iter().filter(|key| stale.contains(*key)) {
                let (defer, is_script) = self.defer_recompute(key, ran_script, script_spent);
                if defer {
                    self.pending_recomputes.insert(key.clone());
                    continue;
                }
                self.pending_recomputes.remove(key);
                let started = is_script.then(Instant::now);
                let was = matches!(event, Event::Reload).then(|| {
                    let inst = &self.instances[key];
                    (inst.times.clone(), inst.cols.clone())
                });
                self.recompute(key, &held, &ends, tail_forming);
                if let Some(started) = started {
                    script_spent += started.elapsed();
                    ran_script = true;
                }
                let inst = self.instances.get_mut(key).expect("listed above");
                if was.is_some_and(|(times, cols)| !inst.rows_are(&times, &cols)) {
                    inst.reloads = inst.reloads.wrapping_add(1);
                }
            }
        }
        // After every key here, so a copy reads its upstream's drawings now,
        // whichever of the two series this event was on.
        let copies: Vec<Key> = self
            .instances
            .iter()
            .filter(|(key, inst)| {
                matches!(inst.compute, Compute::Copy)
                    && key.frozen.is_none()
                    && (key.series == *series
                        || key.sources.first().is_some_and(|up| up.series == *series))
            })
            .map(|(key, _)| key.clone())
            .collect();
        for key in copies {
            self.copy_drawings(&key);
        }
    }

    /// `raws[i]` resolved into `out[i]`, a built-in's plot source against
    /// the items on its pane first; `path` the items being resolved.
    fn resolve<'a, 'p>(
        &self,
        raws: &[Raw<'a, 'p>],
        i: usize,
        out: &mut [Option<Item<'a, 'p>>],
        path: &mut Vec<usize>,
    ) {
        if out[i].is_some() {
            return;
        }
        let raw = &raws[i];
        let pane = raw.pane;
        let frozen = (!pane.live).then_some(pane.id);
        let (resolved, mut look) = match &raw.what {
            What::Column(column) => {
                let look = Look {
                    name: column.dataset.clone(),
                    definition: String::new(),
                    pane: "overlay",
                    legend: vec![(column.column.clone(), None)],
                    levels: Vec::new(),
                    fills: Vec::new(),
                    outputs: vec![Output {
                        name: column.name.clone(),
                        title: column.name.clone(),
                        kind: "line",
                        color: String::new(),
                        colors: Vec::new(),
                        painted: false,
                        computed: false,
                        width: 1,
                        line: "solid",
                        price_line: false,
                        offset: 0,
                        bridge: false,
                        glyph: None,
                        visible: true,
                        unit: None,
                    }],
                    origin: None,
                    repaints: false,
                    show: Show::of(&settings::Style::default(), pane.series.timeframe),
                    precision: None,
                    reads: None,
                    shader: None,
                    yours: false,
                };
                let key = Key {
                    keyed: Keyed::Column {
                        dataset_id: column.dataset_id.clone(),
                        name: column.name.clone(),
                    },
                    series: pane.series.clone(),
                    frozen,
                    sources: Vec::new(),
                    origin: None,
                };
                out[i] = Some(Item {
                    pane,
                    id: raw.id,
                    key,
                    recipe: Recipe::Released(column.released.clone()),
                    fault: None,
                    look,
                });
                return;
            }
            // Kept and faulted, re-resolved each pass: it computes the pass
            // after its definition returns.
            What::Held { definition, why } => {
                let key = Key {
                    keyed: Keyed::Held {
                        definition: definition.clone(),
                    },
                    series: pane.series.clone(),
                    frozen,
                    sources: Vec::new(),
                    origin: None,
                };
                out[i] = Some(Item {
                    pane,
                    id: raw.id,
                    key,
                    recipe: Recipe::Held,
                    fault: Some(Fault::from(why.clone())),
                    look: Look {
                        name: definition.clone(),
                        definition: definition.clone(),
                        pane: "overlay",
                        legend: Vec::new(),
                        levels: Vec::new(),
                        fills: Vec::new(),
                        outputs: Vec::new(),
                        origin: None,
                        repaints: false,
                        show: Show::of(&settings::Style::default(), pane.series.timeframe),
                        precision: None,
                        reads: None,
                        shader: None,
                        yours: false,
                    },
                });
                return;
            }
            What::Layer(layer) => {
                let decl = &layer.decl;
                let read = if self.untimed.contains(&pane.id) {
                    Err(UNTIMED.to_string())
                } else {
                    layer.words(&raw.params).map(|words| {
                        format!("symbols={}{}", pane.series.symbol, layer_query(&words))
                    })
                };
                let reads = (read.as_ref().ok())
                    .map(|query| json!([{"product": decl.product, "query": query}]).to_string());
                let fault = read.as_ref().err().map(|why| Fault::from(why.clone()));
                out[i] = Some(Item {
                    pane,
                    id: raw.id,
                    key: Key {
                        keyed: Keyed::Layer {
                            definition: decl.id.clone(),
                            read,
                        },
                        series: pane.series.clone(),
                        frozen,
                        sources: Vec::new(),
                        origin: None,
                    },
                    recipe: Recipe::Held,
                    fault,
                    look: Look {
                        name: decl.label.clone(),
                        definition: decl.id.clone(),
                        pane: "overlay",
                        legend: Vec::new(),
                        levels: Vec::new(),
                        fills: Vec::new(),
                        outputs: Vec::new(),
                        origin: None,
                        repaints: false,
                        show: Show::of(&settings::Style::default(), pane.series.timeframe),
                        precision: None,
                        reads,
                        shader: decl.shader.clone(),
                        yours: false,
                    },
                });
                return;
            }
            what => {
                path.push(i);
                let described = self.described(what, &raw.params, &pane.series, |binding, plot| {
                    self.upstream(raws, pane.id, binding, plot, out, path)
                });
                path.pop();
                described
            }
        };
        for output in &mut look.outputs {
            output.offset += resolved.offset;
        }
        let (key, recipe, fault) = resolved.on(&pane.series, frozen);
        if let Keyed::Projected { closes } = key.keyed {
            let calc = key.sources[0].series.timeframe.to_string();
            look.legend.push((calc, Some("calc".into())));
            look.repaints = !closes;
            for output in &mut look.outputs {
                output.bridge = closes;
            }
        }
        look.origin = key.origin;
        out[i] = Some(Item {
            pane,
            id: raw.id,
            key,
            recipe,
            fault,
            look,
        });
    }

    /// A binding of `what` over `params` on `series`, its plot sources
    /// resolved by `up`, with its look.
    fn described(
        &self,
        what: &What<'_>,
        params: &Value,
        series: &SubscriptionKey,
        up: impl FnMut(&str, &str) -> Result<(Key, usize, String), String>,
    ) -> (Resolved, Look) {
        match what {
            What::Script(desk, version) => {
                let resolved = self.evented(custom(*desk, version, params, up), &series.symbol);
                let params = match &resolved.recipe {
                    Recipe::Script { params: Ok(p), .. } => p.clone(),
                    _ => params.clone(),
                };
                let look = script_look(
                    *desk,
                    version,
                    &params,
                    &resolved.style,
                    &resolved.words,
                    series.timeframe,
                );
                (resolved, look)
            }
            What::Def(def) => {
                let resolved = self.evented(built_in(def, params, up), &series.symbol);
                let params = match &resolved.recipe {
                    Recipe::Def(_, params, ..) => params,
                    _ => params,
                };
                let look = look(
                    def,
                    params,
                    &resolved.style,
                    &resolved.word,
                    resolved.offset,
                    series.timeframe,
                );
                (resolved, look)
            }
            What::Column(_) | What::Layer(_) | What::Held { .. } => {
                unreachable!("resolved without a recipe")
            }
        }
    }

    /// Plot `plot` of the item `binding` names on `pane`, resolved first:
    /// its key, the plot's column and its legend word.
    fn upstream<'a, 'p>(
        &self,
        raws: &[Raw<'a, 'p>],
        pane: PaneId,
        binding: &str,
        plot: &str,
        out: &mut [Option<Item<'a, 'p>>],
        path: &mut Vec<usize>,
    ) -> Result<(Key, usize, String), String> {
        let j = uuid::Uuid::parse_str(binding)
            .ok()
            .and_then(|u| {
                raws.iter()
                    .position(|r| r.pane.id == pane && r.id == ObjectId(u))
            })
            .ok_or_else(|| format!("source: no indicator {binding} on this pane"))?;
        if path.contains(&j) {
            return Err(CYCLE.into());
        }
        self.resolve(raws, j, out, path);
        let up = out[j].as_ref().expect("resolved above");
        // A source that computes nothing leaves its reader nothing to read:
        // one refused, one whose `make` refuses (never made), one inert since
        // a throw.
        let fault = match (&up.fault, self.instances.get(&up.key)) {
            (Some(cycle), _) if cycle.message == CYCLE => return Err(CYCLE.into()),
            (Some(fault), _) => Some(fault.clone()),
            (None, Some(inst)) => inst.fault.clone(),
            (None, None) => up.recipe.refusal().map(Fault::from),
        };
        if let Some(fault) = fault {
            return Err(unsourced(&up.look.name, &fault));
        }
        let outputs = &up.look.outputs;
        let output = outputs
            .iter()
            .position(|o| o.name == plot)
            .ok_or_else(|| format!("source: {} has no plot {plot}", up.look.name))?;
        let word = format!("{}: {}", up.look.name, outputs[output].title);
        Ok((up.key.clone(), output, word))
    }

    /// One pass over the active Desk's chart panes: every binding's,
    /// column's and watched slot's instance is made where missing and marked
    /// read, then the holders and the listing follow.
    pub fn pass(&mut self, panes: &[Pane<'_>], columns: &[Column], now: Instant) {
        self.clock.start(crate::telemetry::timing_on());
        let mut raws: Vec<Raw<'_, '_>> = panes
            .iter()
            .flat_map(|pane| {
                pane.engine
                    .chart_objects()
                    .objects
                    .values()
                    .filter_map(|o| o.as_any().downcast_ref::<IndicatorBinding>())
                    .map(move |b| (pane, b))
            })
            .map(|(pane, b)| {
                let what = match self.host.resolve(self.desk, &b.definition) {
                    Ok(Found::Def(def)) => What::Def(def),
                    Ok(Found::Script(desk, version)) => What::Script(desk, version),
                    Ok(Found::Layer(layer)) => What::Layer(layer),
                    Err(missing) => What::Held {
                        definition: b.definition.clone(),
                        why: missing.why(&b.definition),
                    },
                };
                Raw {
                    pane,
                    id: b.id,
                    params: b.params.clone(),
                    what,
                }
            })
            .collect();
        raws.extend(columns.iter().filter_map(|column| {
            Some(Raw {
                pane: panes.iter().find(|p| p.id == column.pane)?,
                id: column.id,
                params: Value::Null,
                what: What::Column(column),
            })
        }));
        let mut out: Vec<Option<Item<'_, '_>>> = raws.iter().map(|_| None).collect();
        let mut path = Vec::new();
        for i in 0..raws.len() {
            self.resolve(&raws, i, &mut out, &mut path);
        }
        let items: Vec<Item<'_, '_>> = out.into_iter().map(|i| i.expect("resolved")).collect();
        self.clock.lap(PassStage::Resolve);

        // Upstreams first, so a reader computes over its upstream's rows and
        // recomputes after any upstream that did.
        let mut order: Vec<&Item<'_, '_>> = items.iter().collect();
        order.sort_by_key(|item| item.key.depth());
        let mut keys: HashSet<&Key> = HashSet::new();
        let mut recomputed: HashSet<Key> = HashSet::new();
        let mut bound = HashMap::new();
        let mut script_spent = Duration::ZERO;
        let mut ran_script = false;
        for item in order {
            let key = &item.key;
            if keys.insert(key) {
                if let Err(e) = self.ensure_sources(key, &item.recipe, panes, now) {
                    log::warn!("indicators: {key:?} {e}");
                    continue;
                }
                let fault = item.fault.clone().or_else(|| self.upstream_fault(key));
                let (make, late, stale) = match self.instances.get(key) {
                    None => (true, false, false),
                    Some(inst) => {
                        let late = match (&inst.recipe, &item.recipe) {
                            (Recipe::Released(held), Recipe::Released(rows)) => {
                                !same_rows(held, rows)
                            }
                            _ => false,
                        };
                        // A frozen key is held by its own pane alone.
                        let stale = (key.frozen.is_some()
                            && inst.built != shape(item.pane.engine.bars()))
                            || inst.upstreams.iter().any(|up| recomputed.contains(up))
                            || self.pending_recomputes.contains(key);
                        (fault.is_some() && inst.fault != fault, late, stale)
                    }
                };
                if make {
                    match Self::instance(key, item.recipe.clone(), fault) {
                        Ok(inst) => {
                            self.instances.insert(key.clone(), inst);
                        }
                        Err(e) => {
                            log::warn!("indicators: {key:?} {e}");
                            continue;
                        }
                    }
                } else if late {
                    self.instances.get_mut(key).expect("held").recipe = item.recipe.clone();
                }
                if make || late || stale {
                    let (defer, is_script) = self.defer_recompute(key, ran_script, script_spent);
                    if defer {
                        self.pending_recomputes.insert(key.clone());
                    } else {
                        self.pending_recomputes.remove(key);
                        let engine = earliest(
                            items
                                .iter()
                                .filter(|other| other.key == *key)
                                .map(|other| other.pane.engine),
                        )
                        .expect("this item's pane holds the key");
                        self.clock.lap(PassStage::Instances);
                        let (bars, ends) = self.classified(&key.series, engine.bars());
                        let started = is_script.then(Instant::now);
                        self.recompute(key, &bars, &ends, !engine.last_bar_is_closed());
                        if let Some(started) = started {
                            script_spent += started.elapsed();
                            ran_script = true;
                        }
                        self.instances.get_mut(key).expect("held or made").built =
                            shape(engine.bars());
                        recomputed.insert(key.clone());
                    }
                }
            }
            let Some(inst) = self.instances.get_mut(key) else {
                continue;
            };
            inst.seen = now;
            let mut look = item.look.clone();
            look.repaints |= inst.repaints;
            bound.insert(
                item.id,
                Bound {
                    key: key.clone(),
                    look,
                },
            );
        }
        self.drawn.get_mut().retain(|id, _| bound.contains_key(id));
        self.bound = bound;
        self.clock.lap(PassStage::Instances);
        let watched = self.resolve_watched(panes, now);
        let wanted = items
            .iter()
            .flat_map(|item| {
                let symbol = &item.key.series.symbol;
                wants(&item.recipe).into_iter().map(|e| (symbol.clone(), e))
            })
            .chain(watched)
            .map(|(symbol, e)| (symbol, EventRead::of(e)))
            .collect();
        self.ask_actions(wanted, panes, now);
        self.ask_products(panes, now);
        self.clock.lap(PassStage::Watched);
        self.settle(panes, now, &mut script_spent, &mut ran_script);
        // An unread instance whose recompute carried over is dropped now, not
        // at GRACE: its rows trail its bars, and read again it is remade whole.
        let pending = &self.pending_recomputes;
        self.instances.retain(|key, inst| {
            inst.seen == now
                || (!pending.contains(key) && now.saturating_duration_since(inst.seen) <= GRACE)
        });
        self.pending_recomputes
            .retain(|key| self.instances.contains_key(key));
        self.hold(panes, now);
        self.clock.lap(PassStage::Hold);

        let mut listed: HashMap<PaneId, Vec<(ObjectId, Look)>> = HashMap::new();
        for (pane, id) in items.iter().map(|item| (item.pane.id, item.id)) {
            if let Some(read) = self.read(id) {
                listed
                    .entry(pane)
                    .or_default()
                    .push((id, read.look.clone()));
            }
        }
        for list in listed.values_mut() {
            list.sort_by_key(|(id, _)| *id);
        }
        for pane in listed.keys().chain(self.listed.keys()) {
            if listed.get(pane) != self.listed.get(pane) {
                self.relisted.insert(*pane);
            }
        }
        self.listed = listed;
        self.clock.lap(PassStage::List);
        self.clock.last.set(None);
    }

    /// `binding` was on `pane` on the last pass.
    #[must_use]
    pub fn lists(&self, pane: PaneId, binding: ObjectId) -> bool {
        self.listed
            .get(&pane)
            .is_some_and(|list| list.iter().any(|(id, _)| *id == binding))
    }

    /// The `name@N` of each Desk custom bound on the last pass, once each.
    #[must_use]
    pub fn yours(&self) -> BTreeSet<String> {
        (self.listed.values().flatten())
            .filter(|(_, look)| look.yours)
            .map(|(_, look)| look.definition.clone())
            .collect()
    }

    /// The bindings `pane` held on the last pass, in id order.
    fn listed(&self, pane: PaneId) -> Vec<ObjectId> {
        self.listed
            .get(&pane)
            .map(|list| list.iter().map(|(id, _)| *id).collect())
            .unwrap_or_default()
    }

    /// A binding's columns as its own series would draw them: what the tree
    /// reads, the pane computing none. Built once per row write, else the
    /// handle the last call built; after a write from a row on, the last
    /// handle's points before it are copied and the rest built.
    #[must_use]
    pub fn series(&self, binding: ObjectId) -> Option<Arc<Vec<Series>>> {
        let b = self.bound.get(&binding)?;
        let inst = self.instances.get(&b.key)?;
        // `generation` moves only beside a row write, so the tail below keys on `writes` alone.
        let key = (inst.born, inst.generation, inst.writes);
        let looks = |d: &Drawn| {
            d.outputs.iter().map(|(name, kind)| (name, *kind)).eq(b
                .look
                .outputs
                .iter()
                .map(|o| (&o.name, o.kind)))
        };
        let held = self
            .drawn
            .borrow()
            .get(&binding)
            .filter(|d| d.key.0 == inst.born && looks(d))
            .map(|d| (d.key, d.series.clone()));
        if let Some((held, series)) = &held
            && *held == key
        {
            return Some(series.clone());
        }
        // The rows before `from` are the held handle's: a recompute's reach
        // back to its first row keeps none.
        let kept = held.and_then(|(held, series)| Some((inst.written.since(held.2)?, series)));
        let read = self.read(binding)?;
        // Each output's held points before `from`, which no write since
        // touched: as many as the rows before it, else the whole is built.
        let keep = kept.as_ref().and_then(|(from, series)| {
            let at = read.times.partition_point(|t| t < from);
            (series.len() == read.columns.len()
                && series
                    .iter()
                    .all(|s| s.points.partition_point(|p| p.time < *from) == at))
            .then_some((at, series))
        });
        let from = keep.map_or(0, |(at, _)| at);
        let series: Arc<Vec<Series>> = Arc::new(
            read.look
                .outputs
                .iter()
                .zip(&read.columns)
                .enumerate()
                .map(|(i, (output, column))| {
                    let mut points = Vec::with_capacity(read.times.len());
                    if let Some((_, held)) = keep {
                        points.extend_from_slice(&held[i].points[..from]);
                    }
                    points.extend(read.times[from..].iter().zip(&column[from..]).map(
                        |(&time, &value)| Point {
                            time,
                            value,
                            valid: value.is_finite(),
                        },
                    ));
                    Series {
                        name: output.name.clone(),
                        points,
                        style: style_of(output.kind),
                    }
                })
                .collect(),
        );
        let points = series.iter().map(|s| s.points.len() - from).sum::<usize>();
        self.points_built.set(self.points_built.get() + points);
        let outputs = b
            .look
            .outputs
            .iter()
            .map(|o| (o.name.clone(), o.kind))
            .collect();
        self.drawn.borrow_mut().insert(
            binding,
            Drawn {
                key,
                outputs,
                series: series.clone(),
            },
        );
        Some(series)
    }

    /// The points [`Self::series`] has built since the Store was made: a
    /// build's difference is what it copied.
    #[must_use]
    pub fn points_built(&self) -> usize {
        self.points_built.get()
    }

    /// Each binding's first changed row since the last drain.
    pub fn drain_changed(&mut self) -> Vec<(ObjectId, i64)> {
        let mut out = Vec::new();
        for (id, b) in &self.bound {
            if let Some(from) = self.instances.get(&b.key).and_then(|i| i.changed_from) {
                out.push((*id, from));
            }
        }
        for inst in self.instances.values_mut() {
            inst.changed_from = None;
        }
        out
    }

    /// `binding`'s rows and look, as of the last pass.
    #[must_use]
    pub fn read(&self, binding: ObjectId) -> Option<Read<'_>> {
        let b = self.bound.get(&binding)?;
        let inst = self.instances.get(&b.key)?;
        Some(Read {
            times: &inst.times,
            // `Def.plots` and a manifest's outputs are one-to-one with the
            // stream's outputs.
            columns: inst.cols.iter().map(Vec::as_slice).collect(),
            paints: inst.paints.iter().map(Vec::as_slice).collect(),
            look: &b.look,
            fault: inst.fault.clone().or_else(|| self.waits(&b.key)),
            forming: inst.dirty,
            drawings: inst.drawings.clone(),
            providers: (inst.upstreams.iter())
                .filter_map(|up| match &self.instances.get(up)?.recipe {
                    Recipe::Product(rows) => Some(rows.providers.iter().cloned()),
                    _ => None,
                })
                .flatten()
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect(),
        })
    }

    /// Let `binding`'s built series go, as a fresh Store would hold none.
    #[cfg(test)]
    pub(crate) fn forget_drawn(&self, binding: ObjectId) {
        self.drawn.borrow_mut().remove(&binding);
    }

    /// Let every built series go.
    #[cfg(test)]
    pub(crate) fn forget_every_drawn(&self) {
        self.drawn.borrow_mut().clear();
    }

    #[cfg(test)]
    fn instance_count(&self) -> usize {
        self.instances.len()
    }
}

/// `symbol`'s events of `read` from `from` through a week past `now`: its
/// cash dividends (`DVCA`) and splits (`SPLF`, `SPLR`) off
/// `get/corporate_actions` in the spans it takes, or its earnings reports
/// off `get/earnings`. Every provider's row is knowable by its fetch, so a
/// read at `now` holds today's announced ex date. A symbol of another class
/// has none.
///
/// # Errors
/// The read's refusal, in words.
pub fn read_actions(
    item: &Subject,
    from: i64,
    read: EventRead,
    hub: &dyn taji_trading::hub::HistoryPlane,
    now: i64,
) -> Result<Dates, String> {
    use taji_brokerage::InstrumentClass;
    let (events, span, word): (&[anchor::Event], i64, &str) = match read {
        EventRead::Actions => (
            &[anchor::Event::Dividends, anchor::Event::Splits],
            crate::wire::data::MAX_ACTIONS_SPAN,
            "corporate_actions",
        ),
        EventRead::Earnings => (&[anchor::Event::Earnings], i64::MAX, "earnings"),
    };
    let mut dates: HashMap<anchor::Event, Vec<Dated>> = HashMap::new();
    if item.class() == Some(InstrumentClass::Equity) {
        let end = now + 7 * 86_400;
        let mut at = from;
        while at < end {
            let to = at.saturating_add(span).min(end);
            let product = match read {
                EventRead::Actions => taji_brokerage::DataProduct::CorporateActions,
                EventRead::Earnings => taji_brokerage::DataProduct::Earnings,
            };
            let g = taji_brokerage::Get {
                from: Some(at),
                limit: Some(taji_trading::hub::DEFAULT_LIMIT),
                ..taji_brokerage::Get::new(product, vec![item.clone()], to)
            };
            let answer =
                crate::wire::data::answer(&g, &taji_brokerage::Policy::default(), hub, now)
                    .map_err(|refused| crate::wire::data::refusal_words(&refused, word))?;
            for batch in answer.parts.iter().filter_map(|part| part.rows.batch()) {
                for (event, mut d) in dated_of(batch) {
                    dates.entry(event).or_default().append(&mut d);
                }
            }
            at = to;
        }
    }
    Ok(events
        .iter()
        .map(|&event| {
            let mut d = dates.remove(&event).unwrap_or_default();
            d.sort_by(|a, b| a.date.total_cmp(&b.date).then(a.knowable.cmp(&b.knowable)));
            d.dedup_by(|a, b| {
                (a.date, a.knowable) == (b.date, b.knowable)
                    && a.values.map(f64::to_bits) == b.values.map(f64::to_bits)
            });
            (event, d.into())
        })
        .collect())
}

/// Each dividend (`DVCA`; dividends are cash) and split
/// (`SPLF`, `SPLR`) row of a `corporate_actions` batch, dated by its
/// `ex_date`, else its `effective_date` (a provider's splits may carry none), and
/// each row of an `earnings` batch, with its [`event_fields`].
fn dated_of(batch: &RecordBatch) -> HashMap<anchor::Event, Vec<Dated>> {
    use arrow::array::{Array, AsArray, Decimal128Array};
    use arrow::datatypes::{Date32Type, Int64Type};
    let mut out: HashMap<anchor::Event, Vec<Dated>> = HashMap::new();
    let date = |name: &str| {
        batch
            .column_by_name(name)
            .map(|c| c.as_primitive::<Date32Type>())
    };
    let Some(knowable) = batch
        .column_by_name("knowable_utc")
        .map(|c| c.as_primitive::<Int64Type>())
    else {
        return out;
    };
    let caev = batch.column_by_name("caev").map(|c| c.as_string::<i32>());
    let timing = batch
        .column_by_name("timing")
        .and_then(|c| c.as_string_opt::<i32>());
    let (ex, effective, report) = (date("ex_date"), date("effective_date"), date("report_date"));
    let decimals = |event: anchor::Event| -> Vec<Option<&Decimal128Array>> {
        event_fields(event)
            .iter()
            .map(|name| batch.column_by_name(name)?.as_any().downcast_ref())
            .collect()
    };
    let columns = anchor::Event::ALL.map(|e| (e, decimals(e)));
    let valid = |c: Option<&arrow::array::Date32Array>, i: usize| {
        c.filter(|c| c.is_valid(i)).map(|c| c.value(i))
    };
    for i in 0..batch.num_rows() {
        // An earnings row dates its report but holds no instant of it
        // (`knowable_utc` is when the row is known, `timing` at best bmo or
        // amc), so the report is its session date's.
        let (event, day) = match (&caev, report) {
            (_, Some(_)) => (anchor::Event::Earnings, valid(report, i)),
            (Some(caev), None) => match caev.is_valid(i).then(|| caev.value(i)) {
                Some("DVCA") => (
                    anchor::Event::Dividends,
                    valid(ex, i).or(valid(effective, i)),
                ),
                Some("SPLF" | "SPLR") => {
                    (anchor::Event::Splits, valid(ex, i).or(valid(effective, i)))
                }
                _ => continue,
            },
            (None, None) => return out,
        };
        let Some(date) =
            day.and_then(|day| chrono::DateTime::from_timestamp(i64::from(day) * 86_400, 0))
        else {
            continue;
        };
        let mut values = [f64::NAN; 4];
        let (_, fields) = columns
            .iter()
            .find(|(e, _)| *e == event)
            .expect("every event");
        for (v, column) in values.iter_mut().zip(fields) {
            if let Some(x) = column.and_then(|c| taji_brokerage::read::dec_at(c, i)) {
                *v = px::to_f64(x);
            }
        }
        let mut known = knowable.value(i);
        if event == anchor::Event::Earnings {
            // A row fetched before its report (`knowable_utc` its fetch, no
            // actual yet) is known no sooner than the report.
            let bmo = timing.is_some_and(|t| t.is_valid(i) && t.value(i) == "bmo");
            known = known.max(reported(date.date_naive(), bmo));
        }
        out.entry(event).or_default().push(Dated {
            date: yyyymmdd(date.date_naive()),
            knowable: known,
            values,
        });
    }
    out
}

/// When a report on `date` is out: 09:30 New York before the open (`bmo`),
/// else the date's end there.
fn reported(date: chrono::NaiveDate, bmo: bool) -> i64 {
    use chrono::Datelike;
    let day = |d: chrono::NaiveDate| {
        jiff::civil::Date::new(
            i16::try_from(d.year()).unwrap_or(i16::MAX),
            i8::try_from(d.month()).unwrap_or(1),
            i8::try_from(d.day()).unwrap_or(1),
        )
        .ok()
    };
    let at = if bmo {
        day(date).and_then(|d| taji_brokerage::calendar::et_wall_instant(d, 9, 30))
    } else {
        date.succ_opt()
            .and_then(day)
            .and_then(|d| taji_brokerage::calendar::et_wall_instant(d, 0, 0))
    };
    at.map_or(i64::MAX, jiff::Timestamp::as_second)
}

/// `def`'s paints in slot-column order: each painted output's, in output
/// order, then each fill's, in fill order.
fn painted(def: &'static Def) -> impl Iterator<Item = &'static Paint> {
    let plot = move |i: usize| {
        def.paints
            .iter()
            .find(move |p| matches!(p, Paint::Plot { plot, .. } if *plot == i))
    };
    (0..def.plots.len())
        .filter_map(plot)
        .chain((0..def.fills.len()).filter_map(|k| def.fill_paint(k)))
}

/// One [`Sessions`] per upstream of a reader on `reader` that ends its rows
/// at their close in the reader's view ([`Sessions::bar_end`]): a
/// daily-or-coarser one of an extended-hours or 24h reader, whose `ends` hold
/// regular closes (a daily key is regular-hours, [`SubscriptionKey::session`]);
/// `None` for every other.
fn extended_closes(upstreams: &[Key], reader: &SubscriptionKey) -> Vec<Option<Sessions>> {
    let whole = matches!(reader.session, EquitySession::Extended | EquitySession::H24);
    upstreams
        .iter()
        .map(|up| {
            (whole && !up.series.timeframe.is_intraday())
                .then(|| Sessions::new(SessionSpec::viewed(&up.series.symbol, reader.session)))
        })
        .collect()
}

/// The open of the bar on `up` (its symbol's) that chart `bar` falls in, by
/// the calendar: an intraday one counted from the chart session's open
/// ([`taji_trading::hub::bar_start`]), a coarser one the period holding the
/// bar's session date; `None` for a bar outside every session.
fn opened_in(up: &SubscriptionKey, bar: &Bar) -> Option<i64> {
    if up.timeframe.is_intraday() {
        return Some(crate::data::chart_bar_start(
            &up.symbol,
            up.session,
            bar.time,
            up.timeframe,
        ));
    }
    if !bar.date.is_finite() {
        return None;
    }
    let ymd = bar.date as i64;
    let date = jiff::civil::Date::new(
        i16::try_from(ymd / 10_000).ok()?,
        i8::try_from(ymd / 100 % 100).ok()?,
        i8::try_from(ymd % 100).ok()?,
    )
    .ok()?;
    let midnight = date
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .ok()?
        .timestamp();
    Some(taji_types::bar_start(midnight.as_second(), up.timeframe))
}

/// The most intrabars a binding is served: up to the most
/// recent 200,000 intrabars.
const INTRABARS: usize = 200_000;

/// The rows of `up`, a finer series' bars, inside chart `bar` closing at
/// `end`, oldest first, its forming row while that is: from `bar`'s open on an
/// intraday chart, else from its session date (a Globex session opens the
/// evening before its date). Empty unless every chart bar from this one on is
/// whole within `cap` ([`INTRABARS`]) of `up`'s newest row, with
/// earlier chart bars served empty arrays: the chart bar holding `up`'s first row is
/// whole only on an intraday chart whose bar opens on it. A chart bar whose
/// intrabars the store lacks (a hole) serves those it holds.
fn intrabars(up: &Instance, bar: &Bar, end: i64, cap: usize) -> std::ops::Range<usize> {
    let day = Timeframe::Daily.seconds();
    let intraday = bar.span < day;
    let mut to = up.ends.partition_point(|&e| e <= end);
    let from = if intraday {
        up.times.partition_point(|&t| t < bar.time)
    } else {
        // A row outside every session window is undated (NaN), leaving dates
        // unsorted: scan from a day before `bar`, as no session opens earlier
        // before its date, and end on its last dated row.
        let dates = &up.cols[5];
        let lo = up.times.partition_point(|&t| t < bar.time - day).min(to);
        let from = dates[lo..to]
            .iter()
            .position(|&d| d >= bar.date)
            .map_or(to, |i| lo + i);
        to = dates[from..to]
            .iter()
            .rposition(|d| !d.is_nan())
            .map_or(from, |i| from + i + 1);
        from
    };
    let whole = from > 0 || (intraday && up.times.first() == Some(&bar.time));
    if !whole || up.times.len() - from > cap {
        return 0..0;
    }
    from..to.max(from)
}

/// `up`'s newest closed row ending by `end`, its rows on `tf`; with
/// `extended`, its [`extended_closes`] entry, a row ends at its extended close.
fn closed_by(
    up: &Instance,
    tf: Timeframe,
    end: i64,
    extended: Option<&mut Sessions>,
) -> Option<usize> {
    let closed = up.times.len() - usize::from(up.dirty);
    let mut at = up.ends[..closed]
        .partition_point(|&e| e <= end)
        .checked_sub(1)?;
    if let Some(sessions) = extended {
        while sessions.bar_end(up.times[at], tf) > end {
            at = at.checked_sub(1)?;
        }
    }
    Some(at)
}

/// The style a tree series carries for an output of `kind`; colours are the window's.
pub(crate) fn style_of(kind: &str) -> Style {
    let (width, render_kind) = match kind {
        "histogram" | "columns" => (
            1.0,
            OutputRenderKind::Histogram(HistogramStyle {
                baseline: 0.0,
                up_color: 0,
                down_color: 0,
                rule: HistogramColorRule::Sign,
            }),
        ),
        "marker" | "circles" | "cross" => (3.0, OutputRenderKind::Marker(MarkerShape::Circle)),
        _ => (1.0, OutputRenderKind::Line),
    };
    Style {
        color: 0,
        width,
        line_style: LineStyle::Solid,
        render_kind,
    }
}

/// The word the wire and the legend use for a pane.
pub(crate) fn pane_word(pane: defs::Pane) -> &'static str {
    match pane {
        defs::Pane::Overlay => "overlay",
        defs::Pane::Own => "subplot",
    }
}

pub(crate) use settings::kind_word;

/// A binding's look off its `Def`, params and style, `source` the word its
/// legend prints for what it reads and `offset` the setting it prints for
/// `Param("offset")` (a def's own `offset` param wins), on a chart of
/// interval `chart`.
fn look(
    def: &'static Def,
    params: &Value,
    style: &settings::Style,
    source: &str,
    offset: i32,
    chart: Timeframe,
) -> Look {
    let offsets = (def.offsets)(params).unwrap_or_default();
    let plot_defaults = settings::plot_defaults(def);
    let lower = |colors: &[&str]| -> Vec<String> {
        colors.iter().map(|c| c.to_ascii_lowercase()).collect()
    };
    Look {
        name: def.short.to_string(),
        definition: def.id(),
        pane: pane_word(def.pane),
        legend: def
            .legend
            .iter()
            .filter_map(|entry| match *entry {
                Legend::Param("offset") if params.get("offset").is_none() => {
                    Some((offset.to_string(), Some("offset".to_string())))
                }
                Legend::Param(key) => Some((legend_word(params.get(key)?)?, Some(key.to_string()))),
                Legend::Word(key, words) => {
                    let value = legend_word(params.get(key)?)?;
                    let word = words
                        .iter()
                        .find(|(v, _)| *v == value)
                        .map_or(value, |w| w.1.to_string());
                    Some((word, Some(key.to_string())))
                }
                Legend::Text(text) => Some(match defs::Source::from_word(text) {
                    Some(_) => (source.to_string(), Some("source".to_string())),
                    None => (text.to_string(), None),
                }),
            })
            .collect(),
        levels: styled_levels(
            def.levels
                .iter()
                .map(|l| (l.value, l.color, l.title, l.dash)),
            style,
        ),
        fills: def
            .fills
            .iter()
            .enumerate()
            .map(|(k, fill)| {
                let given = style.fills.get(k).and_then(Option::as_ref);
                let paint = match def.fill_paint(k) {
                    Some(Paint::Fill { colors, .. }) => Some(*colors),
                    _ => None,
                };
                let colors = paint.unwrap_or(&[]);
                // A palette entry written `#rrggbbaa` carries its own alpha,
                // which replaces `alpha` for the rows in that slot; a bare
                // colour keeps `alpha`. The window resolves it per row.
                let colors = if colors.is_empty() {
                    lower(&[fill.color])
                } else {
                    lower(colors)
                };
                Fill {
                    between: fill.between,
                    title: fill.title.to_string(),
                    colors: given
                        .and_then(|f| f.colors.clone())
                        .filter(|given| given.len() == colors.len())
                        .unwrap_or(colors),
                    painted: paint.is_some(),
                    computed: false,
                    alpha: given.and_then(|f| f.alpha).unwrap_or(fill.alpha),
                    visible: given.and_then(|f| f.visible).unwrap_or(true),
                }
            })
            .collect(),
        outputs: def
            .plots
            .iter()
            .enumerate()
            .map(|(i, plot)| {
                let palette = def.paints.iter().find_map(|paint| match paint {
                    Paint::Plot { plot, colors, .. } if *plot == i => Some(lower(colors)),
                    _ => None,
                });
                Output {
                    name: plot.name.to_string(),
                    title: plot.title.to_string(),
                    kind: kind_word(plot.kind),
                    color: plot.color.to_ascii_lowercase(),
                    painted: palette.is_some(),
                    computed: false,
                    colors: palette.unwrap_or_default(),
                    width: plot_defaults[i].0,
                    line: "solid",
                    price_line: false,
                    offset: offsets.get(i).copied().unwrap_or(0),
                    bridge: false,
                    glyph: None,
                    visible: plot_defaults[i].1,
                    unit: plot.unit.map(str::to_string),
                }
                .styled(style)
            })
            .collect(),
        origin: None,
        repaints: false,
        show: Show::of(style, chart),
        precision: style.precision.or(def.precision),
        reads: None,
        shader: None,
        yours: false,
    }
}

/// A custom definition's look off its manifest, resolved params and style,
/// `words` what a plot source input prints, on a chart of interval `chart`.
fn script_look(
    desk: Option<DeskId>,
    version: &Version,
    params: &Value,
    style: &settings::Style,
    words: &[(String, String)],
    chart: Timeframe,
) -> Look {
    let Some(manifest) = &version.manifest else {
        return Look {
            name: version.name.clone(),
            definition: version.named(desk),
            pane: "subplot",
            legend: Vec::new(),
            levels: Vec::new(),
            fills: Vec::new(),
            outputs: Vec::new(),
            origin: None,
            repaints: false,
            show: Show::of(style, chart),
            precision: style.precision,
            reads: None,
            shader: None,
            yours: desk.is_some(),
        };
    };
    let defined = manifest.levels();
    // The level grey.
    let levels = styled_levels(
        defined.iter().map(|&v| (v, "#787b86", "", Dash::Dashed)),
        style,
    );
    Look {
        name: manifest.name.clone(),
        definition: version.named(desk),
        pane: match manifest.pane {
            ManifestPane::Own => "subplot",
            ManifestPane::Price => "overlay",
        },
        legend: manifest
            .inputs
            .iter()
            .filter_map(|(key, _)| {
                let word = match words.iter().find(|(input, _)| input == key) {
                    Some((_, word)) => word.clone(),
                    None => legend_word(params.get(key)?)?,
                };
                Some((word, Some(key.clone())))
            })
            .collect(),
        fills: manifest
            .fills
            .iter()
            .enumerate()
            .filter_map(|(k, (name, fill))| {
                let given = style.fills.get(k).and_then(Option::as_ref);
                let colors: Vec<String> = match fill.colors.is_empty() {
                    false => fill.colors.clone(),
                    true => fill.color.iter().cloned().collect(),
                };
                let colors = colors.iter().map(|c| c.to_ascii_lowercase()).collect();
                // A plot's fill to one of its levels runs to where the style moved it.
                let between = match manifest.between(fill)? {
                    Between::PlotAt(a, v) => match defined.iter().position(|&l| l == v) {
                        Some(k) => Between::PlotAt(a, levels[k].value),
                        None => Between::PlotAt(a, v),
                    },
                    between => between,
                };
                Some(Fill {
                    between,
                    title: fill.title.clone().unwrap_or_else(|| name.clone()),
                    colors: given
                        .and_then(|f| f.colors.clone())
                        .filter(|given: &Vec<String>| given.len() == fill.colors.len().max(1))
                        .unwrap_or(colors),
                    painted: fill.painted(),
                    computed: fill.computed,
                    alpha: given.and_then(|f| f.alpha).or(fill.alpha).unwrap_or(1.0),
                    visible: given.and_then(|f| f.visible).unwrap_or(true),
                })
            })
            .collect(),
        levels,
        outputs: manifest
            .outputs()
            .map(|(name, plot)| script_output(&name, plot).styled(style))
            .collect(),
        origin: None,
        repaints: false,
        show: Show::of(style, chart),
        precision: style.precision,
        reads: None,
        shader: None,
        yours: desk.is_some(),
    }
}

/// A script plot's colour where it names none: `color.blue`, the
/// default of `plot`, `plotchar` and `plotshape`, which the built-ins' lines
/// take.
const PLOT_COLOR: &str = "#2962ff";

/// A custom's output `name` off its manifest `plot`, before any style: the
/// chart's output and the catalog row's plot. A candle's or bar's part
/// (`<plot>.high`) is titled by its plot and part, its palette or computed
/// colour on its first.
pub(crate) fn script_output(name: &str, plot: &Plot) -> Output {
    let look = plot.look();
    let (base, part) = name.split_once('.').unwrap_or((name, ""));
    let first = matches!(part, "" | "open");
    let colors: Vec<String> = match first {
        true => look.map_or_else(Vec::new, |l| {
            l.colors.iter().map(|c| c.to_ascii_lowercase()).collect()
        }),
        false => Vec::new(),
    };
    let computed = first && look.is_some_and(|l| l.computed);
    let title = look
        .and_then(|l| l.title.clone())
        .unwrap_or_else(|| base.to_string());
    Output {
        name: name.to_string(),
        title: match part {
            "" => title,
            part => format!("{title} {part}"),
        },
        kind: plot.word(),
        color: colors.first().cloned().unwrap_or_else(|| {
            look.and_then(|l| l.color.as_deref())
                .unwrap_or(PLOT_COLOR)
                .to_ascii_lowercase()
        }),
        painted: computed || !colors.is_empty(),
        computed,
        colors,
        width: look.and_then(|l| l.width).unwrap_or(1),
        line: "solid",
        price_line: false,
        offset: 0,
        bridge: false,
        glyph: match plot {
            Plot::Char(g) => Some((g.char.clone(), g.at.clone())),
            Plot::Marker { shape, at } => Some((shape.clone(), at.clone())),
            _ => None,
        },
        visible: true,
        unit: look.and_then(|l| l.unit.clone()),
    }
}

/// A param as the legend prints it: numbers with a
/// thousands comma, up to 6 decimals and no trailing zeros, strings as they are.
fn legend_word(value: &Value) -> Option<String> {
    match value {
        Value::Number(n) => Some(legend_number(n.as_f64()?)),
        Value::String(s) => Some(s.clone()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn legend_number(value: f64) -> String {
    let fixed = format!("{:.6}", value.abs());
    let (int, frac) = fixed.split_once('.').unwrap_or((&fixed, ""));
    let mut grouped = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(c);
    }
    let frac = frac.trim_end_matches('0');
    let sign = if value < 0.0 && (int != "0" || !frac.is_empty()) {
        "-"
    } else {
        ""
    };
    if frac.is_empty() {
        format!("{sign}{grouped}")
    } else {
        format!("{sign}{grouped}.{frac}")
    }
}

#[cfg(test)]
mod perf;
#[cfg(test)]
mod ticks;

#[cfg(test)]
pub(crate) mod tests {
    use taji_chart_objects::source::{ChartObjectSource, DeskId, ObjectOwner};
    use taji_indicators::Bars;
    use taji_indicators_host::SessionSpec;

    use super::*;

    /// A budget fault reads as the lane's own: its time ends the first sentence
    /// and the advice is the next; one of a single sentence ends on its time.
    #[test]
    fn a_budget_fault_says_when_before_its_advice() {
        for (message, at, said) in [
            (
                "ran past (5 bars). Do less",
                Some(60),
                "ran past (5 bars) at 1970-01-01T00:01:00Z. Do less",
            ),
            (
                "memory past 4 MiB",
                Some(60),
                "memory past 4 MiB at 1970-01-01T00:01:00Z",
            ),
            ("ran past (1 bar)", None, "ran past (1 bar) in setup"),
        ] {
            let fault = taji_script::Fault {
                kind: FaultKind::Budget,
                message: message.into(),
                at,
                line: None,
                column: None,
            };
            assert_eq!(fault.to_string(), said);
            assert_eq!(Fault::from(fault).to_string(), said);
        }
    }

    /// A calc series' drawings on 5, 2 and 1 chart bars 300 s apart: an x on a chart bar loses its `off`, one before the
    /// first or past the last counts the chart's bars on the head or end spacing, polyline points by index; `first` and
    /// `last` are the chart's, and one bar has no spacing to count on. Drawings with no `off` pass through untouched.
    #[test]
    fn placed_counts_an_off_x_in_the_charts_bars() {
        let up: Arc<str> = r#"{"lines":[{"x1":0,"x2":4200,"off":{"x1":-1,"x2":0.5}},{"x1":3600,"x2":3900}],"labels":[{"x":6000,"off":{"x":1}}],"boxes":[],"polylines":[{"points":[[0,1],[4500,2],[7200,3]],"off":{"0":-1,"2":2}}],"tables":[],"first":1,"last":2}"#.into();
        let at = |times: &[i64]| -> Value { serde_json::from_str(&placed(&up, times)).unwrap() };
        let d = at(&[3600, 3900, 4200, 4500, 4800]);
        assert_eq!(d["lines"][0]["off"], json!({"x1": -12.0}), "{d}");
        assert_eq!(d["lines"][1].get("off"), None);
        assert_eq!(d["labels"][0]["off"], json!({"x": 4.0}));
        assert_eq!(d["polylines"][0]["off"], json!({"0": -12.0, "2": 8.0}));
        assert_eq!((&d["first"], &d["last"]), (&json!(3600), &json!(4800)));
        let d = at(&[3600, 3900]);
        assert_eq!(d["lines"][0]["off"], json!({"x1": -12.0, "x2": 1.0}), "{d}");
        assert_eq!(d["labels"][0]["off"], json!({"x": 7.0}));
        assert_eq!(d["polylines"][0]["off"], json!({"0": -12.0, "2": 11.0}));
        assert_eq!((&d["first"], &d["last"]), (&json!(3600), &json!(3900)));
        let d = at(&[3600]);
        for off in [&d["lines"][0], &d["labels"][0], &d["polylines"][0]].map(|r| r.get("off")) {
            assert_eq!(off, None, "{d}");
        }
        assert_eq!((d.get("first"), d.get("last")), (None, None));
        let plain: Arc<str> = r#"{"lines":[{"x1":3600,"x2":3900}],"labels":[],"boxes":[],"polylines":[],"tables":[]}"#.into();
        assert!(Arc::ptr_eq(&placed(&plain, &[3600, 3900]), &plain));
    }

    pub(crate) const EMA: (&str, &str) = ("ema", r#"{"period": 9}"#);
    pub(crate) const RSI: (&str, &str) = ("rsi", r#"{"length": 14}"#);
    pub(crate) const VOLUME: (&str, &str) = ("volume", r#"{"ma_length": 5}"#);

    pub(crate) fn key() -> SubscriptionKey {
        SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::OneMinute)
            .session(EquitySession::Extended)
    }

    fn d(v: f64) -> rust_decimal::Decimal {
        px::from_f64(v).unwrap()
    }

    /// A reproducible random walk of `n` one-minute bars.
    pub(crate) fn ohlcv(n: usize) -> Vec<OHLCV> {
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut rand = move || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 11) as f64 / (1_u64 << 53) as f64
        };
        let mut price = 100.0_f64;
        (0..n)
            .map(|i| {
                price = (price + rand() * 4.0 - 2.0).max(1.0);
                let open = (price * 100.0).round() / 100.0;
                OHLCV {
                    time: 1_700_000_000 + i as i64 * 60,
                    open: d(open),
                    high: d(open + 1.0),
                    low: d(open - 1.0),
                    close: d(open + 0.25),
                    volume: d((100.0 + rand() * 9900.0).round()),
                    vwap: None,
                    ..OHLCV::default()
                }
            })
            .collect()
    }

    fn tick(o: &OHLCV, close: f64) -> OHLCV {
        OHLCV {
            close: d(close),
            volume: o.volume / rust_decimal::Decimal::TWO,
            ..*o
        }
    }

    pub(crate) fn binding(spec: (&str, &str)) -> IndicatorBinding {
        binding_as(ObjectId(taji_types::ids::mint("object")), spec)
    }

    fn binding_as(id: ObjectId, (name, params): (&str, &str)) -> IndicatorBinding {
        let def = taji_indicators::defs::resolve(name).expect("a built-in");
        IndicatorBinding {
            def: Some(def),
            ..IndicatorBinding::new(
                id,
                ChartObjectSource {
                    owner: ObjectOwner::Builtin,
                    desk_id: DeskId(taji_types::ids::mint("desk")),
                    model: None,
                    turn_id: None,
                },
                def.id(),
                serde_json::from_str(params).unwrap(),
            )
        }
    }

    /// An engine over `bars` holding `specs`' bindings, and their ids.
    pub(crate) fn engine(bars: &[OHLCV], specs: &[(&str, &str)]) -> (ChartEngine, Vec<ObjectId>) {
        let mut engine = ChartEngine::new(800.0, 600.0);
        engine.set_data(bars.to_vec());
        let ids = specs
            .iter()
            .map(|&spec| {
                let b = binding(spec);
                let id = b.id;
                engine.chart_objects_mut().add(Box::new(b)).expect("seats");
                id
            })
            .collect();
        (engine, ids)
    }

    pub(crate) fn pass(store: &mut Store, panes: &[(PaneId, &ChartEngine)], now: Instant) {
        pass_on(store, &key(), panes, now);
    }

    /// [`pass`] on `series`.
    pub(crate) fn pass_on(
        store: &mut Store,
        series: &SubscriptionKey,
        panes: &[(PaneId, &ChartEngine)],
        now: Instant,
    ) {
        let panes: Vec<_> = panes
            .iter()
            .map(|&(id, engine)| Pane {
                id,
                series: series.clone(),
                engine,
                live: true,
            })
            .collect();
        store.pass(&panes, &[], now);
    }

    /// `o` through `engine` then the store, as `turn` does.
    pub(crate) fn live(store: &mut Store, engine: &mut ChartEngine, o: OHLCV, closed: bool) {
        live_on(store, engine, &key(), o, closed);
    }

    /// [`live`] on `series`.
    pub(crate) fn live_on(
        store: &mut Store,
        engine: &mut ChartEngine,
        series: &SubscriptionKey,
        o: OHLCV,
        closed: bool,
    ) {
        if closed {
            engine.append_bar(o);
        } else {
            engine.update_bar(o);
        }
        let event = Event::Bars(vec![(o, closed)]);
        store.event(series, &event, engine.bars(), !engine.last_bar_is_closed());
    }

    /// `def`'s batch over `bars`, its source and `params`; session columns
    /// classified at `span`.
    fn compute(
        def: &Def,
        bars: &[OHLCV],
        span: i64,
        opens_session: bool,
        params: &Value,
    ) -> Vec<Vec<f64>> {
        let mut sessions = Sessions::new(SessionSpec::US);
        let s: Vec<Session> = bars
            .iter()
            .map(|o| sessions.classify(o.time, span))
            .collect();
        let col = |f: fn(&OHLCV) -> rust_decimal::Decimal| {
            bars.iter().map(|o| px::to_f64(f(o))).collect::<Vec<f64>>()
        };
        let time: Vec<i64> = bars.iter().map(|o| o.time).collect();
        let (open, high, low) = (col(|o| o.open), col(|o| o.high), col(|o| o.low));
        let (close, volume) = (col(|o| o.close), col(|o| o.volume));
        let date: Vec<f64> = s.iter().map(|s| s.date).collect();
        let phase: Vec<f64> = s.iter().map(|s| s.phase).collect();
        let regular_open: Vec<f64> = s.iter().map(|s| s.regular_open).collect();
        let src: Vec<f64> = (0..bars.len())
            .map(|i| {
                def.source.of(&Bar {
                    open: open[i],
                    high: high[i],
                    low: low[i],
                    close: close[i],
                    ..Bar::default()
                })
            })
            .collect();
        let bars = Bars {
            time: &time,
            open: &open,
            high: &high,
            low: &low,
            close: &close,
            volume: &volume,
            session_date: &date,
            session_phase: &phase,
            regular_open: &regular_open,
            opens_session,
            events: &[],
        };
        (def.compute)(&bars, &src, params).expect("its params compute")
    }

    fn batch((name, params): (&str, &str), bars: &[OHLCV]) -> Vec<Vec<f64>> {
        let def = defs::by_name(name).expect("a built-in");
        let params = serde_json::from_str(params).unwrap();
        compute(def, bars, key().timeframe.seconds(), false, &params)
    }

    /// `id`'s rows are `want` over `bars`, bit for bit.
    fn reads(store: &Store, id: ObjectId, bars: &[OHLCV], want: &[Vec<f64>]) {
        let read = store.read(id).expect("a read");
        let times: Vec<i64> = bars.iter().map(|o| o.time).collect();
        assert_eq!(read.times, times.as_slice());
        assert_eq!(read.columns.len(), want.len());
        for (o, (got, want)) in read.columns.iter().zip(want).enumerate() {
            for (i, (g, w)) in got.iter().zip(want).enumerate() {
                assert_eq!(g.to_bits(), w.to_bits(), "output {o} row {i}: {g} vs {w}");
            }
        }
    }

    fn changed(store: &mut Store) -> Vec<(ObjectId, i64)> {
        let mut out = store.drain_changed();
        out.sort();
        out
    }

    #[test]
    fn streamed_values_equal_the_batch() {
        let all = ohlcv(400);
        for spec in [EMA, RSI, VOLUME] {
            let mut store = Store::new(IndicatorHost::of(defs::DEFS));
            let (mut engine, ids) = engine(&all[..300], &[spec]);
            pass(&mut store, &[(1, &engine)], Instant::now());
            reads(&store, ids[0], &all[..300], &batch(spec, &all[..300]));
            for o in &all[300..] {
                let c = px::to_f64(o.close);
                live(&mut store, &mut engine, tick(o, c + 3.0), false);
                live(&mut store, &mut engine, tick(o, c - 2.0), false);
                live(&mut store, &mut engine, *o, true);
            }
            reads(&store, ids[0], &all, &batch(spec, &all));
        }
    }

    /// A timed pass splits its time by stage and counts the instances it
    /// recomputed and their bars; an untimed one, or a later event, reads no
    /// clock and leaves zeros.
    #[test]
    fn a_timed_pass_splits_its_time_by_stage() {
        let all = ohlcv(300);
        let (mut engine, _) = engine(&all[..200], &[VOLUME, EMA]);
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        crate::telemetry::set_timing(Some(true));
        pass(&mut store, &[(1, &engine)], Instant::now());
        let split = store.split();
        assert_eq!((split.recomputed, split.bars), (2, 400), "{split}");
        assert!(split.ms.iter().all(|ms| *ms >= 0.0) && split.ms.iter().sum::<f64>() > 0.0);
        pass(&mut store, &[(1, &engine)], Instant::now());
        assert_eq!((store.split().recomputed, store.split().bars), (0, 0));
        crate::telemetry::set_timing(Some(false));
        live(&mut store, &mut engine, all[200], true);
        pass(&mut store, &[(1, &engine)], Instant::now());
        crate::telemetry::set_timing(None);
        assert_eq!(store.split(), PassSplit::default());
    }

    /// A forming tick overwrites its bar's row and a close appends one, each
    /// reported at its time. An event of another key moves nothing, nor does
    /// a close repeated as it was; one restated recomputes the whole series.
    #[test]
    fn a_bar_moves_its_own_keys_row_alone_and_a_restated_close_recomputes() {
        let all = ohlcv(60);
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let (mut engine, ids) = engine(&all[..50], &[EMA]);
        let now = Instant::now();
        pass(&mut store, &[(1, &engine)], now);
        assert_eq!(changed(&mut store), vec![(ids[0], all[0].time)]);

        let o = all[50];
        live(&mut store, &mut engine, tick(&o, 90.0), false);
        assert_eq!(store.read(ids[0]).unwrap().times.len(), 51);
        assert_eq!(changed(&mut store), vec![(ids[0], o.time)]);
        let first = *store.read(ids[0]).unwrap().columns[0].last().unwrap();

        live(&mut store, &mut engine, tick(&o, 110.0), false);
        let read = store.read(ids[0]).unwrap();
        assert_eq!(read.times.len(), 51, "a tick overwrites its row");
        assert!(*read.columns[0].last().unwrap() > first);
        assert_eq!(changed(&mut store), vec![(ids[0], o.time)]);

        live(&mut store, &mut engine, o, true);
        assert_eq!(changed(&mut store), vec![(ids[0], o.time)]);
        live(&mut store, &mut engine, all[51], true);
        assert_eq!(store.read(ids[0]).unwrap().times.len(), 52);
        assert_eq!(changed(&mut store), vec![(ids[0], all[51].time)]);
        reads(&store, ids[0], &all[..52], &batch(EMA, &all[..52]));
        assert!(changed(&mut store).is_empty(), "drained");

        engine.append_bar(all[52]);
        let other = SubscriptionKey::new(crate::it("equity:MSFT"), Timeframe::OneMinute);
        let close = Event::Bars(vec![(all[52], true)]);
        store.event(&other, &close, engine.bars(), false);
        assert_eq!(store.read(ids[0]).unwrap().times.len(), 52, "another key's");
        store.event(&key(), &close, engine.bars(), false);
        assert_eq!(store.read(ids[0]).unwrap().times.len(), 53);
        store.drain_changed();

        store.event(&key(), &close, engine.bars(), false);
        assert!(changed(&mut store).is_empty(), "an equal close is a no-op");
        let moved = tick(&all[52], 120.0);
        engine.update_bar(moved);
        let event = Event::Bars(vec![(moved, true)]);
        store.event(&key(), &event, engine.bars(), false);
        assert_eq!(
            changed(&mut store),
            vec![(ids[0], all[0].time)],
            "a recompute"
        );
        let held = engine.bars().to_vec();
        reads(&store, ids[0], &held, &batch(EMA, &held));
    }

    #[test]
    fn a_series_is_one_handle_until_a_row_is_written() {
        let all = ohlcv(60);
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let (mut engine, ids) = engine(&all[..50], &[EMA]);
        pass(&mut store, &[(1, &engine)], Instant::now());
        let first = store.series(ids[0]).expect("its series");
        store.drain_changed();
        let again = store.series(ids[0]).expect("its series");
        assert!(Arc::ptr_eq(&first, &again), "no write, the same handle");
        let built = store.points_built();
        assert!(store.series(ids[0]).is_some());
        assert_eq!(store.points_built(), built, "a hit builds no point");

        let o = all[50];
        live(&mut store, &mut engine, tick(&o, 90.0), false);
        let ticked = store.series(ids[0]).expect("its series");
        assert!(
            !Arc::ptr_eq(&again, &ticked),
            "a tick's row is a new handle"
        );
        live(&mut store, &mut engine, tick(&o, 110.0), false);
        let moved = store.series(ids[0]).expect("its series");
        let last = |s: &Arc<Vec<Series>>| *s[0].points.last().expect("a point");
        assert_eq!(last(&moved).time, o.time);
        assert!(
            last(&moved).value > last(&ticked).value,
            "the tick moved its last point"
        );
        assert!(Arc::ptr_eq(&moved, &store.series(ids[0]).unwrap()));

        // A recompute writes every row, though each is what it was.
        let bars = ohlcv(200);
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let (engine, ids) = self::engine(&bars, &[RSI]);
        pass(&mut store, &[(1, &engine)], Instant::now());
        let before = store.series(ids[0]).expect("its series");
        store.event(&key(), &Event::Reload, engine.bars(), false);
        let after = store.series(ids[0]).expect("its series");
        assert!(!Arc::ptr_eq(&before, &after), "a recompute is a new handle");
        let rows = |s: &Arc<Vec<Series>>| -> Vec<(i64, u64)> {
            s[0].points
                .iter()
                .map(|p| (p.time, p.value.to_bits()))
                .collect()
        };
        assert_eq!(rows(&before), rows(&after), "the same rows recomputed");
    }

    /// After a write, a series is its last handle's points before the first
    /// row written and the rest built: the same series a whole build makes,
    /// building the written rows alone; a recompute builds the whole.
    #[test]
    fn a_write_rebuilds_the_series_from_its_first_written_row() {
        let all = ohlcv(60);
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let (mut engine, ids) = engine(&all[..50], &[EMA, VOLUME]);
        pass(&mut store, &[(1, &engine)], Instant::now());
        for id in &ids {
            assert!(store.series(*id).is_some());
        }
        store.drain_changed();
        // Each binding's series as a whole build makes it, and the points
        // `series` built for it.
        let built = |store: &Store, id: ObjectId| {
            let before = store.points_built();
            let tail = store.series(id).expect("its series");
            let points = store.points_built() - before;
            store.forget_drawn(id);
            let whole = store.series(id).expect("its series");
            // By bits: a warm-up row is NaN.
            let rows = |s: &Arc<Vec<Series>>| {
                s.iter()
                    .flat_map(|s| {
                        s.points
                            .iter()
                            .map(|p| (s.name.clone(), p.time, p.value.to_bits(), p.valid))
                    })
                    .collect::<Vec<_>>()
            };
            assert_eq!(rows(&tail), rows(&whole), "the tail build is the whole one");
            (tail, points)
        };
        let outputs = |store: &Store, id: ObjectId| store.read(id).unwrap().columns.len();
        let o = all[50];
        type Step = Box<dyn Fn(&mut Store, &mut ChartEngine)>;
        let steps: [(&str, Step, usize); 4] = [
            (
                "a new forming bar",
                Box::new(move |s, e| live(s, e, tick(&o, 90.0), false)),
                1,
            ),
            (
                "a forming tick",
                Box::new(move |s, e| live(s, e, tick(&o, 110.0), false)),
                1,
            ),
            (
                "its close and the next bar's",
                Box::new(move |s, e| {
                    live(s, e, o, true);
                    live(s, e, all[51], true);
                }),
                2,
            ),
            (
                "a recompute",
                Box::new(|s, e| s.event(&key(), &Event::Reload, e.bars(), false)),
                52,
            ),
        ];
        for (what, step, rows) in steps {
            let held: Vec<_> = ids.iter().map(|id| store.series(*id).unwrap()).collect();
            step(&mut store, &mut engine);
            for (id, held) in ids.iter().zip(&held) {
                let (tail, points) = built(&store, *id);
                assert!(!Arc::ptr_eq(held, &tail), "{what}: a new handle");
                assert_eq!(
                    points,
                    rows * outputs(&store, *id),
                    "{what}: the rows it built"
                );
            }
        }
    }

    /// A write's first row, by the writes count after it: the earliest of
    /// every write since, nothing once it is no longer kept.
    #[test]
    fn written_answers_the_first_row_any_later_write_touched() {
        let mut written = Written::default();
        written.push(1, 100);
        written.push(2, 200);
        written.push(3, 200);
        written.push(4, 300);
        assert_eq!(written.since(0), Some(100));
        assert_eq!(written.since(1), Some(200));
        assert_eq!(written.since(3), Some(300));
        assert_eq!(written.since(4), Some(i64::MAX), "nothing since");
        written.push(5, i64::MIN);
        assert_eq!(written.since(4), Some(i64::MIN), "a clear reaches back");
        assert_eq!(written.kept.len(), 1, "the earlier writes are under it");
        for n in 6..6 + WRITTEN as u64 + 1 {
            written.push(n, n as i64);
        }
        assert_eq!(written.since(4), None, "past what it keeps");
        assert_eq!(written.since(5 + WRITTEN as u64), Some(6 + WRITTEN as i64));
    }

    /// A binding gone from its pane is read no more, and back, relists the
    /// pane. The drawn series goes on the pass its binding is gone from, the
    /// instance once unread past the grace.
    #[test]
    fn a_binding_gone_from_the_pass_drops_its_series_at_once_and_its_instance_after_the_grace() {
        let bars = ohlcv(60);
        let sma = ("sma", r#"{"period": 5}"#);
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let (mut engine, ids) = engine(&bars, &[sma]);
        let t0 = Instant::now();
        pass(&mut store, &[(1, &engine)], t0);
        assert_eq!(store.instance_count(), 1);
        store.drain_changed();
        let gone = engine.chart_objects_mut().objects.remove(&ids[0]).unwrap();
        pass(&mut store, &[(1, &engine)], t0);
        assert!(store.read(ids[0]).is_none());
        drop(gone);
        store.relisted.clear();
        let back = binding_as(ids[0], sma);
        engine
            .chart_objects_mut()
            .add(Box::new(back))
            .expect("seats");
        pass(&mut store, &[(1, &engine)], t0);
        assert!(store.relisted.contains(&1), "its pane is resent whole");
        assert_eq!(store.read(ids[0]).unwrap().times.len(), bars.len());

        assert!(store.series(ids[0]).is_some());
        assert!(store.drawn.borrow().contains_key(&ids[0]));
        pass(&mut store, &[], t0);
        assert!(store.drawn.borrow().is_empty(), "its handle is let go");
        assert!(store.series(ids[0]).is_none());
        pass(&mut store, &[], t0 + GRACE - Duration::from_secs(1));
        assert_eq!(store.instance_count(), 1, "inside the grace");
        pass(&mut store, &[], t0 + GRACE + Duration::from_secs(1));
        assert_eq!(store.instance_count(), 0, "past it");
    }

    /// The loop's intake merges a forming tick over its bar's last one
    /// ([`crate::data::conflate_into`]): the store reads the same as when
    /// every tick reached it.
    #[test]
    fn a_conflated_feed_reads_as_the_whole_feed() {
        let all = ohlcv(70);
        let mut feed = Vec::new();
        for o in &all[50..] {
            for (i, close) in [0.5, -0.75, 1.25, 0.1].into_iter().enumerate() {
                let open = rust_decimal::prelude::ToPrimitive::to_f64(&o.open).expect("a price");
                let bar = tick(o, open + close);
                feed.push((bar, false));
                if i == 2 {
                    // The same tick twice, as a vendor resends one.
                    feed.push((bar, false));
                }
            }
            feed.push((*o, true));
        }
        let message = |(bar, is_closed): (OHLCV, bool)| DataMessage::BarUpdate {
            snapshots: vec![taji_types::BarSnapshot {
                symbol: "AAPL".into(),
                timeframe: taji_types::Timeframe::OneMinute,
                bar,
                is_closed,
            }],
            request_id: 1,
            key: key(),
            provider: taji_alpaca::provider(),
        };
        let apply = |messages: Vec<DataMessage>| {
            let mut store = Store::new(IndicatorHost::of(defs::DEFS));
            let (mut engine, ids) = engine(&all[..50], &[EMA, RSI]);
            pass(&mut store, &[(1, &engine)], Instant::now());
            for msg in messages {
                if let DataMessage::BarUpdate { snapshots, .. } = msg {
                    for s in snapshots {
                        live(&mut store, &mut engine, s.bar, s.is_closed);
                    }
                }
            }
            ids.iter()
                .map(|&id| {
                    let read = store.read(id).expect("a read");
                    // By bits, so a warm-up NaN equals its twin.
                    let columns: Vec<Vec<u64>> = read
                        .columns
                        .iter()
                        .map(|c| c.iter().map(|v| v.to_bits()).collect())
                        .collect();
                    (read.times.to_vec(), columns)
                })
                .collect::<Vec<_>>()
        };
        let whole: Vec<DataMessage> = feed.iter().copied().map(message).collect();
        let mut backlog = std::collections::VecDeque::new();
        let mut merged = 0;
        for msg in feed.iter().copied().map(message) {
            merged += usize::from(crate::data::conflate_into(&mut backlog, msg));
        }
        assert_eq!(merged, 20 * 4, "every tick but each bar's last forming one");
        assert_eq!(apply(backlog.into_iter().collect()), apply(whole));
    }

    /// Bars that move as a whole recompute the instance once over the whole
    /// series, reported from its first bar. A gap's fill, folded and sent by
    /// `data::Sub::send_bars`, is one `HistoricalExtension` inside the held
    /// span; inside a held bucket (a 5m bar short the minute a re-dial lost)
    /// it is that bucket's bar again, and replaces the held one at its time.
    #[test]
    fn a_restatement_a_backfill_and_a_fill_each_recompute_the_whole_series_once() {
        let all = ohlcv(300);
        let held = ohlcv(200);
        let mut restated = held.clone();
        restated[120].close = d(500.0);
        let holed: Vec<OHLCV> = all[..100].iter().chain(&all[200..]).copied().collect();
        let mut short = all.clone();
        short[150].close = short[150].open;
        for (case, spec, held, sent, want) in [
            ("a restatement", RSI, &held[..], None, &restated),
            ("a backfill", EMA, &all[100..], Some(&all[..100]), &all),
            ("a mended hole", EMA, &holed[..], Some(&all[100..200]), &all),
            (
                "a filled bucket",
                EMA,
                &short[..],
                Some(&all[150..151]),
                &all,
            ),
        ] {
            eprintln!("case: {case}");
            let mut store = Store::new(IndicatorHost::of(defs::DEFS));
            let (mut engine, ids) = engine(held, &[spec]);
            pass(&mut store, &[(1, &engine)], Instant::now());
            store.drain_changed();

            let event = match sent {
                None => {
                    engine.set_data(want.clone());
                    Event::Reload
                }
                Some(bars) => {
                    let sent = DataMessage::HistoricalExtension {
                        bars: bars.to_vec(),
                        request_id: 1,
                        key: key(),
                    };
                    engine.merge_historical(bars.to_vec());
                    Event::of(&sent, true).expect("it moves the bars")
                }
            };
            assert!(matches!(event, Event::Reload), "{case}");
            assert_eq!(engine.bars(), want.as_slice(), "{case}");
            store.event(&key(), &event, engine.bars(), false);
            reads(&store, ids[0], want, &batch(spec, want));
            assert_eq!(changed(&mut store), vec![(ids[0], want[0].time)], "{case}");
        }
    }

    #[test]
    fn an_out_of_order_bar_recomputes_from_the_panes_bars() {
        let all = ohlcv(120);
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let (mut engine, ids) = engine(&all[..100], &[EMA]);
        pass(&mut store, &[(1, &engine)], Instant::now());

        // A tick at a new time while one is forming: both the engine and the
        // instance implicitly close the forming bar and advance with the tail forming.
        live(&mut store, &mut engine, tick(&all[100], 95.0), false);
        live(&mut store, &mut engine, tick(&all[101], 96.0), false);
        let held = engine.bars().to_vec();
        assert_eq!(held.len(), 102);
        reads(&store, ids[0], &held, &batch(EMA, &held));
        // The tail is still forming: the next tick moves it in place.
        live(&mut store, &mut engine, tick(&all[101], 99.0), false);
        let held = engine.bars().to_vec();
        reads(&store, ids[0], &held, &batch(EMA, &held));

        // A close at or before the last closed bar (a late correction).
        live(&mut store, &mut engine, all[101], true);
        live(&mut store, &mut engine, tick(&all[101], 101.0), true);
        let held = engine.bars().to_vec();
        assert_eq!(held.len(), 102);
        reads(&store, ids[0], &held, &batch(EMA, &held));
    }

    #[test]
    fn two_panes_on_one_key_share_one_instance() {
        let all = ohlcv(80);
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let (mut one, a) = engine(&all[..70], &[EMA]);
        let (two, b) = engine(&all[..70], &[EMA]);
        let now = Instant::now();
        pass(&mut store, &[(2, &two), (1, &one)], now);
        assert_eq!(store.instance_count(), 1);
        store.drain_changed();

        live(&mut store, &mut one, all[70], true);
        assert_eq!(store.read(a[0]).unwrap().times.len(), 71);
        assert_eq!(store.read(b[0]).unwrap().times.len(), 71);
        let mut both = vec![(a[0], all[70].time), (b[0], all[70].time)];
        both.sort();
        assert_eq!(changed(&mut store), both);

        pass(&mut store, &[(2, &two)], now);
        assert_eq!(store.instance_count(), 1);
        reads(&store, b[0], &all[..71], &batch(EMA, &all[..71]));
        assert!(
            changed(&mut store).is_empty(),
            "a pane leaving changes nothing"
        );
    }

    /// Column rows released at 10, 25 and 40 minutes into `bars`, as bound.
    fn released_rows(bars: &[OHLCV], values: &[f64]) -> crate::series::Bound {
        let rows = [(10, 0), (25, 1), (40, 2)]
            .iter()
            .take(values.len())
            .map(|&(m, i)| (bars[0].time + m * 60, vec![values[i]]))
            .collect();
        let mut bound = crate::series::Bound {
            dataset_id: "series:x@1".into(),
            available: None,
            arrived: Vec::new(),
            table: taji_trading::hub::store::Table {
                columns: vec!["v".into()],
                rows,
            },
            column: 0,
            released: Arc::default(),
            stepped: crate::series::Stepped::default(),
        };
        bound.released = crate::series::released(&bound).into();
        bound
    }

    fn column(id: ObjectId, pane: PaneId, bound: &crate::series::Bound) -> Column {
        Column {
            pane,
            id,
            dataset: "series:x".into(),
            dataset_id: bound.dataset_id.clone(),
            name: "x.v".into(),
            column: "v".into(),
            released: bound.released.clone(),
        }
    }

    /// `bound` stepped over `bars`, keyed by time into one column of rows.
    fn stepped(bound: &crate::series::Bound, bars: &[OHLCV]) -> Vec<f64> {
        let bars: Vec<taji_chart_objects::Bar> = bars
            .iter()
            .map(|o| taji_chart_objects::Bar {
                time: o.time,
                open: px::to_f64(o.open),
                high: px::to_f64(o.high),
                low: px::to_f64(o.low),
                close: px::to_f64(o.close),
                volume: px::to_f64(o.volume),
            })
            .collect();
        let series = crate::series::step_series("x.v", bound, &bars);
        bars.iter()
            .map(|b| {
                series
                    .points
                    .iter()
                    .find(|p| p.time == b.time)
                    .map_or(f64::NAN, |p| p.value)
            })
            .collect()
    }

    fn column_reads(store: &Store, id: ObjectId, bars: &[OHLCV], bound: &crate::series::Bound) {
        reads(store, id, bars, &[stepped(bound, bars)]);
    }

    fn live_pane(id: PaneId, engine: &ChartEngine) -> Pane<'_> {
        Pane {
            id,
            series: key(),
            engine,
            live: true,
        }
    }

    /// A column's instance holds a row per bar as `step_series` draws it,
    /// through a tick and a close. Released rows equal to those it holds
    /// change nothing; one more recomputes it, reported from its first bar.
    #[test]
    fn a_column_instance_holds_a_row_per_bar_and_recomputes_once_released_gains_a_row() {
        let all = ohlcv(60);
        let before = released_rows(&all, &[10.0, 20.0]);
        let bound = released_rows(&all, &[10.0, 20.0, 30.0]);
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let (mut engine, _) = engine(&all[..50], &[]);
        let id = ObjectId::new();
        let now = Instant::now();
        store.pass(&[live_pane(1, &engine)], &[column(id, 1, &before)], now);
        column_reads(&store, id, &all[..50], &before);
        store.drain_changed();

        let same = released_rows(&all, &[10.0, 20.0]);
        store.pass(&[live_pane(1, &engine)], &[column(id, 1, &same)], now);
        assert!(changed(&mut store).is_empty(), "equal rows change nothing");

        store.pass(&[live_pane(1, &engine)], &[column(id, 1, &bound)], now);
        column_reads(&store, id, &all[..50], &bound);
        assert_eq!(changed(&mut store), vec![(id, all[0].time)]);
        assert_eq!(store.instance_count(), 1);
        let read = store.read(id).expect("a read");
        assert!(read.columns[0][0].is_nan(), "NaN before the first row");
        assert_eq!(read.columns[0][10], 10.0);
        assert_eq!(read.columns[0][24], 10.0, "carried forward");
        assert_eq!(read.columns[0][25], 20.0);
        assert_eq!(
            (read.look.name.as_str(), read.look.pane),
            ("series:x", "overlay")
        );
        // The legend reads the dataset, then its column (the walk's s1).
        assert_eq!(read.look.legend, vec![("v".to_string(), None)]);
        assert_eq!(
            read.look.outputs,
            vec![Output {
                name: "x.v".into(),
                title: "x.v".into(),
                kind: "line",
                color: String::new(),
                colors: Vec::new(),
                painted: false,
                computed: false,
                width: 1,
                line: "solid",
                price_line: false,
                offset: 0,
                bridge: false,
                glyph: None,
                visible: true,
                unit: None,
            }]
        );

        let o = all[50];
        live(&mut store, &mut engine, tick(&o, 90.0), false);
        live(&mut store, &mut engine, o, true);
        live(&mut store, &mut engine, all[51], true);
        column_reads(&store, id, &all[..52], &bound);
        assert_eq!(store.series(id).expect("its series")[0].name, "x.v");
    }

    #[test]
    fn two_panes_on_one_series_share_a_column_instance_and_a_frozen_pane_has_its_own() {
        let all = ohlcv(60);
        let bound = released_rows(&all, &[10.0, 20.0]);
        let (mut one, mut two) = (ObjectId::new(), ObjectId::new());
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let (a, _) = engine(&all, &[]);
        let (b, _) = engine(&all, &[]);
        let columns = [column(one, 1, &bound), column(two, 2, &bound)];
        store.pass(
            &[live_pane(1, &a), live_pane(2, &b)],
            &columns,
            Instant::now(),
        );
        assert_eq!(store.instance_count(), 1);
        column_reads(&store, one, &all, &bound);
        column_reads(&store, two, &all, &bound);

        (one, two) = (ObjectId::new(), ObjectId::new());
        let columns = [column(one, 1, &bound), column(two, 2, &bound)];
        let panes = [
            Pane {
                live: false,
                ..live_pane(1, &a)
            },
            live_pane(2, &b),
        ];
        store.pass(&panes, &columns, Instant::now());
        assert_eq!(store.instance_count(), 2, "the frozen pane's is its own");
        column_reads(&store, one, &all, &bound);
    }

    /// A push reads the store and resolves each chart with the sinks
    /// unlocked, so a socket's `watch` never waits on it.
    #[test]
    fn a_push_holds_no_lock_while_it_builds_slices() {
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let (engine, _) = engine(&ohlcv(30), &[EMA]);
        pass(&mut store, &[(1, &engine)], Instant::now());
        let sinks = Sinks::default();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        sinks.watch("desk/d/chart".into(), tx);
        sinks.push(&mut store, |_| {
            assert!(sinks.0.try_lock().is_ok(), "a watch would wait on the push");
            Some(Some(1))
        });
        assert!(matches!(rx.try_recv(), Ok(Pushed::Rows(_))));
        assert_eq!(sinks.len(), 1);
    }

    /// Conflated slices start at the earliest row either touched; a slice from
    /// before the held one's first row replaces it.
    #[test]
    fn a_later_slice_merges_from_its_first_row() {
        let slice = |times: &[i64]| Slice {
            binding: ObjectId::new(),
            times: times.to_vec(),
            columns: vec![times.iter().map(|&t| t as f64).collect()],
            paints: vec![times.iter().map(|&t| (t % 4) as f64).collect()],
            look: Look {
                name: "EMA".into(),
                definition: "ema@1".into(),
                pane: "overlay",
                legend: Vec::new(),
                levels: Vec::new(),
                fills: Vec::new(),
                outputs: Vec::new(),
                origin: None,
                repaints: false,
                show: Show::of(&settings::Style::default(), Timeframe::OneMinute),
                precision: None,
                reads: None,
                shader: None,
                yours: false,
            },
            fault: None,
            drawings: None,
            providers: Vec::new(),
        };
        let mut held = slice(&[3, 4, 5]);
        let mut later = slice(&[4, 6]);
        later.columns[0] = vec![40.0, 60.0];
        later.paints[0] = vec![1.0, 2.0];
        later.look.precision = Some(3);
        held.merge(later);
        assert_eq!(held.times, [3, 4, 6]);
        assert_eq!(held.columns[0], [3.0, 40.0, 60.0]);
        assert_eq!(held.paints[0], [3.0, 1.0, 2.0], "paint rows in step");
        assert_eq!(held.look.precision, Some(3), "the later look");
        held.merge(slice(&[1, 2]));
        assert_eq!(held.times, [1, 2]);
    }

    #[test]
    fn a_streamed_binding_reads_its_look() {
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let (engine, ids) = engine(&ohlcv(30), &[("volume", r#"{"ma_length": 5}"#), RSI]);
        pass(&mut store, &[(1, &engine)], Instant::now());
        let volume = store.read(ids[0]).unwrap();
        assert_eq!(volume.look.name, "Vol");
        assert_eq!(
            volume.look.outputs,
            vec![
                Output {
                    name: "volume".into(),
                    title: "Volume".into(),
                    kind: "columns",
                    color: "#1fc7a080".into(),
                    colors: vec!["#1fc7a080".into(), "#ff4d5e80".into()],
                    painted: true,
                    computed: false,
                    width: 1,
                    line: "solid",
                    price_line: false,
                    offset: 0,
                    bridge: false,
                    glyph: None,
                    visible: true,
                    unit: None,
                },
                Output {
                    name: "ma".into(),
                    title: "Volume MA".into(),
                    kind: "line",
                    color: "#2962ff".into(),
                    colors: Vec::new(),
                    painted: false,
                    computed: false,
                    width: 1,
                    line: "solid",
                    price_line: false,
                    offset: 0,
                    bridge: false,
                    glyph: None,
                    visible: false,
                    unit: None,
                }
            ]
        );
        assert_eq!(volume.columns.len(), 2);
        let rsi = store.read(ids[1]).unwrap();
        assert_eq!(
            (rsi.look.pane, rsi.look.outputs[0].kind),
            ("subplot", "line")
        );
    }

    /// `name` at its defaults, bound once, read as the wire frames it: the
    /// schema's metadata and each value column's.
    fn framed(name: &str) -> (HashMap<String, String>, Vec<HashMap<String, String>>) {
        let batch = framed_batch(name, &ohlcv(80));
        let schema = batch.schema();
        let fields = schema
            .fields()
            .iter()
            .skip(1)
            .map(|f| owned(f.metadata()))
            .filter(|m: &HashMap<String, String>| !m.contains_key("of"))
            .collect();
        (owned(schema.metadata()), fields)
    }

    fn json_of(meta: &HashMap<String, String>, key: &str) -> Value {
        serde_json::from_str(&meta[key]).unwrap()
    }

    #[test]
    fn rsi_frames_its_levels_and_their_fill() {
        let (meta, fields) = framed("rsi");
        assert_eq!(
            json_of(&meta, "levels"),
            json!([
                {"title": "RSI Upper Band", "value": 70.0, "color": "#787b86", "line": "dashed"},
                {"title": "RSI Middle Band", "value": 50.0, "color": "#787b8680", "line": "dashed"},
                {"title": "RSI Lower Band", "value": 30.0, "color": "#787b86", "line": "dashed"},
            ])
        );
        assert_eq!(
            json_of(&meta, "fills"),
            json!([
                {"between": {"levels": [0, 2]}, "title": "RSI Background Fill", "colors": ["#7e57c2"], "alpha": 0.1},
                {"between": {"plots": [2, 3]}, "title": "Bollinger Bands Background Fill", "colors": ["#4caf50"], "alpha": 0.1},
            ])
        );
        assert_eq!(
            (
                meta["name"].as_str(),
                meta["definition"].as_str(),
                meta["pane"].as_str()
            ),
            ("RSI", "rsi@1", "subplot")
        );
        assert_eq!(
            json_of(&meta, "legend"),
            json!([{"text": "14", "key": "length"}, {"text": "close", "key": "source"}])
        );
        assert_eq!(fields[0]["kind"], "line");
        assert_eq!(fields[0]["title"], "RSI");
        assert_eq!(fields[0]["color"], "#7e57c2");
        assert_eq!(
            (fields[0]["line"].as_str(), fields[0]["price_line"].as_str()),
            ("solid", "false")
        );
        assert!(!fields[0].contains_key("offset"), "0 is omitted");
        assert!(
            !fields[0].contains_key("bridge"),
            "a bare binding breaks at nulls"
        );
    }

    #[test]
    fn an_unchecked_row_frames_hidden_until_a_binding_checks_it() {
        let hidden = |fields: &[HashMap<String, String>]| -> Vec<String> {
            fields
                .iter()
                .filter(|f| f.get("visible").is_some_and(|v| v == "false"))
                .map(|f| f["title"].clone())
                .collect()
        };
        assert_eq!(hidden(&framed("volume").1), ["Volume MA"]);
        assert_eq!(hidden(&framed("supertrend").1), ["Body Middle"]);
        assert_eq!(
            hidden(&framed("ichimoku").1),
            ["Kumo Cloud Upper Line", "Kumo Cloud Lower Line"]
        );
        let mut params = (defs::by_name("volume").unwrap().defaults)();
        params["style"] = json!({"plots": {"ma": {"visible": true}}});
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let (engine, ids) = engine(&ohlcv(30), &[("volume", &params.to_string())]);
        pass(&mut store, &[(1, &engine)], Instant::now());
        assert!(store.read(ids[0]).unwrap().look.outputs[1].visible);
    }

    #[test]
    fn a_fill_frames_what_it_runs_between_and_aroons_is_painted_by_the_oscillators_sign() {
        let (meta, _) = framed("ulcer_index");
        assert_eq!(
            json_of(&meta, "fills"),
            json!([{"between": {"plot_at": [0, 0.0]}, "title": "Plots Background", "colors": ["#2196f3"], "alpha": 0.1}])
        );
        for (name, fill, between) in [
            ("bollinger", 0_usize, json!({"plots": [1, 2]})),
            ("bb_percent_b", 1, json!({"level_at": [0, 100.0]})),
            ("bb_percent_b", 2, json!({"level_at": [2, -100.0]})),
        ] {
            let (meta, _) = framed(name);
            assert_eq!(
                json_of(&meta, "fills")[fill]["between"],
                between,
                "{name} fill {fill}"
            );
        }
        let batch = framed_batch("aroon_osc", &ohlcv(200));
        let osc = floats(&batch, "osc");
        let want: Vec<Option<u8>> = osc
            .iter()
            .map(|v| (!v.is_nan()).then(|| u8::from(*v < 0.0)))
            .collect();
        assert!(want.contains(&Some(0)) && want.contains(&Some(1)));
        assert_eq!(slots(&batch, "fill:0"), want);
    }

    /// A legend reads a def's inputs with their keys, and the `offset`
    /// setting where the def asks for it; a number in it prints with commas
    /// and its decimals trimmed.
    #[test]
    fn a_legend_reads_its_inputs_by_key_the_offset_where_asked_and_numbers_trimmed() {
        let (meta, _) = framed("macd");
        let legend = json_of(&meta, "legend");
        let words: Vec<String> = std::iter::once(meta["name"].clone())
            .chain(
                legend
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|e| e["text"].as_str().unwrap().to_string()),
            )
            .collect();
        assert_eq!(words.join(" "), "MACD close 12 26 9");
        let keys: Vec<Option<&str>> = legend
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["key"].as_str())
            .collect();
        assert_eq!(
            keys,
            [Some("source"), Some("fast"), Some("slow"), Some("signal")]
        );

        // Where the def asks for it and holds no `offset` of its own.
        let legend = |name: &str, offset: i32| -> Vec<String> {
            let def = defs::by_name(name).unwrap();
            look(
                def,
                &(def.defaults)(),
                &settings::Style::default(),
                "close",
                offset,
                Timeframe::OneMinute,
            )
            .legend
            .into_iter()
            .map(|(word, _)| word)
            .collect()
        };
        assert_eq!(legend("vwma", 0), ["20", "close", "0"]);
        assert_eq!(legend("vwma", -3), ["20", "close", "-3"]);
        for name in ["alma", "lsma"] {
            assert_eq!(legend(name, -3), legend(name, 0), "{name}: its own param");
        }

        let words: Vec<String> = [
            10_000.0,
            2.0,
            0.85,
            1_234_567.123_456_78,
            -0.5,
            -0.000_000_1,
            6.0,
        ]
        .map(legend_number)
        .into();
        assert_eq!(
            words,
            ["10,000", "2", "0.85", "1,234,567.123457", "-0.5", "0", "6"]
        );
    }

    #[test]
    fn parabolic_sar_is_one_marker_in_the_tree_and_one_cross_column_on_the_wire() {
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let params = (defs::by_name("parabolic_sar").unwrap().defaults)().to_string();
        let (engine, ids) = engine(&ohlcv(80), &[("parabolic_sar", &params)]);
        pass(&mut store, &[(1, &engine)], Instant::now());
        let series = store.series(ids[0]).unwrap();
        assert_eq!(series.len(), 1);
        assert_eq!(
            series[0].style.render_kind,
            OutputRenderKind::Marker(MarkerShape::Circle)
        );
        assert_eq!(series[0].style.width, 3.0);
        let schema = batch_of(&store, ids[0]).schema();
        assert_eq!(schema.fields().len(), 2, "its time and its column");
        let sar = schema.field(1);
        assert_eq!(
            (sar.name().as_str(), sar.metadata()["kind"].as_str()),
            ("sar", "cross")
        );
    }

    fn owned(m: &arrow::datatypes::Metadata) -> HashMap<String, String> {
        m.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
    }

    /// `name` at its defaults bound over `bars`, its `get/indicators` batch.
    fn framed_batch(name: &str, bars: &[OHLCV]) -> RecordBatch {
        let params = (defs::by_name(name).unwrap().defaults)().to_string();
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let (engine, ids) = engine(bars, &[(name, &params)]);
        pass(&mut store, &[(1, &engine)], Instant::now());
        let bytes = store.read(ids[0]).unwrap().ipc(ids[0], None, None);
        taji_brokerage::read::decode_ipc(&bytes).expect("an IPC stream")
    }

    fn floats(batch: &RecordBatch, name: &str) -> Vec<f64> {
        let column = batch.column_by_name(name).expect("the column");
        let column = column.as_any().downcast_ref::<Float64Array>().unwrap();
        column.iter().map(|v| v.unwrap_or(f64::NAN)).collect()
    }

    fn slots(batch: &RecordBatch, name: &str) -> Vec<Option<u8>> {
        let column = batch.column_by_name(name).expect("the slot column");
        column
            .as_any()
            .downcast_ref::<UInt8Array>()
            .unwrap()
            .iter()
            .collect()
    }

    /// `def`'s paint `k` over the batch's value columns, row by row.
    fn painted_rows(def: &'static Def, k: usize, batch: &RecordBatch) -> Vec<Option<u8>> {
        let cols: Vec<Vec<f64>> = def.plots.iter().map(|p| floats(batch, p.name)).collect();
        (0..batch.num_rows())
            .map(|i| {
                painted(def)
                    .nth(k)
                    .unwrap()
                    .slot(&cols, Candle::default(), &Value::Null, i)
            })
            .collect()
    }

    #[test]
    fn macds_hist_color_is_its_paint_slot_with_the_palette() {
        let macd = defs::by_name("macd").unwrap();
        let batch = framed_batch("macd", &ohlcv(200));
        let schema = batch.schema();
        let hist = schema.field_with_name("hist").unwrap().metadata();
        assert_eq!(
            serde_json::from_str::<Value>(&hist["colors"]).unwrap(),
            json!(["#26a69a", "#b2dfdb", "#ffcdd2", "#ff5252"])
        );
        assert_eq!(hist["color"], "#26a69a", "slot 0");
        let slot = schema.field_with_name("hist:color").unwrap();
        assert_eq!(slot.metadata()["of"], "hist");
        let got = slots(&batch, "hist:color");
        assert_eq!(got, painted_rows(macd, 0, &batch));
        assert!((0..4).all(|k| got.contains(&Some(k))), "all four colours");
        let names: Vec<&str> = schema.fields().iter().map(|f| f.name().as_str()).collect();
        assert_eq!(names, ["start_dt", "hist", "macd", "signal", "hist:color"]);
    }

    #[test]
    fn volumes_columns_take_the_candle_slot_or_the_previous_closes() {
        let shapes = [
            (10.0, 10.0),
            (12.0, 11.0),
            (11.0, 11.0),
            (11.0, 12.0),
            (12.5, 11.5),
        ];
        let bars: Vec<OHLCV> = ohlcv(5)
            .iter()
            .zip(shapes)
            .map(|(o, (open, close))| OHLCV {
                open: d(open),
                high: d(13.0),
                low: d(9.0),
                close: d(close),
                ..*o
            })
            .collect();
        for (prev_close, want) in [(false, [0, 1, 0, 0, 1]), (true, [0, 0, 0, 0, 1])] {
            let params = json!({"ma_length": 2, "prev_close": prev_close}).to_string();
            let mut store = Store::new(IndicatorHost::of(defs::DEFS));
            let (engine, ids) = engine(&bars, &[("volume", &params)]);
            pass(&mut store, &[(1, &engine)], Instant::now());
            let bytes = store.read(ids[0]).unwrap().ipc(ids[0], None, None);
            let batch = taji_brokerage::read::decode_ipc(&bytes).unwrap();
            assert_eq!(
                slots(&batch, "volume:color"),
                want.map(Some),
                "prev_close {prev_close}"
            );
        }
    }

    /// The cloud is painted per bar in its own palette, or in a style's whose
    /// words keep their alpha.
    #[test]
    fn ichimokus_cloud_is_painted_in_its_palette_or_a_styles_and_its_lines_shift_25() {
        let ichimoku = defs::by_name("ichimoku").unwrap();
        let styled = json!({"fills": [{"colors": ["#00E676E6", "#E040FBE6"]}]});
        for (case, style, colors) in [
            ("its own", None, json!(["#43a047", "#f44336"])),
            ("a style's", Some(styled), json!(["#00e676e6", "#e040fbe6"])),
        ] {
            let mut params = (ichimoku.defaults)();
            if let Some(style) = style {
                params["style"] = style;
            }
            let mut store = Store::new(IndicatorHost::of(defs::DEFS));
            let (engine, ids) = engine(&ohlcv(200), &[("ichimoku", &params.to_string())]);
            pass(&mut store, &[(1, &engine)], Instant::now());
            let batch = batch_of(&store, ids[0]);
            let schema = batch.schema();
            let fills = json_of(&owned(schema.metadata()), "fills");
            assert_eq!(fills[0]["title"], "Cloud Fill", "{case}");
            assert_eq!(fills[0]["colors"], colors, "{case}");
            assert_eq!(fills[0]["alpha"], json!(0.1), "{case}");
            assert_eq!(fills[0]["between"], json!({"plots": [3, 4]}), "{case}");
            assert_eq!(
                schema.field_with_name("fill:0").unwrap().metadata()["of"],
                "fill:0",
                "{case}"
            );
            let got = slots(&batch, "fill:0");
            assert_eq!(got, painted_rows(ichimoku, 0, &batch), "{case}");
            assert!(
                got.contains(&Some(0)) && got.contains(&Some(1)),
                "{case}: both colours"
            );
            let offsets: Vec<(&str, &str)> = schema
                .fields()
                .iter()
                .filter_map(|f| Some((f.name().as_str(), f.metadata().get("offset")?.as_str())))
                .collect();
            assert_eq!(
                offsets,
                [
                    ("chikou", "-25"),
                    ("senkou_a", "25"),
                    ("senkou_b", "25"),
                    ("kumo_upper", "25"),
                    ("kumo_lower", "25"),
                ],
                "{case}: 0 is omitted"
            );
        }
    }

    #[test]
    fn a_def_with_two_fills_serves_each_its_title_and_paint() {
        use defs::Rule;
        let base = defs::by_name("ichimoku").unwrap();
        let def: &'static Def = Box::leak(Box::new(Def {
            fills: &[
                defs::Fill {
                    title: "Cloud Fill",
                    between: Between::Plots(2, 3),
                    color: "#43a047",
                    alpha: 0.1,
                },
                defs::Fill {
                    title: "Band Fill",
                    between: Between::Plots(0, 1),
                    color: "#2962ff",
                    alpha: 0.2,
                },
            ],
            paints: &[
                Paint::Fill {
                    fill: 1,
                    rule: Rule::Above(0, 1),
                    colors: &["#AAAAAA", "#BBBBBB", "#CCCCCC"],
                },
                Paint::Fill {
                    fill: 0,
                    rule: Rule::Above(2, 3),
                    colors: &["#43a047", "#f44336"],
                },
            ],
            ..*base
        }));
        let look = look(
            def,
            &(def.defaults)(),
            &settings::Style::default(),
            "close",
            0,
            Timeframe::OneMinute,
        );
        let got: Vec<_> = look
            .fills
            .iter()
            .map(|f| (f.title.as_str(), f.colors.len(), f.painted, f.alpha))
            .collect();
        assert_eq!(
            got,
            [("Cloud Fill", 2, true, 0.1), ("Band Fill", 3, true, 0.2)]
        );
        assert_eq!(look.fills[1].colors[0], "#aaaaaa");
        let order: Vec<usize> = painted(def)
            .map(|p| match p {
                Paint::Fill { fill, .. } => *fill,
                Paint::Plot { .. } => usize::MAX,
            })
            .collect();
        assert_eq!(order, [0, 1], "slot columns follow fill order");
    }

    #[test]
    fn an_unpainted_fill_before_a_painted_one_leaves_the_slot_column_to_the_painted() {
        use defs::Rule;
        let base = defs::by_name("ichimoku").unwrap();
        let def: &'static Def = Box::leak(Box::new(Def {
            fills: &[
                defs::Fill {
                    title: "Plain",
                    between: Between::Plots(2, 3),
                    color: "#43A047",
                    alpha: 0.1,
                },
                defs::Fill {
                    title: "Painted",
                    between: Between::Plots(0, 1),
                    color: "#2962ff",
                    alpha: 0.2,
                },
            ],
            paints: &[Paint::Fill {
                fill: 1,
                rule: Rule::Above(0, 1),
                colors: &["#aaaaaa", "#bbbbbb"],
            }],
            ..*base
        }));
        let look = look(
            def,
            &(def.defaults)(),
            &settings::Style::default(),
            "close",
            0,
            Timeframe::OneMinute,
        );
        assert_eq!(
            (look.fills[0].painted, look.fills[0].colors.clone()),
            (false, vec!["#43a047".to_string()])
        );
        assert!(look.fills[1].painted);
        let batch = framed_batch("ichimoku", &ohlcv(200));
        let columns: Vec<Vec<f64>> = def.plots.iter().map(|p| floats(&batch, p.name)).collect();
        let paints: Vec<Vec<f64>> = painted(def)
            .map(|p| {
                (0..batch.num_rows())
                    .map(|i| {
                        p.slot(&columns, Candle::default(), &Value::Null, i)
                            .map_or(f64::NAN, f64::from)
                    })
                    .collect()
            })
            .collect();
        assert_eq!(paints.len(), 1, "one slot column, the painted fill's");
        let slice = Slice {
            binding: ObjectId::new(),
            times: (0..batch.num_rows() as i64).collect(),
            columns: columns.clone(),
            paints,
            look,
            fault: None,
            drawings: None,
            providers: Vec::new(),
        };
        let framed = taji_brokerage::read::decode_ipc(&slice.ipc(0..batch.num_rows())).unwrap();
        let schema = framed.schema();
        assert!(schema.field_with_name("fill:0").is_err());
        let got = slots(&framed, "fill:1");
        let want: Vec<Option<u8>> = (0..batch.num_rows())
            .map(|i| {
                def.fill_paint(1)
                    .unwrap()
                    .slot(&columns, Candle::default(), &Value::Null, i)
            })
            .collect();
        assert_eq!(got, want);
        assert!(got.contains(&Some(0)) && got.contains(&Some(1)));
    }

    fn binding_mut(engine: &mut ChartEngine, id: ObjectId) -> &mut IndicatorBinding {
        engine
            .chart_objects_mut()
            .objects
            .get_mut(&id)
            .unwrap()
            .as_any_mut()
            .downcast_mut::<IndicatorBinding>()
            .unwrap()
    }

    fn batch_of(store: &Store, id: ObjectId) -> RecordBatch {
        let bytes = store.read(id).unwrap().ipc(id, None, None);
        taji_brokerage::read::decode_ipc(&bytes).unwrap()
    }

    #[test]
    fn a_style_edit_changes_the_look_alone_and_pushes_it_whole() {
        let macd_params = (defs::by_name("macd").unwrap().defaults)();
        let rsi_params = (defs::by_name("rsi").unwrap().defaults)();
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let (mut engine, ids) = engine(
            &ohlcv(200),
            &[
                ("macd", &macd_params.to_string()),
                ("rsi", &rsi_params.to_string()),
            ],
        );
        pass(&mut store, &[(1, &engine)], Instant::now());
        let before: Vec<RecordBatch> = ids.iter().map(|&id| batch_of(&store, id)).collect();
        let keys: Vec<Key> = ids.iter().map(|id| store.bound[id].key.clone()).collect();
        let generations: Vec<u64> = keys.iter().map(|k| store.instances[k].generation).collect();
        let sinks = Sinks::default();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        sinks.watch("desk/d/chart".into(), tx);
        sinks.push(&mut store, |_| Some(Some(1)));
        while rx.try_recv().is_ok() {}

        let mut macd = macd_params.clone();
        macd["style"] = json!({
            "plots": {
                "hist": {"colors": ["#000000", "#111111", "#222222", "#333333"], "kind": "histogram"},
                "signal": {"visible": false},
            },
            "levels": [{"color": "#ABCDEF", "visible": false}],
            "precision": 4,
        });
        let mut rsi = rsi_params.clone();
        rsi["style"] = json!({
            "plots": {"rsi": {"color": "UP", "width": 3}},
            "fills": [{"colors": ["down"], "alpha": 0.5, "visible": false}],
            "show": {"values": false, "scale_labels": false},
        });
        binding_mut(&mut engine, ids[0]).params = macd;
        binding_mut(&mut engine, ids[1]).params = rsi;
        pass(&mut store, &[(1, &engine)], Instant::now());

        let after: Vec<RecordBatch> = ids.iter().map(|&id| batch_of(&store, id)).collect();
        for (b, a) in before.iter().zip(&after) {
            for (i, field) in b.schema().fields().iter().enumerate() {
                if let Some(want) = b.column(i).as_any().downcast_ref::<Float64Array>() {
                    let want: Vec<f64> = want.iter().map(|v| v.unwrap_or(f64::NAN)).collect();
                    bitwise(&floats(a, field.name()), &want);
                }
            }
        }
        assert_eq!(
            slots(&before[0], "hist:color"),
            slots(&after[0], "hist:color")
        );
        let now: Vec<Key> = ids.iter().map(|id| store.bound[id].key.clone()).collect();
        assert_eq!(now, keys, "the instance key is unchanged");
        let gens: Vec<u64> = keys.iter().map(|k| store.instances[k].generation).collect();
        assert_eq!(gens, generations, "no recompute");

        let (macd, rsi) = (after[0].schema(), after[1].schema());
        let field = |s: &Schema, n: &str| owned(s.field_with_name(n).unwrap().metadata());
        let hist = field(&macd, "hist");
        assert_eq!(hist["kind"], "histogram");
        assert_eq!(hist["color"], "#000000");
        assert_eq!(
            hist["colors"],
            r##"["#000000","#111111","#222222","#333333"]"##
        );
        assert_eq!(field(&macd, "signal")["visible"], "false");
        assert!(!field(&macd, "macd").contains_key("visible"));
        let meta = owned(macd.metadata());
        assert_eq!(
            json_of(&meta, "levels"),
            json!([{"value": 0.0, "color": "#abcdef", "title": "Zero", "line": "dashed", "visible": false}])
        );
        assert_eq!(meta["precision"], "4");
        let line = field(&rsi, "rsi");
        assert_eq!(
            (line["color"].as_str(), line["width"].as_str()),
            ("up", "3")
        );
        let meta = owned(rsi.metadata());
        assert_eq!(
            json_of(&meta, "fills"),
            json!([
                {"between": {"levels": [0, 2]}, "title": "RSI Background Fill", "colors": ["down"], "alpha": 0.5, "visible": false},
                {"between": {"plots": [2, 3]}, "title": "Bollinger Bands Background Fill", "colors": ["#4caf50"], "alpha": 0.1},
            ])
        );
        assert_eq!(
            json_of(&meta, "show"),
            json!({"values": false, "inputs": true, "scale_labels": false, "lines": true, "boxes": true, "labels": true, "tables": true, "interval": true})
        );
        assert!(!meta.contains_key("precision"));

        sinks.push(&mut store, |_| Some(Some(1)));
        let pushed: Vec<Pushed> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        assert_eq!(pushed.len(), 2, "{pushed:?}");
        assert!(
            pushed.iter().all(|p| matches!(p, Pushed::Whole(_))),
            "{pushed:?}"
        );
    }

    /// A binding's style is what its batch serves; where it sets no
    /// precision, the one its def's source sets with `format.price`, if any.
    #[test]
    fn a_bindings_batch_serves_its_plot_and_level_styles_and_its_precision_over_the_defs() {
        let mut params = (defs::by_name("rsi").unwrap().defaults)();
        params["style"] = json!({
            "plots": {"rsi": {
                "kind": "step_diamonds", "price_line": true, "line": "dotted", "color": "#12345680",
            }},
            "levels": [{"value": 65.0, "line": "solid", "color": "#ABCDEF80"}],
        });
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let (engine, ids) = engine(
            &ohlcv(60),
            &[
                ("rsi", &params.to_string()),
                ("cci", "{}"),
                ("cci", r#"{"style": {"precision": 5}}"#),
                ("sma", "{}"),
            ],
        );
        pass(&mut store, &[(1, &engine)], Instant::now());
        let batch = batch_of(&store, ids[0]);
        let schema = batch.schema();
        let rsi = owned(schema.field_with_name("rsi").unwrap().metadata());
        assert_eq!(rsi["kind"], "step_diamonds");
        assert_eq!(rsi["color"], "#12345680");
        assert_eq!(
            (rsi["line"].as_str(), rsi["price_line"].as_str()),
            ("dotted", "true")
        );
        let levels = json_of(&owned(schema.metadata()), "levels");
        assert_eq!(
            levels[0],
            json!({"title": "RSI Upper Band", "value": 65.0, "color": "#abcdef80", "line": "solid"})
        );
        assert_eq!(levels[1]["value"], json!(50.0));
        assert_eq!(levels[1]["line"], "dashed");

        let precision = |k: usize| {
            owned(batch_of(&store, ids[k]).schema().metadata())
                .get("precision")
                .cloned()
        };
        assert_eq!(precision(1).as_deref(), Some("2"), "cci's own");
        assert_eq!(precision(2).as_deref(), Some("5"), "the style's over it");
        assert_eq!(precision(3), None, "sma sets none");
    }

    #[test]
    fn bindings_on_one_pane_share_an_instance_only_where_their_style_alone_differs() {
        let bars = ohlcv(200);
        let ema21 = ("ema", r#"{"period": 21}"#);
        let styled = (
            "ema",
            r##"{"period": 9, "style": {"plots": {"ema": {"color": "#123456", "width": 2}}}}"##,
        );
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let (engine, ids) = engine(&bars, &[VOLUME, EMA, ema21, styled]);
        pass(&mut store, &[(1, &engine)], Instant::now());
        assert_eq!(store.instance_count(), 3, "the styled EMA(9) is EMA(9)'s");
        for (id, spec) in ids.iter().zip([VOLUME, EMA, ema21, EMA]) {
            reads(&store, *id, &bars, &batch(spec, &bars));
        }
        let (a, b) = (store.read(ids[1]).unwrap(), store.read(ids[3]).unwrap());
        assert_eq!(a.look.outputs[0].color, "#2962ff");
        assert_eq!(
            (b.look.outputs[0].color.as_str(), b.look.outputs[0].width),
            ("#123456", 2)
        );
    }

    /// A `style` and an `offset` are drawn, not computed: an edit of either
    /// keeps the same instance, a faulted binding's too. The `offset` setting
    /// moves every plot's served offset, a def's own plus the setting.
    #[test]
    fn a_style_or_offset_edit_recomputes_nothing_and_an_offset_shifts_every_plots_served_one() {
        let missing = json!({"source": {"binding": "missing", "plot": "x"}});
        let params = (defs::by_name("alligator").unwrap().defaults)();
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let (mut engine, ids) = engine(
            &ohlcv(200),
            &[
                ("alligator", &params.to_string()),
                ("sma", &missing.to_string()),
                ("donchian", r#"{"offset": 3}"#),
            ],
        );
        pass(&mut store, &[(1, &engine)], Instant::now());
        assert!(store.read(ids[1]).unwrap().fault.is_some());
        let faulted = store.bound[&ids[1]].key.clone();
        let before = batch_of(&store, ids[0]);
        let key = store.bound[&ids[0]].key.clone();
        let inst = &store.instances[&key];
        let was = (inst.born, inst.generation, inst.recomputes);

        let mut styled = missing.clone();
        styled["style"] = json!({"precision": 4});
        binding_mut(&mut engine, ids[1]).params = styled;
        let mut shifted = params.clone();
        shifted["offset"] = json!(-2);
        binding_mut(&mut engine, ids[0]).params = shifted;
        pass(&mut store, &[(1, &engine)], Instant::now());

        assert_eq!(store.bound[&ids[1]].key, faulted);
        assert_eq!(store.instance_count(), 3, "one a binding");
        let after = batch_of(&store, ids[0]);
        assert_eq!(
            store.bound[&ids[0]].key, key,
            "the instance key is unchanged"
        );
        let inst = &store.instances[&key];
        assert_eq!(
            (inst.born, inst.generation, inst.recomputes),
            was,
            "no recompute"
        );
        let offset = |b: &RecordBatch, n: &str| -> i32 {
            b.schema()
                .field_with_name(n)
                .unwrap()
                .metadata()
                .get("offset")
                .map_or(0, |o| o.parse().unwrap())
        };
        for plot in ["jaw", "teeth", "lips"] {
            bitwise(&floats(&after, plot), &floats(&before, plot));
            assert_eq!(offset(&after, plot), offset(&before, plot) - 2, "{plot}");
        }
        assert_eq!(offset(&after, "jaw"), 6);

        let schema = batch_of(&store, ids[2]).schema();
        for plot in ["basis", "upper", "lower"] {
            let field = schema.field_with_name(plot).unwrap();
            assert_eq!(field.metadata()["offset"], "3", "donchian {plot}");
        }
    }

    #[test]
    fn visibility_days_hides_on_a_daily_chart_and_shows_on_5m() {
        let ema = (
            "ema",
            r#"{"period": 9, "style": {"visibility": {"days": [2, 366]}}}"#,
        );
        let shown = |tf| {
            let mut store = Store::new(IndicatorHost::of(defs::DEFS));
            let (engine, ids) = engine(&ohlcv(60), &[ema]);
            let pane = Pane {
                id: 1,
                series: SubscriptionKey::new(crate::it("equity:AAPL"), tf),
                engine: &engine,
                live: true,
            };
            store.pass(&[pane], &[], Instant::now());
            let meta = owned(batch_of(&store, ids[0]).schema().metadata());
            json_of(&meta, "show")["interval"].clone()
        };
        assert_eq!(shown(Timeframe::Daily), json!(false));
        assert_eq!(shown(Timeframe::FiveMinute), json!(true));
    }

    fn frozen_and_live(store: &mut Store, frozen: &ChartEngine, live: &ChartEngine) {
        let panes = [
            Pane {
                id: 1,
                series: key(),
                engine: frozen,
                live: false,
            },
            Pane {
                id: 2,
                series: key(),
                engine: live,
                live: true,
            },
        ];
        store.pass(&panes, &[], Instant::now());
    }

    /// A frozen pane's binding is its own instance, which a live pane's close
    /// leaves alone. Rebound to another window it keeps its key, and
    /// recomputes once the pane's bars differ from those it was built from.
    #[test]
    fn a_frozen_panes_instance_is_its_own_and_reads_the_window_it_is_rebound_to() {
        let at = |start: i64| -> Vec<OHLCV> {
            ohlcv(80)
                .into_iter()
                .enumerate()
                .map(|(i, o)| OHLCV {
                    time: start + i as i64 * 60,
                    ..o
                })
                .collect()
        };
        let (march, june) = (at(1_709_548_200), at(1_717_421_400));
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let (mut frozen, f) = engine(&march[..70], &[EMA]);
        let (mut live, l) = engine(&march[..70], &[EMA]);
        frozen_and_live(&mut store, &frozen, &live);
        assert_eq!(store.instance_count(), 2);
        reads(&store, f[0], &march[..70], &batch(EMA, &march[..70]));

        self::live(&mut store, &mut live, march[70], true);
        reads(&store, l[0], &march[..71], &batch(EMA, &march[..71]));
        reads(&store, f[0], &march[..70], &batch(EMA, &march[..70]));

        frozen.set_data(june[..70].to_vec());
        frozen_and_live(&mut store, &frozen, &live);
        reads(&store, f[0], &june[..70], &batch(EMA, &june[..70]));
    }

    #[test]
    fn a_load_the_pane_kept_out_is_no_reload() {
        let load = DataMessage::AtomicLoad {
            bars: ohlcv(3),
            source: crate::data::BarSource::Store,
            request_id: 1,
            key: key(),
        };
        assert!(Event::of(&load, true).is_none());
        assert!(matches!(Event::of(&load, false), Some(Event::Reload)));
    }

    /// 15m bars 04:00-20:00 ET over the first 20 trading weekdays of January
    /// 2024 (EST, UTC-5), a seeded random walk.
    fn eth() -> Vec<OHLCV> {
        let jan1 = 1_704_067_200; // 2024-01-01 00:00 UTC, a Monday.
        let days = (2..=31).filter(|d| (d - 1) % 7 < 5 && *d != 15).take(20);
        let times: Vec<i64> = days
            .flat_map(|d| (0..64).map(move |k| jan1 + (d - 1) * 86_400 + 9 * 3600 + k * 900))
            .collect();
        ohlcv(times.len())
            .into_iter()
            .zip(times)
            .map(|(o, time)| OHLCV { time, ..o })
            .collect()
    }

    #[test]
    fn every_def_streams_as_its_batch() {
        let bars = eth();
        let series = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::FifteenMinute);
        let mut engine = ChartEngine::new(800.0, 600.0);
        engine.set_data(bars.clone());
        let ids: Vec<(ObjectId, &Def)> = defs::DEFS
            .iter()
            .map(|def| {
                let b = binding_as(ObjectId::new(), (def.name, &(def.defaults)().to_string()));
                let id = b.id;
                engine.chart_objects_mut().add(Box::new(b)).expect("seats");
                (id, def)
            })
            .collect();
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let pane = Pane {
            id: 1,
            series,
            engine: &engine,
            live: true,
        };
        store.pass(&[pane], &[], Instant::now());

        for (id, def) in ids {
            let params = (def.defaults)();
            let want = compute(def, &bars, 900, true, &params);
            let read = store
                .read(id)
                .unwrap_or_else(|| panic!("{} reads", def.name));
            assert_eq!(read.columns.len(), def.plots.len(), "{}", def.name);
            if !(def.products)(&params).is_empty() {
                // No product read answers here: it computes nothing.
                assert!(read.columns.iter().all(|c| c.is_empty()), "{}", def.name);
                continue;
            }
            for (p, (got, want)) in read.columns.iter().zip(&want).enumerate() {
                assert_eq!(got.len(), want.len(), "{} plot {p}", def.name);
                for (i, (g, w)) in got.iter().zip(want).enumerate() {
                    assert!(
                        g.is_nan() == w.is_nan()
                            && (w.is_nan() || (g - w).abs() <= 1e-9 * w.abs().max(1.0)),
                        "{} plot {p} row {i}: {g} vs {w}",
                        def.name
                    );
                }
            }
        }
    }

    fn msft() -> SubscriptionKey {
        SubscriptionKey::new(crate::it("equity:MSFT"), Timeframe::OneMinute)
    }

    fn watching(slot: u8, series: SubscriptionKey, (name, params): (&str, &str)) -> Watched {
        Watched {
            watch: uuid::Uuid::nil(),
            slot,
            desk: DeskId::new(),
            series,
            reads: Reads::Plot {
                definition: name.into(),
                params: serde_json::from_str(params).unwrap(),
            },
        }
    }

    /// A store holding listeners, watching RSI on MSFT, after one pass with no
    /// panes: the store and its holder's request id.
    fn holding() -> (Store, u64) {
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        store.set_subscriber(crate::data::Subscriber::none());
        store.set_watched(vec![watching(0, msft(), RSI)]);
        store.pass(&[], &[], Instant::now());
        let id = store.held_request(&msft()).expect("a holder");
        (store, id)
    }

    /// A holder reads no further than its reach until a live pane is panned
    /// past it, then back to where that pane looks, until its history ends.
    #[test]
    fn a_holder_reads_back_to_where_a_panned_pane_looks() {
        let (mut store, id) = holding();
        let all = ohlcv(400);
        assert!(store.hear(&loaded(id, &all[200..])));
        let (mut engine, _) = engine(&all, &[]);
        // As the kernel fits a load.
        engine.zoom_to_latest_day();
        store.set_watched(vec![watching(0, msft(), RSI)]);
        pass(&mut store, &[(1, &engine)], Instant::now());
        assert!(!store.held_asking(&msft()), "a chart left alone");

        engine
            .set_visible_time_window(all[250].time, all[350].time)
            .expect("in the extent");
        store.set_watched(vec![watching(0, msft(), RSI)]);
        pass(&mut store, &[(1, &engine)], Instant::now());
        assert!(
            store.held_asking(&msft()),
            "panned past the holder's first bar"
        );

        let answer = |bars: &[OHLCV], exhausted| DataMessage::DeepHistory {
            bars: bars.to_vec(),
            exhausted,
            refused: None,
            scroll: true,
            more: false,
            source: crate::data::BarSource::Store,
            request_id: id,
            key: msft(),
        };
        assert!(store.hear(&answer(&all[100..200], false)));
        assert_eq!(
            store.held[&msft()]
                .engine
                .bars()
                .first()
                .map(|bar| bar.time),
            Some(all[100].time)
        );
        store.set_watched(vec![watching(0, msft(), RSI)]);
        pass(&mut store, &[(1, &engine)], Instant::now());
        assert!(!store.held_asking(&msft()), "it holds that far back");

        engine
            .set_visible_time_window(all[100].time, all[200].time)
            .expect("in the extent");
        store.set_watched(vec![watching(0, msft(), RSI)]);
        pass(&mut store, &[(1, &engine)], Instant::now());
        assert!(store.held_asking(&msft()), "panned further");
        assert!(store.hear(&answer(&[], true)));
        store.set_watched(vec![watching(0, msft(), RSI)]);
        pass(&mut store, &[(1, &engine)], Instant::now());
        assert!(!store.held_asking(&msft()), "its history ended");
    }

    fn loaded(request_id: u64, bars: &[OHLCV]) -> DataMessage {
        loaded_on(&msft(), request_id, bars)
    }

    fn loaded_on(series: &SubscriptionKey, request_id: u64, bars: &[OHLCV]) -> DataMessage {
        DataMessage::AtomicLoad {
            bars: bars.to_vec(),
            source: crate::data::BarSource::Store,
            request_id,
            key: series.clone(),
        }
    }

    fn updated(request_id: u64, bar: OHLCV, is_closed: bool) -> DataMessage {
        updated_on(&msft(), request_id, bar, is_closed)
    }

    fn updated_on(
        series: &SubscriptionKey,
        request_id: u64,
        bar: OHLCV,
        is_closed: bool,
    ) -> DataMessage {
        DataMessage::BarUpdate {
            snapshots: vec![BarSnapshot {
                symbol: series.symbol.to_string(),
                timeframe: series.timeframe,
                bar,
                is_closed,
            }],
            request_id,
            key: series.clone(),
            provider: taji_alpaca::provider(),
        }
    }

    /// `spec`'s step over `bars` on `series`, every bar closed.
    fn stream(spec: (&str, &str), series: &SubscriptionKey, bars: &[OHLCV]) -> Vec<Vec<f64>> {
        stream_over(spec, series, bars, None)
    }

    /// [`stream`] reading `src[i]` at bar `i`, else the def's source.
    fn stream_over(
        (name, params): (&str, &str),
        series: &SubscriptionKey,
        bars: &[OHLCV],
        src: Option<&[f64]>,
    ) -> Vec<Vec<f64>> {
        let def = defs::by_name(name).expect("a built-in");
        let mut step = (def.make)(&serde_json::from_str(params).unwrap()).expect("its params make");
        let mut calendars = Calendars::default();
        let bars = bars_of(
            calendars.of(&series.symbol, series.session),
            series.timeframe.seconds(),
            bars,
        );
        let mut cols = vec![Vec::new(); def.plots.len()];
        for (i, b) in bars.iter().enumerate() {
            step.next(b, src.map_or_else(|| def.source.of(b), |src| src[i]));
            step.commit();
            for (col, v) in cols.iter_mut().zip(step.outputs()) {
                col.push(*v);
            }
        }
        cols
    }

    fn bitwise(got: &[f64], want: &[f64]) {
        assert_eq!(got.len(), want.len());
        for (i, (g, w)) in got.iter().zip(want).enumerate() {
            assert_eq!(g.to_bits(), w.to_bits(), "row {i}: {g} vs {w}");
        }
    }

    fn rsi_rows(store: &Store) -> (Vec<f64>, bool) {
        let (rows, forming) = store
            .watched(uuid::Uuid::nil(), 0, "rsi")
            .expect("rows")
            .expect("computes");
        (rows.to_vec(), forming)
    }

    /// A watched series no pane carries is fed by its holder's messages alone:
    /// another listener's load is not taken, and no rows stand before its own.
    /// The pipeline sends each message once per listener, so the store hears a
    /// bar once per pane on its key: a holder hearing each twice reads as once.
    #[test]
    fn a_watched_series_no_pane_carries_reads_its_holders_messages_heard_once_or_twice() {
        let all = ohlcv(60);
        for times in [1, 2] {
            let (mut store, id) = holding();
            let hear = |store: &mut Store, msg: &DataMessage| {
                for _ in 0..times {
                    assert!(store.hear(msg), "heard {times} times");
                }
            };
            assert!(
                !store.hear(&loaded(id + 1, &ohlcv(30))),
                "another listener's"
            );
            assert!(!store.held.get(&msft()).unwrap().loaded);
            assert!(
                store.watched(uuid::Uuid::nil(), 0, "rsi").is_none(),
                "no rows before the load"
            );
            hear(&mut store, &loaded(id, &all[..50]));
            let (rows, forming) = rsi_rows(&store);
            bitwise(&rows, &stream(RSI, &msft(), &all[..50])[0]);
            assert!(!forming);

            hear(&mut store, &updated(id, tick(&all[50], 90.0), false));
            let (rows, forming) = rsi_rows(&store);
            assert_eq!((rows.len(), forming), (51, true), "heard {times} times");
            for (i, o) in all.iter().enumerate().take(52).skip(50) {
                let c = px::to_f64(o.close);
                hear(&mut store, &updated(id, tick(o, c + 3.0), false));
                hear(&mut store, &updated(id, tick(o, c - 2.0), false));
                hear(&mut store, &updated(id, *o, true));
                let (rows, forming) = rsi_rows(&store);
                assert!(!forming, "heard {times} times: bar {i}");
                bitwise(&rows, &stream(RSI, &msft(), &all[..=i])[0]);
            }
        }
    }

    /// A holder reaches back the sessions its instances' `min_sessions`
    /// asks, as a pane's history floor does; one asking none, its own span.
    #[test]
    fn a_holders_first_load_reaches_its_instances_min_sessions() {
        let from = |spec: (&str, &str)| {
            let (subscriber, mut rx) = crate::data::Subscriber::capturing();
            let mut store = Store::new(IndicatorHost::of(defs::DEFS));
            store.set_subscriber(subscriber);
            store.set_watched(vec![watching(0, msft(), spec)]);
            store.pass(&[], &[], Instant::now());
            match rx.try_recv() {
                Ok(crate::data::DataCommand::Subscribe { from, .. }) => from,
                _ => panic!("a subscribe"),
            }
        };
        assert_eq!(from(RSI), None);
        let now = taji_types::clock::now().as_second();
        let reach = from(("relative_volume", "{}")).expect("a reach");
        assert!(
            now - reach > 11 * 86_400,
            "12 sessions back: {}",
            now - reach
        );
    }

    #[test]
    fn a_series_has_a_holder_only_while_it_is_watched_and_no_live_pane_carries_it() {
        // A key a pane's binding holds: none opens, and the slot reads the pane's rows.
        let all = ohlcv(60);
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        store.set_subscriber(crate::data::Subscriber::none());
        store.set_watched(vec![watching(0, key(), RSI)]);
        let (carrying, ids) = engine(&all, &[RSI]);
        pass(&mut store, &[(1, &carrying)], Instant::now());
        assert_eq!(store.held_request(&key()), None, "a pane carries it");
        assert_eq!(store.instance_count(), 1);
        let (rows, _) = rsi_rows(&store);
        bitwise(&rows, store.read(ids[0]).unwrap().columns[0]);

        // A live pane comes onto a held series.
        let (mut store, _) = holding();
        let (bare, _) = engine(&ohlcv(30), &[]);
        let pane = Pane {
            id: 1,
            series: msft(),
            engine: &bare,
            live: true,
        };
        store.pass(&[pane], &[], Instant::now());
        assert_eq!(store.held_request(&msft()), None, "a pane took it over");

        // A held series is watched no more: its instance outlives the holder by the grace.
        let (mut store, _) = holding();
        store.set_watched(vec![]);
        let t0 = Instant::now();
        store.pass(&[], &[], t0);
        assert_eq!(store.held_request(&msft()), None, "unwatched");
        assert_eq!(store.instance_count(), 1);
        store.pass(&[], &[], t0 + GRACE + Duration::from_secs(1));
        assert_eq!(store.instance_count(), 0);
    }

    #[test]
    fn an_unknown_definition_or_plot_answers_why() {
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        store.set_watched(vec![
            watching(0, msft(), ("nope", "{}")),
            watching(1, msft(), RSI),
        ]);
        store.pass(&[], &[], Instant::now());
        let nil = uuid::Uuid::nil();
        assert_eq!(
            store.watched(nil, 0, "rsi"),
            Some(Err("no indicator nope".into()))
        );
        assert_eq!(
            store.watched(nil, 1, "nope"),
            Some(Err("no plot nope".into()))
        );
        assert_eq!(
            store.held_request(&msft()),
            None,
            "no subscriber, no holders"
        );
    }

    /// As `turn` hands `msg` to the store: a holder's, else through the panes
    /// holding its id (`loads`), after they apply it to `engine`.
    fn hand(store: &mut Store, engine: &mut ChartEngine, msg: &DataMessage, loads: &[bool]) {
        if store.hear(msg) {
            return;
        }
        if let (false, DataMessage::BarUpdate { snapshots, .. }) = (loads.is_empty(), msg) {
            for s in snapshots {
                if s.is_closed {
                    engine.append_bar(s.bar);
                } else {
                    engine.update_bar(s.bar);
                }
            }
        }
        if let Some(event) = Event::of_panes(msg, loads) {
            store.event(&msft(), &event, engine.bars(), !engine.last_bar_is_closed());
        }
    }

    /// A pane takes a holder's series over and the pass drops the holder; its
    /// late messages reach `turn` with no pane holding their id, before the
    /// pane's copies. They feed nothing: the rows equal a pane-only run's.
    #[test]
    fn a_dropped_holders_late_messages_feed_nothing() {
        let all = ohlcv(52);
        let c = |o: &OHLCV| px::to_f64(o.close);
        let first = tick(&all[50], c(&all[50]) + 3.0);
        let later = [
            (tick(&all[50], c(&all[50]) - 2.0), false),
            (all[50], true),
            (tick(&all[51], c(&all[51]) + 1.0), false),
            (all[51], true),
        ];
        let (mut handed, h) = holding();
        handed.hear(&loaded(h, &all[..50]));
        handed.hear(&updated(h, first, false));
        let mut alone = Store::new(IndicatorHost::of(defs::DEFS));
        alone.set_watched(vec![watching(0, msft(), RSI)]);
        // The pane's load: the shared history, the forming bar in it.
        let loaded_pane = || {
            let mut engine = ChartEngine::new(800.0, 600.0);
            engine.set_data(all[..50].to_vec());
            engine.update_bar(first);
            engine
        };
        let (mut a, mut b) = (loaded_pane(), loaded_pane());
        for (store, engine) in [(&mut handed, &a), (&mut alone, &b)] {
            let pane = Pane {
                id: 1,
                series: msft(),
                engine,
                live: true,
            };
            store.pass(&[pane], &[], Instant::now());
        }
        assert_eq!(handed.held_request(&msft()), None, "the pane took over");
        let same = |x: &Store, y: &Store| {
            let (x, y) = (rsi_rows(x), rsi_rows(y));
            assert_eq!(x.1, y.1);
            bitwise(&x.0, &y.0);
        };
        same(&handed, &alone);
        for &(bar, closed) in &later {
            hand(&mut handed, &mut a, &updated(h, bar, closed), &[]);
            same(&handed, &alone);
        }
        let pane = h + 1;
        for &(bar, closed) in &later {
            hand(&mut handed, &mut a, &updated(pane, bar, closed), &[true]);
            hand(&mut alone, &mut b, &updated(pane, bar, closed), &[true]);
            same(&handed, &alone);
        }
        bitwise(&rsi_rows(&alone).0, &stream(RSI, &msft(), &all)[0]);
    }

    const RSI_RS: &str = include_str!("../../taji-script/examples/rsi.rs");

    /// A version held on no manifest that compiles when it is bound (it failed
    /// at boot for a reason since gone) faults `compile`, and panics nothing.
    #[test]
    fn heavy_a_version_that_failed_at_boot_and_compiles_at_bind_is_a_fault() {
        let version = Version {
            name: "rsi".into(),
            n: 1,
            source: RSI_RS.into(),
            manifest: None,
            held: None,
        };
        let fault = uncompiled(&version);
        assert_eq!(
            (fault.kind, fault.message.as_str(), fault.line),
            (
                Some("compile"),
                "did not compile when Taji started and does now: restart Taji to load it",
                None
            )
        );
    }
    const CROSS_RS: &str = include_str!("../../taji-script/examples/rsi_ma_cross.rs");
    const MACD_COLORS_RS: &str = include_str!("../../taji-script/examples/macd_colors.rs");
    const ANCHORED_VWAP_RS: &str = include_str!("../../taji-script/examples/anchored_vwap.rs");
    const ZIGZAG_RS: &str = include_str!("../../taji-script/examples/zigzag.rs");
    /// A script with no plot that draws nothing.
    const BLANK: &str = r#"use taji::*;

#[derive(Clone)]
pub struct Blank;

impl Indicator for Blank {
    const NAME: &'static str = "Blank";
    const PANE: Pane = Pane::Price;
    fn new(_: &mut Declare) -> Self {
        Blank
    }
    fn next(&mut self, _: &Bar, _: &Ctx, _: &mut Out<'_>) {}
}

taji::export!(Blank);
"#;

    /// `o` moved `by` past both its high and its low.
    fn swung(o: &OHLCV, by: f64) -> OHLCV {
        OHLCV {
            high: o.high + d(by),
            low: o.low - d(by),
            ..*o
        }
    }

    /// `source` as `name@n`, its manifest the lane's.
    pub(crate) fn version(name: &str, n: u32, source: &str) -> Version {
        let manifest = Lane::shared()
            .compile(source)
            .expect("the source compiles")
            .manifest;
        Version {
            name: name.into(),
            n,
            source: source.into(),
            manifest: Some(manifest),
            held: None,
        }
    }

    /// A store resolving customs on one Desk, and the two.
    pub(crate) fn scripted(
        versions: &[(&str, u32, &str)],
    ) -> (Store, Arc<taji_indicators_host::customs::Customs>, DeskId) {
        let host = IndicatorHost::of(defs::DEFS);
        let (customs, desk) = (host.customs.clone(), DeskId::new());
        for &(name, n, source) in versions {
            customs.insert(Some(desk), version(name, n, source));
        }
        let mut store = Store::new(host);
        store.set_desk(Some(desk));
        // Its scripts share a wall-clock budget, past which a slow machine puts one off.
        store.set_script_budget(Duration::MAX);
        (store, customs, desk)
    }

    /// An alert pinned to a plugin's script at its plugin's version reads
    /// that version alone: after an upgrade it says so, as a deleted custom
    /// does, never computing the new script.
    #[test]
    fn heavy_a_watched_plugin_script_pinned_at_a_version_no_longer_installed_answers_why() {
        let host = IndicatorHost::of(defs::DEFS);
        let plugin = |version_word: &str| {
            let owner = taji_indicators_host::Owner {
                plugin: "taji-gex".into(),
                version: version_word.into(),
                enabled: Arc::new(|| Ok(())),
            };
            host.replug(vec![(version("rsi_plug", 1, RSI_RS), owner)], Vec::new());
        };
        plugin("0.1.0");
        let mut store = Store::new(host.clone());
        store.set_watched(vec![watching(0, msft(), ("rsi_plug@0.1.0", "{}"))]);
        store.pass(&[], &[], Instant::now());
        let nil = uuid::Uuid::nil();
        assert_eq!(store.watched(nil, 0, "rsi"), None, "awaits its bars");
        plugin("0.2.0");
        store.pass(&[], &[], Instant::now());
        assert_eq!(
            store.watched(nil, 0, "rsi"),
            Some(Err("rsi_plug has no version 0.1.0: it has 0.2.0".into()))
        );
    }

    /// A binding of `definition` over `params` seated on `engine`, by id.
    fn seat(engine: &mut ChartEngine, definition: &str, params: Value) -> ObjectId {
        seat_as(engine, ObjectId::new(), definition, params)
    }

    pub(crate) fn seat_as(
        engine: &mut ChartEngine,
        id: ObjectId,
        definition: &str,
        params: Value,
    ) -> ObjectId {
        let source = ChartObjectSource {
            owner: ObjectOwner::Builtin,
            desk_id: DeskId::new(),
            model: None,
            turn_id: None,
        };
        let b = IndicatorBinding {
            def: defs::resolve(definition),
            ..IndicatorBinding::new(id, source, definition.into(), params)
        };
        engine.chart_objects_mut().add(Box::new(b)).expect("seats");
        id
    }

    /// `source` at its defaults over `bars`, every bar closed, straight off the lane.
    fn lane_batch(source: &str, bars: &[OHLCV]) -> Vec<Vec<f64>> {
        let lane = Lane::shared();
        let def = lane.compile(source).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        let mut sessions = Sessions::new(SessionSpec::US);
        let bars = bars_of(&mut sessions, key().timeframe.seconds(), bars);
        let cols = lane.history(id, &bars, &[], false).unwrap().values;
        lane.drop_instance(id);
        cols
    }

    /// `custom`'s first column against `builtin`'s, row for row: the largest
    /// relative difference, asserted within 1e-9.
    fn worst_gap(store: &Store, builtin: ObjectId, custom: ObjectId) -> f64 {
        let (b, c) = (store.read(builtin).unwrap(), store.read(custom).unwrap());
        assert_eq!(b.times, c.times);
        let mut worst = 0.0_f64;
        for (i, (&w, &g)) in b.columns[0].iter().zip(c.columns[0]).enumerate() {
            assert_eq!(w.is_nan(), g.is_nan(), "row {i}: {g} vs {w}");
            if w.is_nan() || w == g {
                continue;
            }
            let gap = (g - w).abs() / w.abs().max(g.abs());
            assert!(gap <= 1e-9, "row {i}: {g} vs {w}");
            worst = worst.max(gap);
        }
        worst
    }

    #[test]
    fn heavy_a_custom_rsi_streams_as_the_built_in() {
        let all = ohlcv(400);
        let (mut store, _, _) = scripted(&[("rsi_ts", 1, RSI_RS)]);
        let params = (defs::by_name("rsi").unwrap().defaults)().to_string();
        let (mut engine, ids) = engine(&all[..300], &[("rsi", &params)]);
        let custom = seat(&mut engine, "rsi_ts", json!({}));
        pass(&mut store, &[(1, &engine)], Instant::now());
        let mut worst = worst_gap(&store, ids[0], custom);
        for o in &all[300..] {
            let c = px::to_f64(o.close);
            for (bar, closed) in [
                (tick(o, c + 3.0), false),
                (tick(o, c - 2.0), false),
                (*o, true),
            ] {
                live(&mut store, &mut engine, bar, closed);
                worst = worst.max(worst_gap(&store, ids[0], custom));
            }
        }
        println!("custom rsi vs built-in: max relative difference {worst:e}");
        assert_eq!(store.read(custom).unwrap().times.len(), all.len());
    }

    /// `ctx.syminfo()` is the chart symbol's: a future's tick, multiplier and type reach the script and
    /// `text::to_string`'s `Fmt::Mintick` pads to that tick, while an equity's unknown type stays `None`.
    #[test]
    fn heavy_a_scripts_syminfo_is_its_charts_symbol() {
        const SYMINFO: &str = r#"use taji::*;

#[derive(Clone)]
pub struct Syminfo {
    tick: Plot,
    point: Plot,
    pad: Plot,
    id: Plot,
    kind: Plot,
    session: Plot,
}

fn len(s: &Option<String>) -> f64 {
    s.as_ref().map_or(-1.0, |s| s.len() as f64)
}

impl Indicator for Syminfo {
    const NAME: &'static str = "Syminfo";
    const PANE: Pane = Pane::Own;
    fn new(d: &mut Declare) -> Self {
        Syminfo {
            tick: d.plot("tick", Kind::Line),
            point: d.plot("point", Kind::Line),
            pad: d.plot("pad", Kind::Line),
            id: d.plot("id", Kind::Line),
            kind: d.plot("type", Kind::Line),
            session: d.plot("session", Kind::Line),
        }
    }
    fn next(&mut self, _: &Bar, ctx: &Ctx, out: &mut Out<'_>) {
        let i = ctx.syminfo();
        out.set(self.tick, if na(i.mintick) { -1.0 } else { i.mintick });
        out.set(self.point, if na(i.pointvalue) { -1.0 } else { i.pointvalue });
        let pad = text::to_string(1.5, text::Fmt::Mintick, i.mintick);
        out.set(self.pad, pad.len() as f64);
        out.set(self.id, len(&i.tickerid));
        out.set(self.kind, len(&i.kind));
        out.set(self.session, len(&i.session));
    }
}

taji::export!(Syminfo);
"#;
        let all = ohlcv(60);
        let last = |series: &SubscriptionKey| {
            let (mut store, _, _) = scripted(&[("syminfo", 1, SYMINFO)]);
            let (mut engine, _) = engine(&all, &[]);
            let id = seat(&mut engine, "syminfo", json!({}));
            pass_on(&mut store, series, &[(1, &engine)], Instant::now());
            let read = store.read(id).unwrap();
            read.columns
                .iter()
                .map(|c| *c.last().unwrap())
                .collect::<Vec<_>>()
        };
        let session = |series: &SubscriptionKey| series.session.wire().len() as f64;
        let euro = SubscriptionKey::new(crate::it("future:6EZ26"), Timeframe::OneMinute);
        assert_eq!(
            last(&euro),
            [0.00005, 125_000.0, 7.0, 12.0, 7.0, session(&euro)]
        );
        let apple = key();
        assert_eq!(last(&apple), [0.01, 1.0, 4.0, 11.0, -1.0, session(&apple)]);
    }

    /// After ticks then a close on each live bar, a script's columns, paints
    /// and drawings are a cold recompute's, bit for bit. A MACD's slots ride
    /// its rows. A VWAP anchored at a `time` of the kernel's feed is NaN before
    /// the first bar opening at or after `start` (UTC ms, `d.time`), one
    /// period from that bar and no later reset, the start falling on a live
    /// bar that ticks first; unset, the binding faults naming the input. A
    /// zigzag tick's lines are undone at the next tick and redone from the
    /// last close.
    #[test]
    fn heavy_a_scripts_rows_paints_and_drawings_after_ticks_and_a_close_are_a_recomputes() {
        let all = ohlcv(300);
        let start = json!({"start": all[290].time * 1000 - 1});
        let scripts = [
            ("macd_colors", 1, MACD_COLORS_RS),
            ("anchored_vwap", 1, ANCHORED_VWAP_RS),
            ("zigzag", 1, ZIGZAG_RS),
        ];
        let seated = |engine: &mut ChartEngine| {
            [
                seat(engine, "macd_colors", json!({})),
                seat(engine, "anchored_vwap", start.clone()),
                seat(engine, "zigzag", json!({"deviation": 1})),
            ]
        };
        let (mut store, _, _) = scripted(&scripts);
        let (mut warm_engine, _) = engine(&all[..250], &[]);
        let warm = seated(&mut warm_engine);
        let unset = seat(&mut warm_engine, "anchored_vwap", json!({}));
        pass(&mut store, &[(1, &warm_engine)], Instant::now());
        assert_eq!(
            store
                .read(unset)
                .unwrap()
                .fault
                .as_ref()
                .map(ToString::to_string)
                .as_deref(),
            Some(
                "params: set start: no default; the window picks confirm inputs on the chart (anchored_vwap@1)"
            )
        );
        let [macd, vwap, zigzag] = warm;
        let count = [macd, zigzag].map(|id| recomputes(&store, id));
        let mut moved = 0;
        for o in &all[250..] {
            let c = px::to_f64(o.close);
            for (bar, closed) in [
                (tick(o, c + 3.0), false),
                (tick(o, c - 2.0), false),
                (swung(o, 6.0), false),
                (swung(o, 3.0), false),
                (*o, true),
            ] {
                let before = store.read(zigzag).unwrap().drawings;
                live(&mut store, &mut warm_engine, bar, closed);
                moved += usize::from(store.read(zigzag).unwrap().drawings != before);
                let read = store.read(macd).unwrap();
                assert_eq!(read.paints[0].len(), read.times.len());
            }
        }
        let after = [macd, zigzag].map(|id| recomputes(&store, id));
        assert_eq!(after, count, "every event advanced");
        assert!(moved > 0, "no tick moved a line");

        let (mut cold_store, _, _) = scripted(&scripts);
        let (mut fresh, _) = engine(&all, &[]);
        let cold = seated(&mut fresh);
        pass(&mut cold_store, &[(1, &fresh)], Instant::now());
        for (warm, cold) in warm.into_iter().zip(cold) {
            let (got, want) = (store.read(warm).unwrap(), cold_store.read(cold).unwrap());
            assert_eq!(got.times, want.times);
        }
        let (got, want) = (store.read(macd).unwrap(), cold_store.read(cold[0]).unwrap());
        assert_eq!((got.paints.len(), want.paints.len()), (1, 1));
        bitwise(got.paints[0], want.paints[0]);
        for (g, w) in got.columns.iter().zip(&want.columns) {
            bitwise(g, w);
        }
        assert!(got.paints[0][280..].iter().all(|s| (0.0..4.0).contains(s)));
        assert_eq!(
            (got.look.outputs[0].kind, got.look.outputs[0].title.as_str()),
            ("columns", "Histogram")
        );

        let vwap_after = store.read(vwap).unwrap().columns[0];
        let vwap = cold_store.read(cold[1]).unwrap().columns[0];
        bitwise(vwap_after, vwap);
        assert!(vwap[..290].iter().all(|v| v.is_nan()));
        let hlc3 = |o: &OHLCV| (px::to_f64(o.high) + px::to_f64(o.low) + px::to_f64(o.close)) / 3.0;
        let (mut pv, mut v) = (0.0, 0.0);
        for (i, o) in all.iter().enumerate().skip(290) {
            pv += hlc3(o) * px::to_f64(o.volume);
            v += px::to_f64(o.volume);
            assert_eq!(
                vwap[i].to_bits(),
                (pv / v).to_bits(),
                "row {i}: one period, no reset"
            );
        }

        let drawings = cold_store.read(cold[2]).unwrap().drawings.expect("legs");
        assert!(drawings.matches("\"x1\"").count() >= 3, "{drawings}");
        assert_eq!(store.read(zigzag).unwrap().drawings, Some(drawings));
    }

    /// Ticks making new extremes on the forming bar move the last leg's end
    /// and add no line; after the close, `drawings` are a cold recompute's.
    #[test]
    fn heavy_a_zigzags_last_leg_follows_the_forming_bars_extremes() {
        let all = ohlcv(300);
        let params = json!({"deviation": 1});
        let (mut store, _, _) = scripted(&[("zigzag", 1, ZIGZAG_RS)]);
        let (mut warm_engine, _) = engine(&all[..299], &[]);
        let warm = seat(&mut warm_engine, "zigzag", params.clone());
        pass(&mut store, &[(1, &warm_engine)], Instant::now());
        let lines = |store: &Store| -> Vec<Value> {
            let drawings = store.read(warm).unwrap().drawings.clone().expect("legs");
            let drawings: Value = serde_json::from_str(&drawings).unwrap();
            drawings["lines"].as_array().unwrap().clone()
        };
        let before = lines(&store);
        assert!(before.len() >= 3, "{before:?}");
        let last = before.last().unwrap().clone();
        let (y1, end) = (last["y1"].as_f64().unwrap(), last["y2"].as_f64().unwrap());
        let up = end > y1;
        let o = all[299];
        let (high, low) = (px::to_f64(o.high), px::to_f64(o.low));
        for k in 1..=3 {
            let extreme = if up {
                end.max(high) + f64::from(k)
            } else {
                end.min(low) - f64::from(k)
            };
            let bar = if up {
                OHLCV {
                    high: d(extreme),
                    ..o
                }
            } else {
                OHLCV {
                    low: d(extreme),
                    ..o
                }
            };
            live(&mut store, &mut warm_engine, bar, false);
            let now = lines(&store);
            assert_eq!(now.len(), before.len(), "tick {k} added a line");
            assert_eq!(now[..now.len() - 1], before[..before.len() - 1], "tick {k}");
            let leg = now.last().unwrap();
            assert_eq!(
                (&leg["x1"], &leg["y1"]),
                (&last["x1"], &last["y1"]),
                "tick {k}"
            );
            assert_eq!(leg["x2"].as_i64(), Some(o.time), "tick {k}");
            let y2 = leg["y2"].as_f64().unwrap();
            assert_eq!(
                y2.to_bits(),
                extreme.to_bits(),
                "tick {k}: {y2} vs {extreme}"
            );
        }
        live(&mut store, &mut warm_engine, o, true);

        let (mut cold_store, _, _) = scripted(&[("zigzag", 1, ZIGZAG_RS)]);
        let (mut fresh, _) = engine(&all, &[]);
        let cold = seat(&mut fresh, "zigzag", params);
        pass(&mut cold_store, &[(1, &fresh)], Instant::now());
        let (got, want) = (store.read(warm).unwrap(), cold_store.read(cold).unwrap());
        assert!(got.drawings.is_some());
        assert_eq!(got.drawings, want.drawings);
    }

    /// A zero-output custom holds a row per bar and no column; its frame is
    /// `start_dt` and its drawings, which a Rows slice after a tick carries.
    /// It is no plot source.
    #[test]
    fn heavy_a_zero_output_custom_streams_start_dt_and_its_drawings_and_no_plot() {
        let all = ohlcv(200);
        let (mut store, _, _) = scripted(&[("zigzag", 1, ZIGZAG_RS), ("blank", 1, BLANK)]);
        let (mut engine, _) = engine(&all[..199], &[]);
        let zigzag = seat(&mut engine, "zigzag", json!({"deviation": 1}));
        let blank = seat(&mut engine, "blank", json!({}));
        let sma = seat(
            &mut engine,
            "sma",
            reading(zigzag, "zigzag", json!({"period": 9})),
        );
        pass(&mut store, &[(1, &engine)], Instant::now());
        for id in [zigzag, blank] {
            let read = store.read(id).unwrap();
            assert_eq!(read.times.len(), 199);
            assert!(read.columns.is_empty() && read.paints.is_empty());
            assert!(read.fault.is_none());
        }
        let read = store.read(sma).unwrap();
        assert_eq!(
            read.fault.as_ref().map(ToString::to_string).as_deref(),
            Some("source: Zig Zag has no plot zigzag")
        );
        assert!(read.times.is_empty());
        let framed = |id| {
            taji_brokerage::read::decode_ipc(&store.read(id).unwrap().ipc(id, None, None)).unwrap()
        };
        let (z, b) = (framed(zigzag), framed(blank));
        for batch in [&z, &b] {
            let schema = batch.schema();
            let names: Vec<&str> = schema.fields().iter().map(|f| f.name().as_str()).collect();
            assert_eq!(names, ["start_dt"]);
            assert_eq!(batch.num_rows(), 199);
        }
        let drawings = store.read(zigzag).unwrap().drawings.clone().unwrap();
        assert_eq!(z.schema().metadata()["drawings"], *drawings);
        assert!(!b.schema().metadata().contains_key("drawings"));

        let mut held = store.read(zigzag).unwrap().slice(zigzag, i64::MIN);
        store.drain_changed();
        live(&mut store, &mut engine, swung(&all[199], 40.0), false);
        let from = changed(&mut store)
            .into_iter()
            .find(|(id, _)| *id == zigzag)
            .expect("the tick changed it")
            .1;
        let read = store.read(zigzag).unwrap();
        let ticked = read.drawings.clone().unwrap();
        assert_ne!(ticked, drawings, "the swing moved a leg");
        held.merge(read.slice(zigzag, from));
        assert_eq!(held.times.len(), 200);
        assert!(held.columns.is_empty());
        assert_eq!(held.drawings, Some(ticked));
    }

    /// A `calc` copy's drawings follow a tick of its calc series with no
    /// message on the chart's, and the binding is pushed.
    #[test]
    fn heavy_a_calc_copys_drawings_move_on_a_tick_of_its_calc_series_alone() {
        const LAST: &str = r#"use taji::*;

#[derive(Clone)]
pub struct Last {
    l: Option<Mark>,
}

impl Indicator for Last {
    const NAME: &'static str = "Last";
    const PANE: Pane = Pane::Price;
    fn new(d: &mut Declare) -> Self {
        d.drawings();
        Last { l: None }
    }
    fn next(&mut self, bar: &Bar, _: &Ctx, out: &mut Out<'_>) {
        let t = bar.time as f64;
        if let Some(m) = self.l
            && let Some(l) = out.edit_line(m)
        {
            l.x2 = t;
            l.y2 = bar.close;
            return;
        }
        let line = Line {
            x1: t,
            y1: bar.close,
            x2: t,
            y2: bar.close,
            xloc: XLoc::BarTime,
            ..Line::default()
        };
        self.l = Some(out.line(line));
    }
}

taji::export!(Last);
"#;
        let five: Vec<OHLCV> = regular(&DAYS, (9, 30), 300)
            .into_iter()
            .filter(|o| o.time <= et(25, 10, 55))
            .collect();
        let hour: Vec<OHLCV> = regular(&DAYS, (9, 30), 3600)
            .into_iter()
            .filter(|o| o.time <= et(25, 10, 30))
            .collect();
        let m = hour.len();
        let hours = spy(Timeframe::OneHour);
        let (mut store, _, _) = scripted(&[("last", 1, LAST)]);
        store.set_subscriber(crate::data::Subscriber::none());
        let (mut engine, _) = engine(&five, &[]);
        let id = seat(&mut engine, "last", json!({"calc": "1h"}));
        spy_pass(&mut store, &engine);
        let held = load_hours(&mut store, &engine, &hour[..m - 1]);
        let y2 = |store: &Store| {
            let drawings = store.read(id).unwrap().drawings.expect("a line");
            let d: Value = serde_json::from_str(&drawings).unwrap();
            d["lines"][0]["y2"].as_f64().unwrap()
        };
        for close in [97.0, 91.0] {
            store.drain_changed();
            assert!(store.hear(&updated_on(&hours, held, tick(&hour[m - 1], close), false)));
            assert_eq!(y2(&store), close);
            assert!(store.drain_changed().iter().any(|(b, _)| *b == id));
        }
    }

    /// A custom's fill from a plot to one of its levels runs to that level
    /// as the binding's style moves it.
    #[test]
    fn heavy_a_custom_fill_to_a_level_follows_the_levels_style() {
        const BAND: &str = r#"use taji::*;

#[derive(Clone)]
pub struct Band {
    v: Plot,
}

impl Indicator for Band {
    const NAME: &'static str = "Band";
    const PANE: Pane = Pane::Own;
    fn new(d: &mut Declare) -> Self {
        let v = d.plot("v", Kind::Line);
        d.levels("bands", &[30.0, 70.0]);
        let _ = d.fill_to("over", v, 70.0);
        Band { v }
    }
    fn next(&mut self, bar: &Bar, _: &Ctx, out: &mut Out<'_>) {
        out.set(self.v, bar.close);
    }
}

taji::export!(Band);
"#;
        let (mut store, _, _) = scripted(&[("band", 1, BAND)]);
        let (mut engine, _) = engine(&ohlcv(30), &[]);
        let moved = seat(
            &mut engine,
            "band",
            json!({"style": {"levels": [null, {"value": 75}]}}),
        );
        let plain = seat(&mut engine, "band", json!({}));
        pass(&mut store, &[(1, &engine)], Instant::now());
        let between = |id| store.read(id).unwrap().look.fills[0].between;
        assert_eq!(between(plain), Between::PlotAt(0, 70.0));
        assert_eq!(between(moved), Between::PlotAt(0, 75.0));
    }

    #[test]
    fn heavy_a_plots_unit_is_its_fields_metadata() {
        const NET: &str = r#"use taji::*;

#[derive(Clone)]
pub struct Net {
    net: Plot,
    raw: Plot,
}

impl Indicator for Net {
    const NAME: &'static str = "Net";
    const PANE: Pane = Pane::Own;
    fn new(d: &mut Declare) -> Self {
        let net = d.plot("net", Kind::Line);
        d.unit(net, Unit::Usd);
        Net { net, raw: d.plot("raw", Kind::Line) }
    }
    fn next(&mut self, bar: &Bar, _: &Ctx, out: &mut Out<'_>) {
        out.set(self.net, bar.close);
        out.set(self.raw, bar.close);
    }
}

taji::export!(Net);
"#;
        let (mut store, _, _) = scripted(&[("net", 1, NET)]);
        let (mut engine, _) = engine(&ohlcv(30), &[]);
        let id = seat(&mut engine, "net", json!({}));
        pass(&mut store, &[(1, &engine)], Instant::now());
        let batch =
            taji_brokerage::read::decode_ipc(&store.read(id).unwrap().ipc(id, None, None)).unwrap();
        let schema = batch.schema();
        let unit = |name: &str| {
            let field = schema.field_with_name(name).unwrap();
            field.metadata().get("unit").cloned()
        };
        assert_eq!(unit("net").as_deref(), Some("usd"));
        assert_eq!(unit("raw"), None);
    }

    /// The manifest's `pane: "own"` places it: the store's look, the frame's
    /// metadata and the tree's indicator node all say `subplot`.
    #[test]
    fn heavy_rsi_ts_lands_in_a_subplot() {
        let (mut store, _, _) = scripted(&[("rsi_ts", 1, RSI_RS)]);
        let (mut stack, pane_id) = crate::tree::tests::stack_with_pane("equity:RKLB");
        let id = {
            let pane = stack
                .active_mut()
                .unwrap()
                .layout
                .as_grid_mut()
                .unwrap()
                .chart_pane_mut(pane_id)
                .unwrap();
            let mut engine = pane.engine_mut(taji_chart::DirtyReasons::DATA);
            engine.set_data(ohlcv(80));
            seat(&mut engine, "rsi_ts", json!({"length": 10}))
        };
        let desk = stack.active().unwrap();
        let chart = desk.layout.as_grid().unwrap().chart_pane(pane_id).unwrap();
        let engine = chart.engine_ref();
        pass(&mut store, &[(pane_id, &*engine)], Instant::now());

        let read = store.read(id).unwrap();
        assert_eq!(
            (
                read.look.name.as_str(),
                read.look.definition.as_str(),
                read.look.pane
            ),
            ("RSI", "rsi_ts@1", "subplot")
        );
        assert_eq!(
            read.look.legend,
            vec![("10".to_string(), Some("length".to_string()))]
        );
        let level = |value| Level {
            title: String::new(),
            value,
            color: "#787b86".into(),
            line: "dashed",
            visible: true,
        };
        assert_eq!(read.look.levels, vec![level(30.0), level(70.0)]);
        let batch = taji_brokerage::read::decode_ipc(&read.ipc(id, None, None)).unwrap();
        assert_eq!(batch.schema().metadata()["pane"], "subplot");
        assert!(!batch.schema().metadata().contains_key("fault"));

        let tree = crate::tree::Tree::from_desk(desk).with_indicators(&store);
        let node = tree.chart_path(pane_id, &format!("indicators/{}", id.0));
        let described = tree.describe(&node).unwrap();
        assert!(described.starts_with("A  RSI"), "{described}");
        assert!(described.contains(" · subplot · "), "{described}");
        let rows = tree.read(&tree.chart_path(pane_id, "indicators")).unwrap();
        assert_eq!(rows[0]["definition"]["pane"], "subplot");
        assert_eq!(rows[0]["definition"]["source"], "RSI");
    }

    /// A bare binding of a Desk custom follows its latest version and a
    /// pinned one stays. `get/indicators` says the custom's is `yours`, at its
    /// `name@N`; a built-in's says nothing of it.
    #[test]
    fn heavy_a_desk_customs_bare_binding_follows_its_latest_version_and_reads_as_yours() {
        let bars = ohlcv(200);
        let (mut store, customs, desk) = scripted(&[("x", 1, RSI_RS)]);
        let (mut engine, _) = engine(&bars, &[]);
        let bare = seat(&mut engine, "x", json!({}));
        let pinned = seat(&mut engine, "x@1", json!({}));
        let built_in = seat(&mut engine, "rsi", json!({}));
        pass(&mut store, &[(1, &engine)], Instant::now());
        assert_eq!(store.read(bare).unwrap().look.definition, "x@1");

        customs.insert(Some(desk), version("x", 2, CROSS_RS));
        pass(&mut store, &[(1, &engine)], Instant::now());
        let read = store.read(bare).unwrap();
        assert_eq!(read.look.definition, "x@2");
        assert_eq!(read.look.outputs.len(), 3);
        assert_eq!(read.look.outputs[2].kind, "marker");
        reads(&store, bare, &bars, &lane_batch(CROSS_RS, &bars));
        assert_eq!(store.read(pinned).unwrap().look.definition, "x@1");
        reads(&store, pinned, &bars, &lane_batch(RSI_RS, &bars));

        let meta = owned(batch_of(&store, bare).schema().metadata());
        assert_eq!(
            (meta.get("yours"), meta.get("definition")),
            (Some(&"true".to_owned()), Some(&"x@2".to_owned()))
        );
        let meta = owned(batch_of(&store, built_in).schema().metadata());
        assert_eq!(meta.get("yours"), None);
    }

    /// A custom plotting the close as `a` and `b`, `painted` the one with a
    /// two-colour palette, slot 0 on even minutes.
    fn repainted(painted: &str) -> String {
        format!(
            r#"use taji::*;

#[derive(Clone)]
pub struct Repainted {{
    a: Plot,
    b: Plot,
}}

impl Indicator for Repainted {{
    const NAME: &'static str = "Repainted";
    const PANE: Pane = Pane::Own;
    fn new(d: &mut Declare) -> Self {{
        let a = d.plot("a", Kind::Columns);
        let b = d.plot("b", Kind::Columns);
        d.palette({painted}, &[Color::hex(0x26a69a), Color::hex(0xff5252)]);
        Repainted {{ a, b }}
    }}
    fn next(&mut self, bar: &Bar, _: &Ctx, out: &mut Out<'_>) {{
        out.set(self.a, bar.close);
        out.set(self.b, bar.close);
        out.paint(self.{painted}, usize::from(bar.time % 120 != 0));
    }}
}}

taji::export!(Repainted);
"#
        )
    }

    /// A bare custom follows its latest version: a style checked against the
    /// palette of `a` reaches no plot once `b` is the painted one.
    #[test]
    fn heavy_a_style_the_latest_version_no_longer_takes_is_skipped() {
        let bars = ohlcv(60);
        let (mut store, customs, desk) = scripted(&[("pp", 1, &repainted("a"))]);
        let (mut engine, _) = engine(&bars, &[]);
        let style = json!({"style": {"plots": {"a": {"colors": ["#000000", "#111111"]}}}});
        let id = seat(&mut engine, "pp", style);
        pass(&mut store, &[(1, &engine)], Instant::now());
        let batch = batch_of(&store, id);
        let a = owned(batch.schema().field_with_name("a").unwrap().metadata());
        assert_eq!(a["colors"], r##"["#000000","#111111"]"##);
        assert!(batch.column_by_name("a:color").is_some());

        customs.insert(Some(desk), version("pp", 2, &repainted("b")));
        pass(&mut store, &[(1, &engine)], Instant::now());
        let batch = batch_of(&store, id);
        let schema = batch.schema();
        let names: Vec<&str> = schema.fields().iter().map(|f| f.name().as_str()).collect();
        assert_eq!(names, ["start_dt", "a", "b", "b:color"]);
        assert!(
            !schema
                .field_with_name("a")
                .unwrap()
                .metadata()
                .contains_key("colors")
        );
        let b = owned(schema.field_with_name("b").unwrap().metadata());
        assert_eq!(b["colors"], r##"["#26a69a","#ff5252"]"##);
        let want: Vec<Option<u8>> = bars
            .iter()
            .map(|o| Some(u8::from(o.time % 120 != 0)))
            .collect();
        assert_eq!(slots(&batch, "b:color"), want);
    }

    /// A custom `Boom` plotting `v`, the close, that panics from bar time `at` on.
    fn boom(at: i64) -> String {
        format!(
            r#"use taji::*;

#[derive(Clone)]
pub struct Boom {{
    v: Plot,
}}

impl Indicator for Boom {{
    const NAME: &'static str = "Boom";
    const PANE: Pane = Pane::Own;
    fn new(d: &mut Declare) -> Self {{
        Boom {{ v: d.plot("v", Kind::Line) }}
    }}
    fn next(&mut self, bar: &Bar, _: &Ctx, out: &mut Out<'_>) {{
        if bar.time >= {at} {{
            panic!("boom");
        }}
        out.set(self.v, bar.close);
    }}
}}

taji::export!(Boom);
"#
        )
    }

    /// The 1-based line of `source` holding `text`.
    fn line_of(source: &str, text: &str) -> u32 {
        let i = source
            .lines()
            .position(|l| l.contains(text))
            .expect("the text");
        u32::try_from(i + 1).expect("a line")
    }

    /// A throw empties the script's rows and names its fault, once and for good; the next pass
    /// faults and empties what reads its plot.
    #[test]
    fn heavy_a_throw_at_a_bar_empties_its_rows_and_its_readers_and_names_the_fault() {
        let all = ohlcv(320);
        let source = boom(all[305].time);
        let (mut store, _, _) = scripted(&[("boom", 1, &source)]);
        let (mut engine, ids) = engine(&all[..300], &[RSI]);
        let custom = seat(&mut engine, "boom", json!({}));
        let reader = seat(
            &mut engine,
            "sma",
            reading(custom, "v", json!({"period": 9})),
        );
        pass(&mut store, &[(1, &engine)], Instant::now());
        assert_eq!(store.read(custom).unwrap().times.len(), 300);
        assert!(store.read(custom).unwrap().fault.is_none());
        assert!(store.read(reader).unwrap().fault.is_none());
        reads_an_ma_over(&store, reader, custom, 0, &all[..300]);
        store.drain_changed();

        for o in &all[300..306] {
            live(&mut store, &mut engine, *o, true);
        }
        let read = store.read(custom).unwrap();
        assert!(read.times.is_empty() && read.columns.iter().all(|c| c.is_empty()));
        let fault = read.fault.clone().expect("a fault");
        assert_eq!(
            (fault.kind, fault.message.as_str(), fault.at, fault.line),
            (
                Some("threw"),
                "boom",
                Some(all[305].time),
                Some(line_of(&source, "panic!"))
            ),
            "{fault}"
        );
        let framed = taji_brokerage::read::decode_ipc(&read.ipc(custom, None, None)).unwrap();
        assert_eq!(framed.num_rows(), 0);
        let served: Value = serde_json::from_str(&framed.schema().metadata()["fault"]).unwrap();
        assert_eq!(
            served,
            json!({"kind": "threw", "message": "boom", "at": all[305].time, "line": fault.line, "column": fault.column.expect("a column")})
        );
        assert!(
            changed(&mut store).contains(&(custom, i64::MIN)),
            "resent whole"
        );

        pass(&mut store, &[(1, &engine)], Instant::now());
        let read = store.read(reader).unwrap();
        assert_eq!(
            read.fault,
            Some(format!("source: Boom faulted: {fault}").into())
        );
        assert!(read.times.is_empty(), "a faulted source's reader");

        for o in &all[306..] {
            live(&mut store, &mut engine, tick(o, 90.0), false);
            live(&mut store, &mut engine, *o, true);
        }
        store.event(&key(), &Event::Reload, engine.bars(), false);
        pass(&mut store, &[(1, &engine)], Instant::now());
        let read = store.read(custom).unwrap();
        assert!(read.times.is_empty(), "a faulted instance stays inert");
        assert_eq!(read.fault, Some(fault));
        reads(&store, ids[0], &all, &batch(RSI, &all));
    }

    /// Params a script refuses fault their binding, naming a Desk custom by
    /// its `name@N`, though a newer version refuses what the last took, and a
    /// plugin's script by its bare name.
    #[test]
    fn heavy_params_a_script_refuses_fault_a_custom_by_its_version_and_a_plugins_by_its_name() {
        let bars = ohlcv(120);
        let (mut store, customs, desk) = scripted(&[("x", 1, CROSS_RS)]);
        let (mut chart, _) = engine(&bars, &[]);
        let bare = seat(&mut chart, "x", json!({"ma_length": 9}));
        pass(&mut store, &[(1, &chart)], Instant::now());
        assert!(store.read(bare).unwrap().fault.is_none());
        reads(&store, bare, &bars, &lane_batch(CROSS_RS, &bars));

        customs.insert(Some(desk), version("x", 2, RSI_RS));
        pass(&mut store, &[(1, &chart)], Instant::now());
        let read = store.read(bare).unwrap();
        assert_eq!(
            read.fault.as_ref().map(ToString::to_string).as_deref(),
            Some("params: unknown input ma_length (x@2)")
        );
        assert!(read.times.is_empty());
        assert_eq!(read.look.definition, "x@2");

        let bars = ohlcv(60);
        let host = IndicatorHost::of(defs::DEFS);
        let owner = taji_indicators_host::Owner {
            plugin: "taji-gex".into(),
            version: "0.1.0".into(),
            enabled: Arc::new(|| Ok(())),
        };
        host.replug(vec![(version("rsi_plug", 1, RSI_RS), owner)], Vec::new());
        let mut store = Store::new(host);
        let (mut engine, _) = engine(&bars, &[]);
        let bare = seat(&mut engine, "rsi_plug", json!({"ma_length": 9}));
        pass(&mut store, &[(1, &engine)], Instant::now());
        assert_eq!(
            (store.read(bare).unwrap().fault.as_ref()).map(ToString::to_string),
            Some("params: unknown input ma_length (rsi_plug)".into())
        );
    }

    /// A plugin re-seated with new script code under the same name and params
    /// computes the new code; the old instance goes once no chart reads it.
    #[test]
    fn heavy_a_reseated_plugin_script_computes_its_new_code() {
        let bars = ohlcv(60);
        let host = IndicatorHost::of(defs::DEFS);
        let inverted = RSI_RS.replace("out.set(self.rsi, rsi);", "out.set(self.rsi, 100.0 - rsi);");
        let plugin = |source: &str| {
            let owner = taji_indicators_host::Owner {
                plugin: "taji-gex".into(),
                version: "0.1.0".into(),
                enabled: Arc::new(|| Ok(())),
            };
            host.replug(vec![(version("rsi_plug", 1, source), owner)], Vec::new());
        };
        plugin(RSI_RS);
        let mut store = Store::new(host.clone());
        let (mut engine, _) = engine(&bars, &[]);
        let bound = seat(&mut engine, "rsi_plug", json!({}));
        let t0 = Instant::now();
        pass(&mut store, &[(1, &engine)], t0);
        reads(&store, bound, &bars, &lane_batch(RSI_RS, &bars));

        plugin(&inverted);
        pass(&mut store, &[(1, &engine)], t0);
        reads(&store, bound, &bars, &lane_batch(&inverted, &bars));
        pass(
            &mut store,
            &[(1, &engine)],
            t0 + GRACE + Duration::from_secs(1),
        );
        assert_eq!(store.instance_count(), 1);
    }

    /// `rest` with a `source` reading `plot` of `upstream`.
    fn reading(upstream: ObjectId, plot: &str, mut rest: Value) -> Value {
        rest["source"] = json!({"binding": upstream.0.to_string(), "plot": plot});
        rest
    }

    fn column_of(store: &Store, id: ObjectId, at: usize) -> Vec<f64> {
        store.read(id).expect("a read").columns[at].to_vec()
    }

    /// `sma`'s rows are an SMA(9) streamed over column `at` of `upstream`,
    /// bit for bit.
    fn reads_an_ma_over(
        store: &Store,
        sma: ObjectId,
        upstream: ObjectId,
        at: usize,
        bars: &[OHLCV],
    ) {
        let src = column_of(store, upstream, at);
        assert_eq!(src.len(), bars.len());
        let want = stream_over(("sma", r#"{"period": 9}"#), &key(), bars, Some(&src));
        reads(store, sma, bars, &want);
    }

    /// Two bindings reading OBV's plot share one instance over its column,
    /// and their legend names it.
    #[test]
    fn an_ma_of_obv_streams_over_its_column_shares_its_twins_instance_and_names_it() {
        let all = ohlcv(102);
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let (mut engine, ids) = engine(&all[..100], &[("obv", "{}")]);
        let params = reading(ids[0], "obv", json!({"period": 9}));
        let sma = seat(&mut engine, "sma", params.clone());
        let twin = seat(&mut engine, "sma@1", params);
        pass(&mut store, &[(1, &engine)], Instant::now());
        assert_eq!(store.instance_count(), 2, "OBV's and the averages'");
        reads_an_ma_over(&store, sma, ids[0], 0, engine.bars());
        reads_an_ma_over(&store, twin, ids[0], 0, engine.bars());
        let read = store.read(sma).unwrap();
        assert!(read.fault.is_none());
        assert_eq!(
            read.look.legend,
            vec![
                ("9".to_string(), Some("period".to_string())),
                (
                    "OBV: OnBalanceVolume".to_string(),
                    Some("source".to_string())
                ),
            ]
        );
        for o in &all[100..] {
            live(&mut store, &mut engine, tick(o, 90.0), false);
            reads_an_ma_over(&store, sma, ids[0], 0, engine.bars());
            live(&mut store, &mut engine, *o, true);
            reads_an_ma_over(&store, sma, ids[0], 0, engine.bars());
        }
    }

    #[test]
    fn an_ema_of_hl2_streams_over_hl2() {
        let all = ohlcv(80);
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let (engine, ids) = engine(&all, &[("ema", r#"{"period": 9, "source": "hl2"}"#)]);
        pass(&mut store, &[(1, &engine)], Instant::now());
        let hl2: Vec<f64> = all
            .iter()
            .map(|o| (px::to_f64(o.high) + px::to_f64(o.low)) / 2.0)
            .collect();
        let want = stream_over(("ema", r#"{"period": 9}"#), &key(), &all, Some(&hl2));
        reads(&store, ids[0], &all, &want);
        let legend = &store.read(ids[0]).unwrap().look.legend;
        assert_eq!(legend[1], ("hl2".to_string(), Some("source".to_string())));
    }

    /// A cycle, a source no pane holds, one without the plot, one whose
    /// `make` refuses, and one removed since the last pass.
    #[test]
    fn a_source_that_cannot_resolve_faults_its_binding() {
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let (mut engine, ids) = engine(&ohlcv(60), &[("obv", "{}"), ("obv", r#"{"bogus": 1}"#)]);
        let (a, b, gone) = (ObjectId::new(), ObjectId::new(), ObjectId::new());
        seat_as(
            &mut engine,
            a,
            "sma",
            reading(b, "sma", json!({"period": 9})),
        );
        seat_as(
            &mut engine,
            b,
            "sma",
            reading(a, "sma", json!({"period": 9})),
        );
        let missing = seat(
            &mut engine,
            "sma",
            reading(gone, "obv", json!({"period": 9})),
        );
        let no_plot = seat(
            &mut engine,
            "sma",
            reading(ids[0], "nope", json!({"period": 9})),
        );
        let of_refused = seat(
            &mut engine,
            "sma",
            reading(ids[1], "obv", json!({"period": 9})),
        );
        let of_obv = seat(
            &mut engine,
            "sma",
            reading(ids[0], "obv", json!({"period": 9})),
        );
        let ichimoku = seat(&mut engine, "ichimoku", json!({"source": "hl2"}));
        store.set_watched(vec![watching(
            0,
            key(),
            (
                "sma",
                &reading(gone, "obv", json!({"period": 10})).to_string(),
            ),
        )]);
        pass(&mut store, &[(1, &engine)], Instant::now());
        let unbound = format!("source: no indicator {} on a equity:AAPL 1m chart", gone.0);
        let gone = format!("source: no indicator {} on this pane", gone.0);
        for (id, fault) in [
            (a, "source: cycle"),
            (b, "source: cycle"),
            (missing, gone.as_str()),
            (no_plot, "source: OBV has no plot nope"),
            (ichimoku, "ichimoku reads no source"),
        ] {
            let read = store.read(id).expect("listed");
            assert_eq!(
                read.fault.as_ref().map(ToString::to_string).as_deref(),
                Some(fault)
            );
            assert!(read.times.is_empty() && read.columns.iter().all(|c| c.is_empty()));
        }
        assert_eq!(
            store.watched(uuid::Uuid::nil(), 0, "sma"),
            Some(Err(unbound))
        );
        assert!(store.read(ids[1]).is_none(), "skipped");
        let fault = store.read(of_refused).unwrap().fault.clone();
        let fault = fault.expect("a fault");
        assert!(
            fault
                .message
                .starts_with("source: OBV faulted: unknown field"),
            "{fault}"
        );
        assert!(store.read(ids[0]).unwrap().fault.is_none());
        assert!(store.read(of_obv).unwrap().fault.is_none());

        engine.chart_objects_mut().objects.remove(&ids[0]).unwrap();
        pass(&mut store, &[(1, &engine)], Instant::now());
        let fault = format!("source: no indicator {} on this pane", ids[0].0);
        assert_eq!(store.read(of_obv).unwrap().fault, Some(fault.into()));
    }

    /// obv, an SMA of it, and an EMA of that, on one engine over `bars`.
    fn chain(bars: &[OHLCV]) -> (ChartEngine, [ObjectId; 3]) {
        let (mut engine, ids) = engine(bars, &[("obv", "{}")]);
        let sma = seat(
            &mut engine,
            "sma",
            reading(ids[0], "obv", json!({"period": 9})),
        );
        let ema = seat(
            &mut engine,
            "ema",
            reading(sma, "sma", json!({"period": 5})),
        );
        (engine, [ids[0], sma, ema])
    }

    /// Every column of `x`'s chain equals `y`'s, bit for bit.
    fn same_chain(x: &Store, xs: [ObjectId; 3], y: &Store, ys: [ObjectId; 3]) {
        for (a, b) in xs.into_iter().zip(ys) {
            let (a, b) = (x.read(a).unwrap(), y.read(b).unwrap());
            assert_eq!((a.times, a.forming), (b.times, b.forming));
            assert_eq!(a.columns.len(), b.columns.len());
            for (a, b) in a.columns.iter().zip(&b.columns) {
                bitwise(a, b);
            }
        }
    }

    /// Two panes on one key hear every bar twice (`Subscription::send`): a
    /// chain hearing each snapshot twice reads as once, and as a cold pass.
    #[test]
    fn a_chain_hearing_every_snapshot_twice_reads_as_once_and_as_cold() {
        let all = ohlcv(103);
        let mut messages = Vec::new();
        for o in &all[100..] {
            let c = px::to_f64(o.close);
            messages.push((tick(o, c + 3.0), false));
            messages.push((tick(o, c - 2.0), false));
            messages.push((*o, true));
        }
        let now = Instant::now();
        let ((mut one, a), (mut two, b)) = (chain(&all[..100]), chain(&all[..100]));
        let (mut once, mut twice) = (
            Store::new(IndicatorHost::of(defs::DEFS)),
            Store::new(IndicatorHost::of(defs::DEFS)),
        );
        pass(&mut once, &[(1, &one)], now);
        pass(&mut twice, &[(1, &two)], now);
        for &(bar, closed) in &messages {
            live(&mut once, &mut one, bar, closed);
            live(&mut twice, &mut two, bar, closed);
            let event = Event::Bars(vec![(bar, closed)]);
            twice.event(&key(), &event, two.bars(), !two.last_bar_is_closed());
            same_chain(&twice, b, &once, a);
        }
        for _ in 0..2 {
            twice.event(&key(), &Event::Reload, two.bars(), false);
        }
        let (engine, c) = chain(two.bars());
        let mut cold = Store::new(IndicatorHost::of(defs::DEFS));
        pass(&mut cold, &[(1, &engine)], now);
        same_chain(&twice, b, &cold, c);
        same_chain(&once, a, &cold, c);
    }

    #[test]
    fn readers_of_two_plots_of_one_upstream_are_two_instances() {
        let bars = ohlcv(80);
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let params = (defs::by_name("macd").unwrap().defaults)().to_string();
        let (mut engine, ids) = engine(&bars, &[("macd", &params)]);
        let on = |plot| reading(ids[0], plot, json!({"period": 9}));
        let a = seat(&mut engine, "sma", on("macd"));
        let b = seat(&mut engine, "sma", on("signal"));
        pass(&mut store, &[(1, &engine)], Instant::now());
        assert_eq!(store.instance_count(), 3);
        reads_an_ma_over(&store, a, ids[0], 1, &bars);
        reads_an_ma_over(&store, b, ids[0], 2, &bars);

        engine.chart_objects_mut().objects.remove(&b).unwrap();
        seat_as(&mut engine, b, "sma", on("hist"));
        pass(&mut store, &[(1, &engine)], Instant::now());
        reads_an_ma_over(&store, b, ids[0], 0, &bars);
        let legend = &store.read(b).unwrap().look.legend;
        assert_eq!(legend[1].0, "MACD: Histogram");
    }

    /// Params that canonicalize alike share one instance: `14.0` and `14`, a
    /// default named or left out, a pin on the latest version, bound or in an
    /// alert's slot, of a built-in or a custom.
    #[test]
    fn heavy_params_that_canonicalize_alike_or_differ_only_by_defaults_share_one_instance() {
        let bars = ohlcv(60);
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let (mut engine, ids) = engine(&bars, &[RSI]);
        let bare = seat(&mut engine, "rsi", json!({}));
        store.set_watched(vec![watching(0, key(), ("rsi", "{}"))]);
        pass(&mut store, &[(1, &engine)], Instant::now());
        assert_eq!(store.instance_count(), 1);
        let want = batch(RSI, &bars);
        reads(&store, ids[0], &bars, &want);
        reads(&store, bare, &bars, &want);
        bitwise(&rsi_rows(&store).0, &want[0]);
        assert_eq!(store.read(bare).unwrap().look.legend[0].0, "14");

        let bars = ohlcv(100);
        let (mut store, _, desk) = scripted(&[("x", 1, RSI_RS)]);
        let (mut scripted, _) = self::engine(&bars, &[]);
        let bound = [
            ("x", json!({})),
            ("x", json!({"length": 14.0})),
            ("x", json!({"length": 14})),
            ("x@1", json!({"length": 14})),
        ]
        .map(|(name, params)| seat(&mut scripted, name, params));
        store.set_watched(vec![Watched {
            desk,
            ..watching(0, key(), ("x", "{}"))
        }]);
        pass(&mut store, &[(1, &scripted)], Instant::now());
        assert_eq!(store.instance_count(), 1);
        let want = lane_batch(RSI_RS, &bars);
        for id in bound {
            reads(&store, id, &bars, &want);
        }
    }

    /// SPY on `tf`, the regular session.
    fn spy(tf: Timeframe) -> SubscriptionKey {
        SubscriptionKey::new(crate::it("equity:SPY"), tf).session(EquitySession::Regular)
    }

    /// 2025-11-`day` at `h:m` New York time, unix seconds.
    fn et(day: i8, h: i8, m: i8) -> i64 {
        let date = jiff::civil::date(2025, 11, day);
        taji_brokerage::calendar::et_wall_instant(date, h, m)
            .expect("a New York instant")
            .as_second()
    }

    /// Bars every `step` seconds from `h:m` New York time until each day's
    /// regular close, over November 2025's `days`, a seeded random walk.
    fn regular(days: &[i8], (h, m): (i8, i8), step: i64) -> Vec<OHLCV> {
        let us = taji_brokerage::calendar::SessionCalendar::UsEquities;
        let times: Vec<i64> = days
            .iter()
            .flat_map(|&day| {
                let date = jiff::civil::date(2025, 11, day);
                let close = us.session(date).expect("a trading day").close.as_second();
                let first = et(day, h, m);
                (0..)
                    .map(move |k| first + k * step)
                    .take_while(move |&t| t < close)
            })
            .collect();
        ohlcv(times.len())
            .into_iter()
            .zip(times)
            .map(|(o, time)| OHLCV { time, ..o })
            .collect()
    }

    /// When the bar opening at `time`, `span` seconds long, closes: clipped
    /// at its New York date's regular close.
    fn closes_at(time: i64, span: i64) -> i64 {
        let ny = jiff::tz::TimeZone::get("America/New_York").unwrap();
        let date = jiff::Timestamp::from_second(time)
            .unwrap()
            .to_zoned_datetime(ny)
            .date();
        let us = taji_brokerage::calendar::SessionCalendar::UsEquities;
        let close = us.session(date).expect("a trading day").close.as_second();
        (time + span).min(close)
    }

    /// One pass over `engine` as the live SPY 5m pane.
    fn spy_pass(store: &mut Store, engine: &ChartEngine) {
        let pane = Pane {
            id: 1,
            series: spy(Timeframe::FiveMinute),
            engine,
            live: true,
        };
        store.pass(&[pane], &[], Instant::now());
    }

    /// `store`'s 1h SPY holder loaded with `bars`, then a pass over `engine`.
    fn load_hours(store: &mut Store, engine: &ChartEngine, bars: &[OHLCV]) -> u64 {
        load_held(store, engine, &spy(Timeframe::OneHour), bars)
    }

    /// [`load_hours`] on `series`.
    fn load_held(
        store: &mut Store,
        engine: &ChartEngine,
        series: &SubscriptionKey,
        bars: &[OHLCV],
    ) -> u64 {
        let id = store.held_request(series).expect("a holder");
        assert!(store.hear(&loaded_on(series, id, bars)));
        spy_pass(store, engine);
        id
    }

    const RSI_1H: (&str, &str) = ("rsi", r#"{"length": 14, "calc": "1h"}"#);

    /// The test's own selection: at each 5m bar, the newest 1h bar whose
    /// calendar end is at or before the 5m bar's; with `wait`
    /// (`calc_closes`), only on the first 5m bar that selects it.
    fn picks(five: &[OHLCV], hour: &[OHLCV], wait: bool) -> Vec<Option<usize>> {
        let ends: Vec<i64> = hour.iter().map(|o| closes_at(o.time, 3600)).collect();
        let mut seen = None;
        five.iter()
            .map(|o| {
                let end = closes_at(o.time, 300);
                let k = ends.iter().rposition(|&e| e <= end);
                let new = k != seen;
                seen = k;
                k.filter(|_| new || !wait)
            })
            .collect()
    }

    /// The 1h RSI at each of [`picks`].
    fn selected(five: &[OHLCV], hour: &[OHLCV], wait: bool) -> Vec<f64> {
        let rsi = stream(RSI, &spy(Timeframe::OneHour), hour).remove(0);
        picks(five, hour, wait)
            .into_iter()
            .map(|k| k.map_or(f64::NAN, |k| rsi[k]))
            .collect()
    }

    /// Trading days around Thanksgiving 2025: the 27th closed, the 28th closing 13:00.
    const DAYS: [i8; 7] = [19, 20, 21, 24, 25, 26, 28];

    /// `calc_closes` on (the default) carries each 1h row on the 5m bar its
    /// close falls by, other bars null; off, every 5m bar holds the newest
    /// 1h row closed by its end. A MACD's histogram colours are copied with
    /// its rows and an Alligator's lines are each drawn at its own offset, as
    /// its script's `timeframe=""`.
    #[test]
    fn a_1h_calc_on_5m_carries_each_1h_row_its_colors_and_offsets_on_the_bar_closing_it() {
        let five = regular(&DAYS, (9, 30), 300);
        let hour = regular(&DAYS, (9, 30), 3600);
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        store.set_subscriber(crate::data::Subscriber::none());
        let off = (
            "rsi",
            r#"{"length": 14, "calc": "1h", "calc_closes": false}"#,
        );
        let macd = r#"{"fast": 12, "slow": 26, "signal": 9, "calc": "1h"}"#;
        let specs = [
            RSI_1H,
            off,
            ("macd", macd),
            ("alligator", r#"{"calc": "1h"}"#),
        ];
        let (engine, ids) = engine(&five, &specs);
        spy_pass(&mut store, &engine);
        load_hours(&mut store, &engine, &hour);

        let filled = store.read(ids[1]).expect("listed");
        bitwise(filled.columns[0], &selected(&five, &hour, false));
        let read = store.read(ids[0]).expect("listed");
        assert_eq!(read.fault, None);
        let times: Vec<i64> = five.iter().map(|o| o.time).collect();
        assert_eq!(read.times, times.as_slice());
        bitwise(read.columns[0], &selected(&five, &hour, true));
        let rsi = stream(RSI, &spy(Timeframe::OneHour), &hour).remove(0);
        let row = |h, m| five.iter().position(|o| o.time == et(25, h, m)).unwrap();
        let hourly = |h, m| rsi[hour.iter().position(|o| o.time == et(25, h, m)).unwrap()];
        for (h, m, want) in [(15, 55, hourly(15, 30)), (15, 25, hourly(14, 30))] {
            assert_eq!(read.columns[0][row(h, m)].to_bits(), want.to_bits());
            assert_eq!(filled.columns[0][row(h, m)].to_bits(), want.to_bits());
        }
        assert!(read.columns[0][row(15, 50)].is_nan());
        assert_eq!(
            filled.columns[0][row(15, 50)].to_bits(),
            hourly(14, 30).to_bits()
        );
        assert!(hourly(15, 30).is_finite() && hourly(15, 30) != hourly(14, 30));

        assert_eq!(read.look.legend[0].0, "14");
        assert_eq!(
            read.look.legend.last(),
            Some(&("1h".to_string(), Some("calc".to_string())))
        );
        let framed = taji_brokerage::read::decode_ipc(&read.ipc(ids[0], None, None)).unwrap();
        let meta = framed.schema().metadata().clone();
        assert_eq!(meta["calc"], "1h");
        assert!(!meta.contains_key("origin"));

        let picked = picks(&five, &hour, true);

        let def = defs::by_name("macd").unwrap();
        let cols = stream(
            ("macd", r#"{"fast": 12, "slow": 26, "signal": 9}"#),
            &spy(Timeframe::OneHour),
            &hour,
        );
        let hourly: Vec<Option<u8>> = (0..hour.len())
            .map(|k| {
                painted(def)
                    .next()
                    .unwrap()
                    .slot(&cols, Candle::default(), &Value::Null, k)
            })
            .collect();
        let want: Vec<Option<u8>> = picked.iter().map(|k| k.and_then(|k| hourly[k])).collect();
        let batch = batch_of(&store, ids[2]);
        assert_eq!(batch.schema().metadata()["calc"], "1h");
        let got = slots(&batch, "hist:color");
        assert_eq!(got, want);
        let seen: HashSet<u8> = got.iter().flatten().copied().collect();
        assert!(seen.len() >= 2, "the 1h colours vary: {seen:?}");

        let cols = stream(("alligator", "{}"), &spy(Timeframe::OneHour), &hour);
        let batch = batch_of(&store, ids[3]);
        assert_eq!(batch.schema().metadata()["calc"], "1h");
        for (i, (plot, offset)) in [("jaw", "8"), ("teeth", "5"), ("lips", "3")]
            .into_iter()
            .enumerate()
        {
            let want: Vec<f64> = picked
                .iter()
                .map(|k| k.map_or(f64::NAN, |k| cols[i][k]))
                .collect();
            assert!(want.iter().any(|v| v.is_finite()), "{plot}");
            bitwise(&floats(&batch, plot), &want);
            let field = batch.schema().field_with_name(plot).unwrap().clone();
            assert_eq!(field.metadata()["offset"], offset, "{plot}");
        }

        let key = store.bound[&ids[0]].key.clone();
        let before = store.instances[&key].recomputes;
        spy_pass(&mut store, &engine);
        assert_eq!(
            store.instances[&key].recomputes, before,
            "no upstream moved, no recompute"
        );
    }

    /// What a probe delivers before its pass.
    #[derive(Clone, Copy, Debug)]
    enum Probe {
        /// The 10:55 5m close.
        Five,
        /// The 10:00 1h close, to the holder.
        Hour,
        /// The holder's load again, the closed 10:00 bar in it.
        Greet,
        /// A tick of the 5m bar at 11:00.
        Tick,
        /// A pass between turns.
        Pass,
    }

    /// The probe: 5m bars from 09:30 and 1h bars on the clock hour, so the
    /// 5m bar at 10:55 and the 1h bar at 10:00 both close at 11:00; the
    /// store starts with each last bar forming, hears `messages`, then
    /// passes. The 1h RSI column on the 5m pane through 10:55, its 10:55 row
    /// before the pass, and the final bars through 10:55 and 10:00.
    fn probe(messages: &[Probe]) -> (Vec<f64>, f64, Vec<OHLCV>, Vec<OHLCV>) {
        let days = [20, 21, 24, 25];
        let five: Vec<OHLCV> = regular(&days, (9, 30), 300)
            .into_iter()
            .filter(|o| o.time <= et(25, 10, 55))
            .collect();
        let hour: Vec<OHLCV> = regular(&days, (9, 0), 3600)
            .into_iter()
            .filter(|o| o.time <= et(25, 10, 0))
            .collect();
        let (n, m) = (five.len(), hour.len());
        let (fives, hours) = (spy(Timeframe::FiveMinute), spy(Timeframe::OneHour));
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        store.set_subscriber(crate::data::Subscriber::none());
        let (mut engine, ids) = engine(&five[..n - 1], &[RSI_1H]);
        engine.update_bar(tick(&five[n - 1], 99.0));
        spy_pass(&mut store, &engine);
        let id = load_hours(&mut store, &engine, &hour[..m - 1]);
        assert!(store.hear(&updated_on(&hours, id, tick(&hour[m - 1], 99.0), false)));
        spy_pass(&mut store, &engine);
        for message in messages {
            match message {
                Probe::Five => live_on(&mut store, &mut engine, &fives, five[n - 1], true),
                Probe::Hour => assert!(store.hear(&updated_on(&hours, id, hour[m - 1], true))),
                Probe::Greet => assert!(store.hear(&loaded_on(&hours, id, &hour))),
                Probe::Tick => {
                    let eleven = OHLCV {
                        time: et(25, 11, 0),
                        ..five[n - 1]
                    };
                    live_on(&mut store, &mut engine, &fives, eleven, false);
                }
                Probe::Pass => spy_pass(&mut store, &engine),
            }
        }
        let before = store.read(ids[0]).expect("listed").columns[0][n - 1];
        spy_pass(&mut store, &engine);
        let read = store.read(ids[0]).expect("listed");
        assert_eq!(read.times[n - 1], five[n - 1].time);
        (read.columns[0][..n].to_vec(), before, five, hour)
    }

    /// Cross-series order and duplicates: whichever series' close arrives
    /// first, each twice, with the holder's load re-sent, or the 1h close a
    /// turn later beside the next 5m tick, the pass leaves the 1h column on
    /// the 5m pane as a cold computation over both final series, the 10:55
    /// row on the 1h bar closing 11:00.
    #[test]
    fn a_calc_column_is_the_same_whatever_order_or_count_its_series_messages_arrive() {
        use Probe::{Five, Greet, Hour, Pass, Tick};
        let deliveries: [&[Probe]; 5] = [
            &[Five, Hour],
            &[Hour, Five],
            &[Five, Five, Hour, Hour],
            &[Five, Hour, Greet],
            // The hour boundary across turns: the 5m bar after 10:55 ticks
            // after the 1h close and before the pass.
            &[Five, Pass, Hour, Tick],
        ];
        let (first, before, five, hour) = probe(deliveries[0]);
        let mut cold = Store::new(IndicatorHost::of(defs::DEFS));
        cold.set_subscriber(crate::data::Subscriber::none());
        let (engine, ids) = engine(&five, &[RSI_1H]);
        spy_pass(&mut cold, &engine);
        load_hours(&mut cold, &engine, &hour);
        let cold = cold.read(ids[0]).unwrap().columns[0].to_vec();
        let rsi = stream(RSI, &spy(Timeframe::OneHour), &hour).remove(0);
        assert!(rsi[hour.len() - 1].is_finite());
        assert!(
            before.is_nan(),
            "the 5m close first selects the 1h bar its 9:55 bar carried; the pass catches up"
        );
        for delivery in deliveries {
            let (got, _, _, _) = probe(delivery);
            bitwise(&got, &first);
            bitwise(&got, &cold);
            assert_eq!(
                got[five.len() - 1].to_bits(),
                rsi[hour.len() - 1].to_bits(),
                "{delivery:?}: 10:55 reads the 1h bar closing 11:00"
            );
        }
        bitwise(&cold, &selected(&five, &hour, true));
    }

    /// `calc_closes` keys the projection alone: on and off share the `calc`
    /// series' instance, and without `calc` it is no part of the key.
    #[test]
    fn calc_closes_on_and_off_share_the_calc_instance_and_without_calc_is_ignored() {
        let five = regular(&[24, 25], (9, 30), 300);
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        store.set_subscriber(crate::data::Subscriber::none());
        let (engine, ids) = engine(
            &five,
            &[
                RSI_1H,
                (
                    "rsi",
                    r#"{"length": 14, "calc": "1h", "calc_closes": false}"#,
                ),
                RSI,
                ("rsi", r#"{"length": 14, "calc_closes": false}"#),
            ],
        );
        spy_pass(&mut store, &engine);
        let key = |i: usize| store.bound[&ids[i]].key.clone();
        assert_eq!(key(0).keyed, Keyed::Projected { closes: true });
        assert_eq!(key(1).keyed, Keyed::Projected { closes: false });
        assert_eq!(key(0).sources, key(1).sources, "one calc instance");
        assert_eq!(key(2), key(3));
        assert_eq!(store.instance_count(), 4);
    }

    /// With `calc_closes` off the forming 5m bar copies the 1h bar forming
    /// with it, on a tick and on a recompute, marked repainting, over
    /// forward-filled history; on, it is null until the 1h bar closes, then
    /// carries it on the 5m bar closing with it, over gapped history.
    #[test]
    fn calc_closes_off_copies_the_forming_calc_row_onto_the_live_bar() {
        let days = [20, 21, 24, 25];
        let five: Vec<OHLCV> = regular(&days, (9, 30), 300)
            .into_iter()
            .filter(|o| o.time <= et(25, 10, 55))
            .collect();
        let hour: Vec<OHLCV> = regular(&days, (9, 0), 3600)
            .into_iter()
            .filter(|o| o.time <= et(25, 10, 0))
            .collect();
        let (n, m) = (five.len(), hour.len());
        let (fives, hours) = (spy(Timeframe::FiveMinute), spy(Timeframe::OneHour));
        let off = |period: u32| json!({"length": period, "calc": "1h", "calc_closes": false});
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        store.set_subscriber(crate::data::Subscriber::none());
        let (mut engine, mut ids) = engine(&five[..n - 1], &[RSI_1H]);
        ids.push(seat(&mut engine, "rsi", off(14)));
        engine.update_bar(tick(&five[n - 1], 99.0));
        spy_pass(&mut store, &engine);
        let id = load_hours(&mut store, &engine, &hour[..m - 1]);
        let rsi_1h = |period: u32, close: f64| {
            let mut bars = hour[..m - 1].to_vec();
            bars.push(tick(&hour[m - 1], close));
            let params = json!({"length": period}).to_string();
            stream(("rsi", &params), &hours, &bars).remove(0)
        };
        let last = |store: &Store, id: ObjectId| store.read(id).unwrap().columns[0][n - 1];
        let ticks = |store: &mut Store, engine: &mut ChartEngine, close: f64| {
            assert!(store.hear(&updated_on(&hours, id, tick(&hour[m - 1], close), false)));
            live_on(store, engine, &fives, tick(&five[n - 1], close), false);
        };

        ticks(&mut store, &mut engine, 99.0);
        assert!(last(&store, ids[0]).is_nan());
        assert_eq!(
            last(&store, ids[1]).to_bits(),
            rsi_1h(14, 99.0)[m - 1].to_bits()
        );
        let (on, off_read) = (store.read(ids[0]).unwrap(), store.read(ids[1]).unwrap());
        let (closed_five, closed_hour) = (&five[..n - 1], &hour[..m - 1]);
        bitwise(
            &on.columns[0][..n - 1],
            &selected(closed_five, closed_hour, true),
        );
        bitwise(
            &off_read.columns[0][..n - 1],
            &selected(closed_five, closed_hour, false),
        );
        assert!(!owned(batch_of(&store, ids[0]).schema().metadata()).contains_key("repaints"));
        let bridge = |id: ObjectId| {
            let batch = batch_of(&store, id);
            let schema = batch.schema();
            let field = schema.field_with_name("rsi").unwrap();
            field.metadata().get("bridge").cloned()
        };
        assert_eq!(
            bridge(ids[0]).as_deref(),
            Some("true"),
            "closes on joins the gaps"
        );
        assert_eq!(bridge(ids[1]), None, "closes off has none");
        assert_eq!(
            owned(batch_of(&store, ids[1]).schema().metadata())["repaints"],
            "true"
        );
        ticks(&mut store, &mut engine, 97.0);
        assert!(last(&store, ids[0]).is_nan());
        assert_eq!(
            last(&store, ids[1]).to_bits(),
            rsi_1h(14, 97.0)[m - 1].to_bits()
        );

        // A new instance computes over the forming tails.
        let fresh = seat(&mut engine, "rsi", off(10));
        let macd = seat(&mut engine, "macd", json!({"calc": "1h"}));
        spy_pass(&mut store, &engine);
        assert_eq!(
            last(&store, fresh).to_bits(),
            rsi_1h(10, 97.0)[m - 1].to_bits()
        );
        // Every output of a multi-output calc binding bridges.
        let batch = batch_of(&store, macd);
        let outputs: Vec<_> = batch
            .schema()
            .fields()
            .iter()
            .filter(|f| f.metadata().contains_key("kind"))
            .map(|f| f.metadata().get("bridge").cloned())
            .collect();
        assert!(outputs.len() >= 3, "macd has several outputs");
        assert!(outputs.iter().all(|b| b.as_deref() == Some("true")));

        // The 1h close, then the 5m close ending with it.
        let hour_close = tick(&hour[m - 1], 97.0);
        assert!(store.hear(&updated_on(&hours, id, hour_close, true)));
        live_on(
            &mut store,
            &mut engine,
            &fives,
            tick(&five[n - 1], 97.0),
            true,
        );
        for id in ids {
            assert_eq!(
                last(&store, id).to_bits(),
                rsi_1h(14, 97.0)[m - 1].to_bits()
            );
        }
    }

    /// An alert on a default `calc` plot reads it as drawn: it judges, and
    /// fires, on the 5m bar that closes the 1h bar, and has no value on the
    /// 5m bars between.
    #[test]
    fn an_alert_on_a_calc_plot_judges_on_the_bar_closing_the_calc_bar_and_waits_between() {
        let days = [20, 21, 24, 25];
        let five: Vec<OHLCV> = regular(&days, (9, 30), 300)
            .into_iter()
            .filter(|o| o.time <= et(25, 10, 55))
            .collect();
        let hour: Vec<OHLCV> = regular(&days, (9, 0), 3600)
            .into_iter()
            .filter(|o| o.time <= et(25, 10, 0))
            .collect();
        let (n, m) = (five.len(), hour.len());
        // An alert's series is its chart's default: extended hours for SPY.
        let on =
            |tf| SubscriptionKey::new(crate::it("equity:SPY"), tf).session(EquitySession::Extended);
        let (fives, hours) = (on(Timeframe::FiveMinute), on(Timeframe::OneHour));
        let pass = |store: &mut Store, engine: &ChartEngine| {
            let pane = Pane {
                id: 1,
                series: fives.clone(),
                engine,
                live: true,
            };
            store.pass(&[pane], &[], Instant::now());
        };
        let desk = DeskId::new();
        let body = json!({"symbol": "equity:SPY", "when": "above", "price": 0,
            "of": {"indicator": {"name": "rsi", "params": {"length": 14, "calc": "1h"}, "plot": "rsi"}}});
        let (mut trigger, alert) =
            crate::watches::adding(&serde_json::from_value(body).expect("a body"), 0)
                .expect("takes");
        crate::watches::chart_interval(&mut trigger, Timeframe::FiveMinute);
        let sets = crate::watches::Sets::new();
        crate::watches::bind(
            &mut trigger,
            &alert,
            &sets,
            true,
            0,
            &IndicatorHost::of(defs::DEFS),
            desk,
            taji_pane_layout::desk::BarSession::Extended,
            false,
        )
        .expect("binds");
        let mut watch: taji_pane_layout::Watch = crate::watches::new(trigger, alert, 0);
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        store.set_subscriber(crate::data::Subscriber::none());
        store.set_watched(crate::watches::watched(desk, std::slice::from_ref(&watch)));
        let (mut engine, _) = engine(&five[..n - 1], &[]);
        engine.update_bar(tick(&five[n - 1], 99.0));
        pass(&mut store, &engine);
        let id = store.held_request(&hours).expect("a holder on 1h");
        assert!(store.hear(&loaded_on(&hours, id, &hour[..m - 1])));
        let zone = crate::watches::zone("America/New_York");
        // One poll as `turn` runs it after its events: the pass, then the watch.
        let poll =
            |store: &mut Store, engine: &ChartEngine, watch: &mut taji_pane_layout::Watch, now| {
                spy_pass(store, engine);
                let plots = crate::watches::slots(store, watch);
                let (why, closes) = crate::watches::replot(
                    watch,
                    plots,
                    Some(1.0),
                    &IndicatorHost::of(defs::DEFS),
                    DeskId::new(),
                );
                (why, crate::watches::trip(watch, 1.0, &closes, now, &zone))
            };
        let no_value = Some(crate::watches::Unready::Waiting(
            "rsi (1h, 14) has no value at the bar now".into(),
        ));

        // 10:55 forms inside the forming 10:00 hour.
        let (why, fired) = poll(&mut store, &engine, &mut watch, 1);
        assert_eq!((why, fired), (no_value.clone(), None));

        // The hour closes, then the 5m bar closing with it.
        assert!(store.hear(&updated_on(&hours, id, hour[m - 1], true)));
        live_on(&mut store, &mut engine, &fives, five[n - 1], true);
        let (why, fired) = poll(&mut store, &engine, &mut watch, 2);
        assert_eq!(why, None);
        assert!(fired.is_some(), "the closing bar fires");
        let rsi = stream(RSI, &hours, &hour).remove(0);
        assert_eq!(watch.of_value.map(f64::to_bits), Some(rsi[m - 1].to_bits()));

        // 11:00 forms: no value until the next hour closes.
        let eleven = OHLCV {
            time: et(25, 11, 0),
            ..five[n - 1]
        };
        live_on(&mut store, &mut engine, &fives, tick(&eleven, 99.0), false);
        let (why, _) = poll(&mut store, &engine, &mut watch, 3);
        assert_eq!(why, no_value);
    }

    /// Implicitly closing a forming bar with `calc_closes: false` must rebuild
    /// its closing feed with `forming = false` so the committed row carries the
    /// closed upstream calc row rather than the forming one, without recomputing.
    #[test]
    fn implicit_close_of_a_calc_off_bar_reads_the_closed_calc_row() {
        let days = [20, 21, 24, 25];
        let five: Vec<OHLCV> = regular(&days, (9, 30), 300)
            .into_iter()
            .filter(|o| o.time <= et(25, 10, 55))
            .collect();
        let hour: Vec<OHLCV> = regular(&days, (9, 0), 3600)
            .into_iter()
            .filter(|o| o.time <= et(25, 10, 0))
            .collect();
        let (n, m) = (five.len(), hour.len());
        let (fives, hours) = (spy(Timeframe::FiveMinute), spy(Timeframe::OneHour));
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        store.set_subscriber(crate::data::Subscriber::none());
        let (mut engine, _) = engine(&five[..n - 2], &[]);
        let id_off = seat(
            &mut engine,
            "rsi",
            json!({"length": 14, "calc": "1h", "calc_closes": false}),
        );
        engine.update_bar(tick(&five[n - 2], 99.0));
        spy_pass(&mut store, &engine);
        let id = load_hours(&mut store, &engine, &hour[..m - 1]);
        assert!(store.hear(&updated_on(&hours, id, tick(&hour[m - 1], 99.0), false)));
        live_on(
            &mut store,
            &mut engine,
            &fives,
            tick(&five[n - 2], 99.0),
            false,
        );
        let before = recomputes(&store, id_off);
        // A newer 5m tick with no explicit close of 10:50: implicit close.
        live_on(
            &mut store,
            &mut engine,
            &fives,
            tick(&five[n - 1], 99.0),
            false,
        );
        assert_eq!(recomputes(&store, id_off), before);
        let got = store.read(id_off).unwrap().columns[0][n - 2];
        let mut closed_five = five[..n - 2].to_vec();
        closed_five.push(tick(&five[n - 2], 99.0));
        let want = *selected(&closed_five, &hour[..m - 1], false)
            .last()
            .unwrap();
        assert_eq!(got.to_bits(), want.to_bits(), "got {got} want {want}");
    }

    #[test]
    fn an_origin_starts_the_rows_at_its_first_bar() {
        let all = ohlcv(120);
        let (origin, later) = (all[50].time - 30, all[105].time);
        let at = |t: i64| format!(r#"{{"length": 14, "origin": {t}}}"#);
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let (mut engine, ids) = engine(&all[..100], &[("rsi", &at(origin)), ("rsi", &at(later))]);
        pass(&mut store, &[(1, &engine)], Instant::now());
        reads(
            &store,
            ids[0],
            &all[50..100],
            &stream(RSI, &key(), &all[50..100]),
        );
        assert!(store.read(ids[1]).unwrap().times.is_empty());
        for o in &all[100..] {
            live(&mut store, &mut engine, tick(o, 90.0), false);
            live(&mut store, &mut engine, *o, true);
        }
        reads(&store, ids[0], &all[50..], &stream(RSI, &key(), &all[50..]));
        reads(
            &store,
            ids[1],
            &all[105..],
            &stream(RSI, &key(), &all[105..]),
        );
        let read = store.read(ids[0]).unwrap();
        let framed = taji_brokerage::read::decode_ipc(&read.ipc(ids[0], None, None)).unwrap();
        let meta = framed.schema().metadata().clone();
        assert_eq!(meta["origin"], origin.to_string());
        assert!(!meta.contains_key("calc"));
        assert_eq!(read.look.origin, Some(origin));
    }

    /// A session VWAP opens a period at its first bar, its origin's though
    /// mid-session, and at each trading day's open: on a futures chart the
    /// Globex open, 18:00 ET the evening before, not midnight or 09:30.
    #[test]
    fn a_session_vwap_opens_a_period_at_its_origin_and_at_each_trading_days_open() {
        let equity = eth();
        let origin = equity[10].time;
        // `eth` holds 64 bars a session.
        let sessions: Vec<i64> = std::iter::once(origin)
            .chain(equity.iter().step_by(64).skip(1).map(|o| o.time))
            .collect();
        let globex: Vec<i64> = [19, 20, 21]
            .into_iter()
            .map(|day| {
                let date = jiff::civil::date(2026, 10, day);
                taji_brokerage::calendar::et_wall_instant(date, 18, 0)
                    .unwrap()
                    .as_second()
            })
            .collect();
        // 23 hourly bars per Globex day, 18:00 to the 17:00 close.
        let times: Vec<i64> = globex
            .iter()
            .flat_map(|&open| (0..23).map(move |k| open + k * 3600))
            .collect();
        let futures: Vec<OHLCV> = ohlcv(times.len())
            .into_iter()
            .zip(&times)
            .map(|(o, &time)| OHLCV { time, ..o })
            .collect();
        for (symbol, tf, bars, origin, opens) in [
            (
                "equity:AAPL",
                Timeframe::FifteenMinute,
                equity,
                Some(origin),
                sessions,
            ),
            ("future:ESZ26", Timeframe::OneHour, futures, None, globex),
        ] {
            let series = SubscriptionKey::new(crate::it(symbol), tf);
            let mut params = (defs::by_name("vwap").unwrap().defaults)();
            if let Some(at) = origin {
                params["origin"] = json!(at);
            }
            let (engine, ids) = engine(&bars, &[("vwap", &params.to_string())]);
            let mut store = Store::new(IndicatorHost::of(defs::DEFS));
            pass_on(&mut store, &series, &[(1, &engine)], Instant::now());
            let read = store.read(ids[0]).unwrap();
            let bars: Vec<&OHLCV> = (bars.iter())
                .filter(|o| origin.is_none_or(|at| o.time >= at))
                .collect();
            let times: Vec<i64> = bars.iter().map(|o| o.time).collect();
            assert_eq!(read.times, times.as_slice(), "{symbol}");
            let vwap = read.columns[0];
            assert!(vwap.iter().all(|v| v.is_finite()), "{symbol}");
            // A bar that opens a period: its VWAP is its own hlc3 × volume over volume.
            let resets: Vec<i64> = (bars.iter().zip(vwap))
                .filter(|(o, vwap)| {
                    let v = px::to_f64(o.volume);
                    let hlc3 = (px::to_f64(o.high) + px::to_f64(o.low) + px::to_f64(o.close)) / 3.0;
                    vwap.to_bits() == (hlc3 * v / v).to_bits()
                })
                .map(|(o, _)| o.time)
                .collect();
            assert_eq!(resets, opens, "{symbol}");
        }
    }

    /// 5m bars with the random-walk values of [`ohlcv`] over each `(from, to)`
    /// span of unix seconds.
    fn five_minutes(spans: &[(i64, i64)]) -> Vec<OHLCV> {
        let times: Vec<i64> = spans
            .iter()
            .flat_map(|&(from, to)| {
                (0..)
                    .map(move |k| from + k * 300)
                    .take_while(move |&t| t < to)
            })
            .collect();
        ohlcv(times.len())
            .into_iter()
            .zip(times)
            .map(|(o, time)| OHLCV { time, ..o })
            .collect()
    }

    /// The times of the bars where a `vwap` anchored on `anchor` restarts (its
    /// value is the bar's own hlc3), and its values.
    fn vwap_resets(series: &SubscriptionKey, bars: &[OHLCV], anchor: &str) -> (Vec<i64>, Vec<f64>) {
        let mut params = (defs::by_name("vwap").unwrap().defaults)();
        params["anchor"] = json!(anchor);
        let vwap = stream(("vwap", &params.to_string()), series, bars).remove(0);
        let own = |o: &OHLCV| {
            let v = px::to_f64(o.volume);
            (px::to_f64(o.high) + px::to_f64(o.low) + px::to_f64(o.close)) / 3.0 * v / v
        };
        let resets = bars
            .iter()
            .zip(&vwap)
            .filter(|(o, v)| v.to_bits() == own(o).to_bits())
            .map(|(o, _)| o.time)
            .collect();
        (resets, vwap)
    }

    /// The `24h` session day opens at 20:00 ET: the Sunday-night bars
    /// are Monday's.
    #[test]
    fn a_24h_chart_dates_the_night_to_the_next_session() {
        let first = et(9, 20, 0); // Sunday 2025-11-09.
        let bars = five_minutes(&[(first, first + 9 * 3600)]);
        let series = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::FiveMinute)
            .session(EquitySession::H24);
        let (cols, ends) = classified_on(&series, &bars);
        assert!(cols.iter().all(|b| b.date == 20_251_110.0), "Monday's");
        assert!(cols[0].opens);
        assert!(cols[1..].iter().all(|b| !b.opens));
        assert_eq!(ends[0], first + 300);
    }

    /// A VWAP restarts at its session's open alone: on 24h at 20:00, not at
    /// 04:00, 09:30 or 16:00, and by the week at Sunday's 20:00, not at
    /// Monday's; ES's Globex day opens at 18:00 ET the evening before.
    #[test]
    fn a_vwap_resets_at_its_sessions_open_only() {
        let each = |from: (i8, i8), to: (i8, i8)| {
            [10, 11]
                .map(|day| (et(day, from.0, from.1), et(day, to.0, to.1)))
                .to_vec()
        };
        let nights = vec![(et(9, 20, 0), et(10, 20, 0) + 3600)];
        for (case, symbol, session, anchor, spans, want) in [
            (
                "24h",
                "equity:AAPL",
                EquitySession::H24,
                "session",
                nights.clone(),
                [et(9, 20, 0), et(10, 20, 0)],
            ),
            (
                "24h by the week",
                "equity:AAPL",
                EquitySession::H24,
                "week",
                vec![(et(7, 15, 0), et(7, 20, 0)), (et(9, 20, 0), et(11, 5, 0))],
                [et(7, 15, 0), et(9, 20, 0)],
            ),
            (
                "extended",
                "equity:AAPL",
                EquitySession::Extended,
                "session",
                each((4, 0), (20, 0)),
                [et(10, 4, 0), et(11, 4, 0)],
            ),
            (
                "regular",
                "equity:AAPL",
                EquitySession::Regular,
                "session",
                each((9, 30), (16, 0)),
                [et(10, 9, 30), et(11, 9, 30)],
            ),
            (
                "a future, extended",
                "future:ESZ25",
                EquitySession::Extended,
                "session",
                vec![(et(9, 18, 0), et(10, 17, 0)), (et(10, 18, 0), et(11, 6, 0))],
                [et(9, 18, 0), et(10, 18, 0)],
            ),
            (
                "a future, regular",
                "future:ESZ25",
                EquitySession::Regular,
                "session",
                each((9, 30), (16, 15)),
                [et(10, 9, 30), et(11, 9, 30)],
            ),
        ] {
            let series =
                SubscriptionKey::new(crate::it(symbol), Timeframe::FiveMinute).session(session);
            let (resets, _) = vwap_resets(&series, &five_minutes(&spans), anchor);
            assert_eq!(resets, want, "{case}");
        }

        let series = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::FiveMinute)
            .session(EquitySession::H24);
        let bars = five_minutes(&nights);
        let (_, vwap) = vwap_resets(&series, &bars, "session");
        let at = |t: i64| bars.iter().position(|o| o.time == t).unwrap();
        assert_ne!(
            vwap[at(et(10, 17, 0))].to_bits(),
            vwap[at(et(10, 15, 55))].to_bits(),
            "the post-market bars move it"
        );
    }

    #[test]
    fn calc_faults_name_why_and_calc_at_the_charts_interval_is_the_plain_instance() {
        let five = regular(&[24, 25], (9, 30), 300);
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let (engine, ids) = engine(
            &five,
            &[
                ("obv", "{}"),
                ("rsi", r#"{"length": 14}"#),
                ("rsi", r#"{"length": 14, "calc": "5m"}"#),
                ("rsi", r#"{"length": 14, "calc": "1m"}"#),
            ],
        );
        spy_pass(&mut store, &engine);
        assert_eq!(store.bound[&ids[1]].key, store.bound[&ids[2]].key);
        assert_eq!(
            store.read(ids[2]).unwrap().look.legend.len(),
            2,
            "no calc word"
        );
        let read = store.read(ids[3]).expect("listed");
        assert_eq!(
            read.fault.as_ref().map(ToString::to_string).as_deref(),
            Some("calc 1m is below the chart's 5m")
        );
        assert!(read.times.is_empty());
        assert!(store.read(ids[1]).unwrap().fault.is_none());

        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let pane = Pane {
            id: 1,
            series: spy(Timeframe::FiveMinute),
            engine: &engine,
            live: false,
        };
        store.pass(&[pane], &[], Instant::now());
        let read = store.read(ids[3]).unwrap();
        assert_eq!(
            read.fault.as_ref().map(ToString::to_string).as_deref(),
            Some("calc 1m is below the chart's 5m")
        );
        let (frozen, f) = self::engine(&five, &[RSI_1H]);
        let pane = Pane {
            id: 2,
            series: spy(Timeframe::FiveMinute),
            engine: &frozen,
            live: false,
        };
        store.pass(&[pane], &[], Instant::now());
        assert_eq!(
            store
                .read(f[0])
                .unwrap()
                .fault
                .as_ref()
                .map(ToString::to_string)
                .as_deref(),
            Some("calc needs a live chart")
        );
    }

    /// A 1h SMA of the 5m chart's OBV computes on each 1h bar over the OBV
    /// row closed by that bar's end, and carries its rows as any `calc`
    /// does; its inner key reads the chart's OBV key, shared by an equal
    /// binding.
    #[test]
    fn calc_on_a_plot_source_computes_on_the_upstream_closed_by_each_calc_bar() {
        let five = regular(&DAYS, (9, 30), 300);
        let hour = regular(&DAYS, (9, 30), 3600);
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        store.set_subscriber(crate::data::Subscriber::none());
        let (mut engine, ids) = engine(&five, &[("obv", "{}")]);
        let params = reading(ids[0], "obv", json!({"period": 9, "calc": "1h"}));
        let sma = seat(&mut engine, "sma", params.clone());
        let twin = seat(&mut engine, "sma", params);
        let plain = seat(
            &mut engine,
            "sma",
            reading(ids[0], "obv", json!({"period": 9})),
        );
        spy_pass(&mut store, &engine);
        load_hours(&mut store, &engine, &hour);

        let key = store.bound[&sma].key.clone();
        assert_eq!(key.keyed, Keyed::Projected { closes: true });
        assert_eq!(store.bound[&twin].key, key);
        let inner = &key.sources[0];
        assert_eq!(inner.series, spy(Timeframe::OneHour));
        assert_eq!(inner.sources, [store.bound[&ids[0]].key.clone()]);
        let plain = &store.bound[&plain].key;
        assert_eq!(
            (&plain.keyed, &plain.series, &plain.sources),
            (&inner.keyed, &spy(Timeframe::FiveMinute), &inner.sources)
        );
        assert!(
            matches!(&inner.keyed, Keyed::Indicator { params, .. } if params.contains("\"@0.obv\""))
        );

        let obv = column_of(&store, ids[0], 0);
        let ends: Vec<i64> = five.iter().map(|o| closes_at(o.time, 300)).collect();
        let src: Vec<f64> = hour
            .iter()
            .map(|o| {
                let end = closes_at(o.time, 3600);
                ends.iter()
                    .rposition(|&e| e <= end)
                    .map_or(f64::NAN, |k| obv[k])
            })
            .collect();
        let hourly = stream_over(
            ("sma", r#"{"period": 9}"#),
            &spy(Timeframe::OneHour),
            &hour,
            Some(&src),
        );
        let want: Vec<f64> = picks(&five, &hour, true)
            .into_iter()
            .map(|k| k.map_or(f64::NAN, |k| hourly[0][k]))
            .collect();
        let read = store.read(sma).expect("listed");
        assert_eq!(read.fault, None);
        assert!(want.iter().filter(|v| v.is_finite()).count() > 20);
        bitwise(read.columns[0], &want);
    }

    /// With `calc_closes` off, a 1h SMA of the 5m chart's OBV serves on the
    /// live bar the forming 1h row over the forming OBV row, as a field
    /// source's forming calc row.
    #[test]
    fn calc_closes_off_on_a_plot_source_serves_the_forming_calc_row_on_the_live_bar() {
        let five: Vec<OHLCV> = regular(&DAYS, (9, 30), 300)
            .into_iter()
            .filter(|o| o.time <= et(25, 10, 55))
            .collect();
        let hour: Vec<OHLCV> = regular(&DAYS, (9, 30), 3600)
            .into_iter()
            .filter(|o| o.time <= et(25, 10, 30))
            .collect();
        let (n, m) = (five.len(), hour.len());
        let (fives, hours) = (spy(Timeframe::FiveMinute), spy(Timeframe::OneHour));
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        store.set_subscriber(crate::data::Subscriber::none());
        let (mut engine, ids) = engine(&five[..n - 1], &[("obv", "{}")]);
        let params = json!({"period": 9, "calc": "1h", "calc_closes": false});
        let sma = seat(&mut engine, "sma", reading(ids[0], "obv", params));
        engine.update_bar(tick(&five[n - 1], 99.0));
        spy_pass(&mut store, &engine);
        let id = load_hours(&mut store, &engine, &hour[..m - 1]);
        let forming = tick(&hour[m - 1], 97.0);
        assert!(store.hear(&updated_on(&hours, id, forming, false)));
        live_on(
            &mut store,
            &mut engine,
            &fives,
            tick(&five[n - 1], 97.0),
            false,
        );

        let obv = column_of(&store, ids[0], 0);
        let ends: Vec<i64> = five.iter().map(|o| closes_at(o.time, 300)).collect();
        let mut src: Vec<f64> = hour[..m - 1]
            .iter()
            .map(|o| {
                let end = closes_at(o.time, 3600);
                ends.iter()
                    .rposition(|&e| e <= end)
                    .map_or(f64::NAN, |k| obv[k])
            })
            .collect();
        src.push(obv[n - 1]);
        let mut bars = hour[..m - 1].to_vec();
        bars.push(forming);
        let hourly = stream_over(("sma", r#"{"period": 9}"#), &hours, &bars, Some(&src));
        let last = store.read(sma).expect("listed").columns[0][n - 1];
        assert_ne!(hourly[0][m - 1].to_bits(), hourly[0][m - 2].to_bits());
        assert_eq!(last.to_bits(), hourly[0][m - 1].to_bits(), "{last}");
    }

    /// A Desk custom takes `calc` and `origin` beside its manifest's inputs,
    /// bound and in an alert slot.
    #[test]
    fn heavy_a_custom_bound_or_watched_with_calc_or_origin_computes() {
        let five = regular(&DAYS, (9, 30), 300);
        let hour = regular(&DAYS, (9, 30), 3600);
        let (mut store, _, desk) = scripted(&[("x", 1, RSI_RS)]);
        store.set_subscriber(crate::data::Subscriber::none());
        let (mut engine, _) = engine(&five, &[]);
        let origin = five[100].time;
        let from = seat(&mut engine, "x", json!({"origin": origin}));
        let hourly = seat(&mut engine, "x", json!({"calc": "1h"}));
        store.set_watched(vec![Watched {
            desk,
            reads: Reads::Plot {
                definition: "x".into(),
                params: json!({"calc": "1h", "origin": origin}),
            },
            ..watching(0, spy(Timeframe::FiveMinute), ("rsi", "{}"))
        }]);
        spy_pass(&mut store, &engine);
        load_hours(&mut store, &engine, &hour);

        let read = store.read(from).unwrap();
        assert_eq!(read.fault, None);
        assert_eq!(read.times.first(), Some(&origin));
        assert_eq!(read.times.len(), five.len() - 100);
        assert_eq!(read.look.origin, Some(origin));
        let read = store.read(hourly).unwrap();
        assert_eq!(read.fault, None);
        assert_eq!(read.times.len(), five.len());
        assert!(read.columns[0].last().unwrap().is_finite());
        assert_eq!(read.look.legend.last().unwrap().0, "1h");
        let (rows, _) = rsi_rows(&store);
        assert_eq!(rows.len(), five.len() - 100);
        assert!(rows.last().unwrap().is_finite());
    }

    /// An upstream's close before its reader's origin leaves the reader
    /// nothing to catch up on: no pass recomputes it.
    #[test]
    fn an_upstream_close_before_the_readers_origin_recomputes_nothing() {
        let all = ohlcv(120);
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let (mut engine, ids) = engine(&all[..100], &[("obv", "{}")]);
        let origin = all[110].time;
        let sma = seat(
            &mut engine,
            "sma",
            reading(ids[0], "obv", json!({"period": 9, "origin": origin})),
        );
        pass(&mut store, &[(1, &engine)], Instant::now());
        let reader = store.bound[&sma].key.clone();
        let before = store.instances[&reader].recomputes;
        live(&mut store, &mut engine, all[100], true);
        pass(&mut store, &[(1, &engine)], Instant::now());
        assert_eq!(store.instances[&reader].recomputes, before);
        assert!(store.read(sma).unwrap().times.is_empty());
        for o in &all[101..] {
            live(&mut store, &mut engine, *o, true);
        }
        pass(&mut store, &[(1, &engine)], Instant::now());
        assert_eq!(store.instances[&reader].recomputes, before);
        let src = column_of(&store, ids[0], 0);
        let want = stream_over(
            ("sma", r#"{"period": 9}"#),
            &key(),
            &all[110..],
            Some(&src[110..]),
        );
        reads(&store, sma, &all[110..], &want);
    }

    const MA_SRC: &str = include_str!("../../taji-script/examples/ma_src.rs");
    const RSI_HTF: &str = include_str!("../../taji-script/examples/rsi_htf.rs");
    const VWAP_ANCHOR: &str = include_str!("../../taji-script/examples/vwap_anchor.rs");

    /// `a`'s rows equal `b`'s, times, forming and each of `b`'s columns bit for bit.
    fn same_reads(store: &Store, a: ObjectId, b: ObjectId) {
        let (a, b) = (store.read(a).unwrap(), store.read(b).unwrap());
        assert_eq!((&a.fault, &b.fault), (&None, &None));
        assert_eq!((a.times, a.forming), (b.times, b.forming));
        assert!(a.columns.len() >= b.columns.len());
        for (a, b) in a.columns.iter().zip(&b.columns) {
            bitwise(a, b);
        }
    }

    #[test]
    fn heavy_ma_src_of_obv_is_the_built_in_sma_of_obv() {
        let all = ohlcv(102);
        let (mut store, _, _) = scripted(&[("ma_src", 1, MA_SRC)]);
        let (mut engine, ids) = engine(&all[..100], &[("obv", "{}")]);
        let obv = json!({"binding": ids[0].0.to_string(), "plot": "obv"});
        let custom = seat(&mut engine, "ma_src", json!({"src": obv, "length": 9}));
        let sma = seat(
            &mut engine,
            "sma",
            reading(ids[0], "obv", json!({"period": 9})),
        );
        pass(&mut store, &[(1, &engine)], Instant::now());
        same_reads(&store, sma, custom);
        for o in &all[100..] {
            live(&mut store, &mut engine, tick(o, 90.0), false);
            same_reads(&store, sma, custom);
            live(&mut store, &mut engine, *o, true);
            same_reads(&store, sma, custom);
        }
        assert!(
            store.read(custom).unwrap().columns[0]
                .last()
                .unwrap()
                .is_finite()
        );
        let key = &store.bound[&custom].key;
        assert_eq!(key.sources, vec![store.bound[&ids[0]].key.clone()]);
        assert_eq!(key.depth(), 1);
        assert_eq!(
            store.read(custom).unwrap().look.legend,
            vec![
                ("OBV: OnBalanceVolume".to_string(), Some("src".to_string())),
                ("9".to_string(), Some("length".to_string())),
            ]
        );
    }

    /// SPY 5m bars from 09:30 and 1h bars on the clock hour, 19–25 November
    /// 2025, through 10:55 and 10:00 on the 25th: both last bars close at 11:00.
    fn fives_and_hours() -> (Vec<OHLCV>, Vec<OHLCV>) {
        let days = [19, 20, 21, 24, 25];
        let five = regular(&days, (9, 30), 300)
            .into_iter()
            .filter(|o| o.time <= et(25, 10, 55))
            .collect();
        let hour = regular(&days, (9, 0), 3600)
            .into_iter()
            .filter(|o| o.time <= et(25, 10, 0))
            .collect();
        (five, hour)
    }

    /// `engine` holds all of `five` but the last; that one forms, the 1h
    /// holder loads all of `hour` but the last, which forms, and a pass; then
    /// the 5m close, the late 1h close, a pass, and a tick and the close of
    /// the 5m bar at 11:00: `check` after each.
    fn late_hour(
        store: &mut Store,
        engine: &mut ChartEngine,
        (five, hour): (&[OHLCV], &[OHLCV]),
        mut check: impl FnMut(&Store),
    ) {
        let (n, m) = (five.len(), hour.len());
        let hours = spy(Timeframe::OneHour);
        engine.update_bar(tick(&five[n - 1], 99.0));
        spy_pass(store, engine);
        let id = load_hours(store, engine, &hour[..m - 1]);
        assert!(store.hear(&updated_on(&hours, id, tick(&hour[m - 1], 99.0), false)));
        spy_pass(store, engine);
        check(store);
        live_on(
            store,
            engine,
            &spy(Timeframe::FiveMinute),
            five[n - 1],
            true,
        );
        check(store);
        assert!(store.hear(&updated_on(&hours, id, hour[m - 1], true)));
        check(store);
        spy_pass(store, engine);
        check(store);
        let eleven = OHLCV {
            time: et(25, 11, 0),
            ..five[n - 1]
        };
        for (bar, closed) in [(tick(&eleven, 99.0), false), (eleven, true)] {
            live_on(store, engine, &spy(Timeframe::FiveMinute), bar, closed);
            check(store);
        }
    }

    /// `id`'s instance's recompute count.
    fn recomputes(store: &Store, id: ObjectId) -> usize {
        store.instances[&store.bound[&id].key].recomputes
    }

    #[test]
    fn heavy_rsi_htf_is_the_built_in_rsi_on_1h_with_a_shared_origin() {
        let (five, hour) = fives_and_hours();
        let origin = et(20, 10, 0);
        let (mut store, _, _) = scripted(&[("rsi_htf", 1, RSI_HTF)]);
        store.set_subscriber(crate::data::Subscriber::none());
        let rsi =
            format!(r#"{{"length": 14, "calc": "1h", "calc_closes": false, "origin": {origin}}}"#);
        let (mut engine, ids) = engine(&five[..five.len() - 1], &[("rsi", &rsi)]);
        let custom = seat(
            &mut engine,
            "rsi_htf",
            json!({"length": 14, "origin": origin}),
        );
        let (mut last, mut counts) = (Vec::new(), Vec::new());
        late_hour(&mut store, &mut engine, (&five, &hour), |store| {
            if last.is_empty() {
                // The forming 5m bar copies the forming 1h row, which the
                // script's `.last` never reads: every row but that one.
                let (a, b) = (store.read(ids[0]).unwrap(), store.read(custom).unwrap());
                assert!(a.forming && b.forming);
                assert_eq!(a.times, b.times);
                let closed = a.times.len() - 1;
                for (a, b) in a.columns.iter().zip(&b.columns) {
                    bitwise(&a[..closed], &b[..closed]);
                }
            } else {
                same_reads(store, ids[0], custom);
            }
            last.push(*store.read(custom).unwrap().columns[0].last().unwrap());
            counts.push(recomputes(store, custom));
        });
        assert!(last[3].is_finite() && last[5].is_finite());
        assert_eq!(
            counts[3..],
            [counts[3]; 3],
            "the 11:00 tick and close advance"
        );
        assert_eq!(last[1].to_bits(), last[2].to_bits(), "no pass yet");
        assert_ne!(
            last[2].to_bits(),
            last[3].to_bits(),
            "the pass read the late close"
        );
        let key = &store.bound[&custom].key;
        let bars = Key {
            keyed: Keyed::Bars,
            series: spy(Timeframe::OneHour),
            frozen: None,
            sources: Vec::new(),
            origin: Some(origin),
        };
        assert_eq!((&key.sources, key.depth()), (&vec![bars], 1));
    }

    /// A hub answering `corporate_actions` with Alpaca's body of `actions`
    /// and `earnings` with Robinhood's of `earnings`, each row on the
    /// symbol asked.
    struct Rows {
        actions: Value,
        earnings: Value,
    }

    #[async_trait::async_trait]
    impl taji_trading::hub::HistoryPlane for Rows {
        async fn get(
            &self,
            g: &taji_brokerage::Get,
            policy: &taji_brokerage::Policy,
            now: i64,
        ) -> Result<Result<taji_brokerage::Answer, taji_brokerage::Miss>, taji_brokerage::ReadError>
        {
            let empty = taji_trading::hub::store::Store::temp();
            taji_trading::hub::answer(self, &empty, g, policy, now).await
        }

        async fn fetch(
            &self,
            ask: &taji_brokerage::Get,
            _: &taji_brokerage::Policy,
            _: &taji_trading::hub::store::Paid,
        ) -> Result<taji_brokerage::Answer, taji_brokerage::ReadError> {
            let symbol = ask.symbols.first().map(|s| s.key()).unwrap_or_default();
            let on = |rows: &Value, key: &str| {
                let mut rows = rows.clone();
                for row in rows.as_array_mut().into_iter().flatten() {
                    row[key] = json!(symbol);
                }
                rows
            };
            let body = match ask.product {
                taji_brokerage::DataProduct::Earnings => json!({"product": "earnings",
                    "class": "equity", "provider": "robinhood-agentic",
                    "rows": on(&self.earnings, "symbol")}),
                _ => json!({"product": "corporate_actions", "class": "equity",
                    "provider": "alpaca", "rows": on(&self.actions, "symbol")}),
            };
            Ok(taji_trading::hub::native_answer(ask, &body))
        }
    }

    /// AAPL's rows: a cash dividend ex 2024-01-09, a spin-off ex 2024-01-10
    /// and a forward split ex 2024-01-11; reports before the open on
    /// 2024-01-04 and after the close on 2024-01-10.
    fn actioned() -> Rows {
        let _vendors = crate::wire::fixture::composed();
        Rows {
            actions: json!([
                {"type": "cash_dividend", "ex_date": "2024-01-09", "rate": 0.24},
                {"type": "spin_off", "source_symbol": "AAPL", "new_symbol": "X", "ex_date": "2024-01-10"},
                {"type": "split", "kind": "forward", "ex_date": "2024-01-11", "old_rate": 1, "new_rate": 4},
            ]),
            earnings: json!([
                {"date": "2024-01-04", "timing": "am", "year": 2024, "quarter": 1,
                    "eps_estimate": "2.10", "eps_actual": "2.18"},
                {"date": "2024-01-10", "timing": "pm", "year": 2024, "quarter": 2,
                    "eps_estimate": "1.00", "eps_actual": "0.90"},
            ]),
        }
    }

    /// `rows`' earnings for `symbol` as a fetch at `at` holds them: every
    /// row's `knowable_utc` that fetch, reported or not.
    fn fetched_at(rows: &Rows, item: &Subject, at: i64) -> Dates {
        let now =
            chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now()).timestamp();
        let g = taji_brokerage::Get {
            from: Some(0),
            ..taji_brokerage::Get::new(
                taji_brokerage::DataProduct::Earnings,
                vec![item.clone()],
                now,
            )
        };
        let answer = crate::wire::data::answer(&g, &taji_brokerage::Policy::default(), rows, now)
            .expect("an answer");
        let mut dates = Dates::new();
        for batch in answer.parts.iter().filter_map(|part| part.rows.batch()) {
            let mut columns = batch.columns().to_vec();
            let at_col = batch.schema().index_of("knowable_utc").expect("a knowable");
            columns[at_col] = Arc::new(arrow::array::Int64Array::from(vec![at; batch.num_rows()]));
            let batch = RecordBatch::try_new(batch.schema(), columns).expect("the same schema");
            for (event, d) in dated_of(&batch) {
                dates.insert(event, d.into());
            }
        }
        dates
    }

    /// AAPL daily bars from 2024-01-02, one a day.
    fn daily(n: usize) -> (SubscriptionKey, Vec<OHLCV>) {
        let bars = ohlcv(n)
            .into_iter()
            .enumerate()
            .map(|(i, o)| OHLCV {
                time: 1_704_153_600 + i as i64 * 86_400,
                ..o
            })
            .collect();
        (
            SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::Daily),
            bars,
        )
    }

    /// A weekly bar holds the event dated inside its week: `request.dividends`
    /// lands on the bar whose span holds the ex date.
    #[test]
    fn a_weekly_bar_carries_the_events_inside_its_week() {
        let bars: Vec<OHLCV> = ohlcv(6)
            .into_iter()
            .enumerate()
            .map(|(i, o)| OHLCV {
                // Mondays from 2024-01-08.
                time: 1_704_672_000 + i as i64 * 7 * 86_400,
                ..o
            })
            .collect();
        let series = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::Weekly);
        let (engine, ids) = engine(&bars, &[("vwap", r#"{"anchor": "dividends"}"#)]);
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        // A Wednesday in the third week, and a Friday in the fifth.
        store.set_dates(
            &crate::it("equity:AAPL"),
            anchor::Event::Dividends,
            vec![20_240_124.0, 20_240_209.0],
        );
        pass_on(&mut store, &series, &[(1, &engine)], Instant::now());
        let read = store.read(ids[0]).expect("a read");
        assert_eq!(read.fault, None);
        let hlc3 = |o: &OHLCV| (px::to_f64(o.high) + px::to_f64(o.low) + px::to_f64(o.close)) / 3.0;
        let vwap = read.columns[0];
        assert!(vwap[..2].iter().all(|v| v.is_nan()), "{vwap:?}");
        assert_eq!(vwap[2], hlc3(&bars[2]));
        assert_ne!(vwap[3], hlc3(&bars[3]));
        assert_eq!(vwap[4], hlc3(&bars[4]));
    }

    /// Polls `store` on `series` until `done`, or fails naming `what` after
    /// a minute: a read off the pass waits on whatever else the machine runs.
    pub(crate) fn until(
        store: &mut Store,
        series: &SubscriptionKey,
        engine: &ChartEngine,
        now: Instant,
        what: &str,
        done: impl Fn(&Store) -> bool,
    ) {
        taji_types::testing::until(what, || {
            pass_on(store, series, &[(1, engine)], now);
            done(store)
        });
    }

    /// An alert's slot on dividends waits on the read, then says why it refused.
    #[test]
    fn an_alert_on_an_event_anchor_waits_then_says_why_its_read_refused() {
        let (series, bars) = daily(12);
        let (engine, _) = engine(&bars, &[]);
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        store.set_read_actions(Arc::new(|_, _, _| Err("vendor down".into())));
        store.set_watched(vec![watching(
            0,
            series.clone(),
            ("vwap", r#"{"anchor": "dividends"}"#),
        )]);
        let fault = |store: &Store| match store.watched(uuid::Uuid::nil(), 0, "vwap") {
            Some(Err(why)) => Some(why),
            _ => None,
        };
        pass_on(&mut store, &series, &[(1, &engine)], Instant::now());
        assert_eq!(fault(&store).as_deref(), Some(WAITING));
        until(
            &mut store,
            &series,
            &engine,
            Instant::now(),
            "never refused",
            |s| fault(s).as_deref() == Some("corporate actions: vendor down"),
        );
    }

    /// A read that ends without an answer refuses, and each refusal in a row
    /// doubles the wait before the next read, counted from the refusal.
    #[test]
    fn a_refused_read_is_asked_again_after_a_doubling_wait() {
        let (series, bars) = daily(12);
        let (engine, ids) = engine(&bars, &[("vwap", r#"{"anchor": "splits"}"#)]);
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = asked.clone();
        store.set_read_actions(Arc::new(move |_, _, _| {
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            panic!("the reader broke")
        }));
        let reads = || asked.load(std::sync::atomic::Ordering::SeqCst);
        let refused = |s: &Store| {
            let fault = s.read(ids[0]).expect("a read").fault;
            fault
                == Some(
                    "corporate actions: the read ended without an answer"
                        .to_string()
                        .into(),
                )
        };
        let t0 = Instant::now();
        pass_on(&mut store, &series, &[(1, &engine)], t0);
        let t0 = t0 + Duration::from_secs(45);
        until(&mut store, &series, &engine, t0, "never refused", refused);
        assert_eq!(reads(), 1);
        // One refusal: asked again 60 s after it.
        pass_on(
            &mut store,
            &series,
            &[(1, &engine)],
            t0 + Duration::from_secs(59),
        );
        assert_eq!(reads(), 1);
        let t1 = t0 + Duration::from_secs(60);
        until(
            &mut store,
            &series,
            &engine,
            t1,
            "never asked again",
            |_| reads() == 2,
        );
        until(
            &mut store,
            &series,
            &engine,
            t1,
            "never refused again",
            |s| {
                refused(s)
                    && s.actions[&(crate::it("equity:AAPL"), EventRead::Actions)]
                        .reading
                        .is_none()
            },
        );
        // Two in a row: 120 s.
        pass_on(
            &mut store,
            &series,
            &[(1, &engine)],
            t1 + Duration::from_secs(119),
        );
        assert_eq!(reads(), 2);
        let t2 = t1 + Duration::from_secs(120);
        until(
            &mut store,
            &series,
            &engine,
            t2,
            "never asked a third time",
            |_| reads() == 3,
        );
    }

    /// A binding whose params fail their schema reads no corporate actions.
    #[test]
    fn an_event_anchor_with_bad_params_reads_nothing() {
        let (series, bars) = daily(12);
        let (engine, ids) = engine(&bars, &[("vwap", r#"{"anchor": "dividends", "nope": 1}"#)]);
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        store.set_read_actions(Arc::new(|_, _, _| panic!("a read was asked")));
        pass_on(&mut store, &series, &[(1, &engine)], Instant::now());
        let fault = store.read(ids[0]).expect("a read").fault.expect("a fault");
        assert!(fault.message.contains("nope"), "{fault}");
        assert!(store.actions.is_empty());
    }

    #[test]
    fn corporate_actions_and_earnings_read_as_dated_events() {
        let now =
            chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now()).timestamp();
        let rows = actioned();
        let read = |symbol: &str, read: EventRead| {
            read_actions(&crate::it(symbol), 1_704_153_600, read, &rows, now).expect("read")
        };
        let actions = read("equity:AAPL", EventRead::Actions);
        let midnight = |day: i8| {
            jiff::civil::date(2024, 1, day)
                .to_zoned_datetime(jiff::tz::TimeZone::get("America/New_York").unwrap())
                .unwrap()
                .timestamp()
                .as_second()
        };
        let nan = f64::NAN;
        let fields = |d: &Dated| (d.date, d.knowable, d.values.map(f64::to_bits));
        let of = |dates: &Dates, e: anchor::Event| dates[&e].iter().map(fields).collect::<Vec<_>>();
        let want = |date, knowable, values: [f64; 4]| (date, knowable, values.map(f64::to_bits));
        // Alpaca states no announcement: knowable when its ex date ends.
        assert_eq!(
            of(&actions, anchor::Event::Dividends),
            [want(20_240_109.0, midnight(10), [0.24, nan, nan, nan])]
        );
        assert_eq!(
            of(&actions, anchor::Event::Splits),
            [want(20_240_111.0, midnight(12), [1.0, 4.0, nan, nan])]
        );
        assert!(!actions.contains_key(&anchor::Event::Earnings));
        // Before the open: knowable at 09:30; after the close: when its day ends.
        let earnings = read("equity:AAPL", EventRead::Earnings);
        let open = midnight(4) + 9 * 3600 + 1800;
        assert_eq!(
            of(&earnings, anchor::Event::Earnings),
            [
                want(20_240_104.0, open, [2.10, 2.18, 0.08, 3.8095]),
                want(20_240_110.0, midnight(11), [1.0, 0.9, -0.1, -10.0]),
            ]
        );
        // Fetched before either report: each known when it is out.
        let early = fetched_at(&rows, &crate::it("equity:AAPL"), midnight(2));
        let known: Vec<i64> = early[&anchor::Event::Earnings]
            .iter()
            .map(|d| d.knowable)
            .collect();
        assert_eq!(known, [open, midnight(11)]);
        for read_ in [EventRead::Actions, EventRead::Earnings] {
            let coin = read("crypto:BTC/USD", read_);
            assert!(coin.values().all(|d| d.is_empty()));
        }
    }

    #[test]
    fn a_binding_on_dividends_or_earnings_waits_on_its_read_then_serves() {
        let (series, bars) = daily(12);
        let specs = [
            ("vwap", r#"{"anchor": "dividends"}"#),
            ("vwap", r#"{"anchor": "earnings"}"#),
        ];
        let (mut engine, ids) = engine(&bars, &specs);
        let defaults = (defs::by_name("sma").expect("a built-in").defaults)();
        let reader = seat(&mut engine, "sma", reading(ids[0], "vwap", defaults));
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let (open, gate) = std::sync::mpsc::channel::<()>();
        let gate = Mutex::new(gate);
        store.set_read_actions(Arc::new(move |symbol, from, read| {
            let _ = gate.lock().expect("the gate").recv();
            read_actions(
                symbol,
                from,
                read,
                &actioned(),
                chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now()).timestamp(),
            )
        }));
        pass_on(&mut store, &series, &[(1, &engine)], Instant::now());
        for (id, waits) in [
            (ids[0], WAITING),
            (ids[1], WAITING_EARNINGS),
            (reader, WAITING),
        ] {
            let read = store.read(id).expect("a read");
            assert_eq!(
                json!(read.fault),
                json!({ "kind": "waiting", "message": waits })
            );
            assert_eq!(read.fault.unwrap().to_string(), waits);
            assert!(read.times.is_empty());
        }

        open.send(()).expect("the reader waits");
        open.send(()).expect("the reader waits");
        until(
            &mut store,
            &series,
            &engine,
            Instant::now(),
            "the reads never arrived",
            |s| {
                ids.iter()
                    .all(|&id| s.read(id).expect("a read").fault.is_none())
            },
        );
        let hlc3 = |o: &OHLCV| (px::to_f64(o.high) + px::to_f64(o.low) + px::to_f64(o.close)) / 3.0;
        let vwap = |id: ObjectId| store.read(id).expect("a read").columns[0].to_vec();
        // Each event's bar opens its period: na before the first, its own hlc3 on it.
        for (id, events) in [(ids[0], vec![7]), (ids[1], vec![2, 8])] {
            let vwap = vwap(id);
            assert_eq!(vwap.len(), bars.len());
            assert!(vwap[..events[0]].iter().all(|v| v.is_nan()), "{vwap:?}");
            for k in events {
                assert_eq!(vwap[k], hlc3(&bars[k]), "bar {k}");
            }
        }
        let dividends = vwap(ids[0]);
        let (v7, v8) = (px::to_f64(bars[7].volume), px::to_f64(bars[8].volume));
        assert_eq!(
            dividends[8],
            (hlc3(&bars[7]) * v7 + hlc3(&bars[8]) * v8) / (v7 + v8)
        );
    }

    #[test]
    fn heavy_vwap_anchor_resets_where_the_built_in_session_vwap_does() {
        let bars = eth();
        let series = SubscriptionKey::new(crate::it("equity:AAPL"), Timeframe::FifteenMinute);
        let held = bars.len() - 64;
        let (mut store, _, _) = scripted(&[("vwap_anchor", 1, VWAP_ANCHOR)]);
        let params = (defs::by_name("vwap").unwrap().defaults)().to_string();
        let (mut engine, ids) = engine(&bars[..held], &[("vwap", &params)]);
        let custom = seat(&mut engine, "vwap_anchor", json!({}));
        let pane = Pane {
            id: 1,
            series: series.clone(),
            engine: &engine,
            live: true,
        };
        store.pass(&[pane], &[], Instant::now());
        for o in &bars[held..] {
            live_on(&mut store, &mut engine, &series, tick(o, 90.0), false);
            live_on(&mut store, &mut engine, &series, *o, true);
        }
        // A reset bar's VWAP is its own: hlc3 × volume over volume.
        let resets = |id: ObjectId| -> Vec<usize> {
            let read = store.read(id).unwrap();
            assert_eq!(read.times.len(), bars.len());
            (0..bars.len())
                .filter(|&i| {
                    let (o, v) = (&bars[i], px::to_f64(bars[i].volume));
                    let hlc3 = (px::to_f64(o.high) + px::to_f64(o.low) + px::to_f64(o.close)) / 3.0;
                    read.columns[0][i].to_bits() == (hlc3 * v / v).to_bits()
                })
                .collect()
        };
        let want = resets(ids[0]);
        assert_eq!(want.len(), 20, "each session's first bar: {want:?}");
        assert_eq!(resets(custom), want);
        assert_eq!(
            store.read(custom).unwrap().look.legend,
            vec![("session".to_string(), Some("anchor".to_string()))]
        );
    }

    /// A custom plotting its series `h`, `d.bars("h")<bars>`: `ctx.last(h).time` and `ctx.changed(h)`.
    fn data_script(bars: &str) -> String {
        format!(
            r#"use taji::*;

#[derive(Clone)]
pub struct Data {{
    h: Series,
    t: Plot,
    ch: Plot,
}}

impl Indicator for Data {{
    const NAME: &'static str = "Data";
    const PANE: Pane = Pane::Own;
    fn new(d: &mut Declare) -> Self {{
        let h = d.bars("h"){bars}.done();
        Data {{ h, t: d.plot("t", Kind::Line), ch: d.plot("ch", Kind::Line) }}
    }}
    fn next(&mut self, _: &Bar, ctx: &Ctx, out: &mut Out<'_>) {{
        out.set(self.t, ctx.last(self.h).time);
        out.set(self.ch, u8::from(ctx.changed(self.h)));
    }}
}}

taji::export!(Data);
"#
        )
    }

    const HOURLY: &str = r#".interval("1h")"#;

    /// `ch` is 1 exactly where `t` (`ctx.last(h).time`) moves from the row before.
    fn changes_where_time_moves(store: &Store, id: ObjectId) -> usize {
        let read = store.read(id).unwrap();
        assert_eq!(read.fault, None);
        let (t, ch) = (read.columns[0], read.columns[1]);
        for i in 0..t.len() {
            let moved = t[i].is_finite() && (i == 0 || t[i - 1].to_bits() != t[i].to_bits());
            assert_eq!(ch[i], f64::from(u8::from(moved)), "row {i}");
        }
        ch.iter().filter(|&&c| c == 1.0).count()
    }

    /// `id`'s last row: forming, `ctx.last(h).time` and `ctx.changed(h)`.
    fn last_row(store: &Store, id: ObjectId) -> (bool, f64, f64) {
        let read = store.read(id).unwrap();
        let last = |c: &[f64]| *c.last().unwrap();
        (read.forming, last(read.columns[0]), last(read.columns[1]))
    }

    #[test]
    fn heavy_a_data_entry_changes_exactly_where_its_last_time_does() {
        let (five, hour) = fives_and_hours();
        let (mut store, _, _) = scripted(&[("data", 1, &data_script(HOURLY))]);
        store.set_subscriber(crate::data::Subscriber::none());
        let (mut engine, _) = engine(&five[..five.len() - 1], &[]);
        let custom = seat(&mut engine, "data", json!({}));
        let (mut changes, mut rows, mut counts) = (Vec::new(), Vec::new(), Vec::new());
        late_hour(&mut store, &mut engine, (&five, &hour), |store| {
            changes.push(changes_where_time_moves(store, custom));
            rows.push(last_row(store, custom));
            counts.push(recomputes(store, custom));
        });
        assert_eq!(changes[3], hour.len(), "one change per 1h bar");
        assert!(
            counts[3] > counts[2],
            "the pass recomputed it over the late close"
        );
        assert_eq!(
            counts[3..],
            [counts[3]; 3],
            "the 11:00 tick and close advance"
        );
        let ten = hour[hour.len() - 1].time as f64;
        assert_eq!(
            rows[4],
            (true, ten, 0.0),
            "the tick reads the 1h bar closed at 11:00"
        );
        assert_eq!(rows[5], (false, ten, 0.0));
    }

    #[test]
    fn heavy_a_data_entry_on_the_charts_series_reads_the_bar_its_close_appended() {
        let five = regular(&[24, 25], (9, 30), 300);
        let n = five.len();
        let fives = spy(Timeframe::FiveMinute);
        let (mut store, _, _) = scripted(&[("data", 1, &data_script(""))]);
        let (mut engine, _) = engine(&five[..n - 2], &[]);
        let custom = seat(&mut engine, "data", json!({}));
        spy_pass(&mut store, &engine);
        assert_eq!(store.bound[&custom].key.sources[0].series, fives);
        let count = recomputes(&store, custom);
        for i in n - 2..n {
            live_on(&mut store, &mut engine, &fives, tick(&five[i], 90.0), false);
            let before = five[i - 1].time as f64;
            assert_eq!(last_row(&store, custom), (true, before, 0.0), "tick {i}");
            live_on(&mut store, &mut engine, &fives, five[i], true);
            let time = five[i].time as f64;
            assert_eq!(last_row(&store, custom), (false, time, 1.0), "close {i}");
        }
        assert_eq!(recomputes(&store, custom), count, "every event advanced");
        assert_eq!(changes_where_time_moves(&store, custom), n);
    }

    /// The interval words a refusal names offer none `from_word` refuses:
    /// one day is `D`, an hour `1h`, and a bare count no word.
    #[test]
    fn the_interval_words_offer_only_words_the_parser_reads() {
        for refused in ["1D", "1W", "1M", "7", "60m", "1440m"] {
            assert_eq!(Timeframe::from_word(refused), None, "{refused}");
        }
        for offered in ["ND (1-", "NW (1-", "NM (1-", "N or Nm", "(1-1440)"] {
            assert!(!INTERVAL_WORDS.contains(offered), "{INTERVAL_WORDS}");
        }
    }

    #[test]
    fn heavy_a_data_entry_faults_on_a_bad_interval_or_a_frozen_pane_and_projects_with_calc() {
        let five = regular(&[24, 25], (9, 30), 300);
        let (mut store, _, _) = scripted(&[
            ("bad", 1, &data_script(r#".interval("7x")"#)),
            ("data", 1, &data_script(HOURLY)),
        ]);
        store.set_subscriber(crate::data::Subscriber::none());
        let (mut engine, _) = engine(&five, &[]);
        let bad = seat(&mut engine, "bad", json!({}));
        let hourly = seat(&mut engine, "data", json!({"calc": "1h"}));
        spy_pass(&mut store, &engine);
        let hour = regular(&[24, 25], (9, 30), 3600);
        load_hours(&mut store, &engine, &hour);
        let read = store.read(bad).unwrap();
        // A refusal is its message alone, never split at its colons.
        let fault = format!("data h: interval 7x: {INTERVAL_WORDS}");
        assert_eq!(json!(read.fault), json!({ "message": fault }));
        assert!(read.times.is_empty());
        let key = &store.bound[&hourly].key;
        assert_eq!(key.keyed, Keyed::Projected { closes: true });
        let inner = &key.sources[0];
        assert_eq!(inner.series, spy(Timeframe::OneHour));
        assert_eq!(inner.sources[0].keyed, Keyed::Bars);
        assert_eq!(inner.sources[0].series, spy(Timeframe::OneHour));
        // Each 1h bar's inner rows land on the 5m bar its close falls by.
        let rows = &store.instances[inner];
        let read = store.read(hourly).unwrap();
        assert_eq!(read.fault, None);
        let picks = picks(&five, &hour, true);
        for (c, got) in read.columns.iter().enumerate() {
            let want: Vec<f64> = picks
                .iter()
                .map(|k| k.map_or(f64::NAN, |k| rows.cols[c][k]))
                .collect();
            bitwise(got, &want);
        }
        assert!(read.columns[0].last().unwrap().is_finite());

        let (mut store, _, _) = scripted(&[("data", 1, &data_script(HOURLY))]);
        let (mut frozen, _) = self::engine(&five, &[]);
        let id = seat(&mut frozen, "data", json!({}));
        let pane = Pane {
            id: 1,
            series: spy(Timeframe::FiveMinute),
            engine: &frozen,
            live: false,
        };
        store.pass(&[pane], &[], Instant::now());
        assert_eq!(
            store
                .read(id)
                .unwrap()
                .fault
                .as_ref()
                .map(ToString::to_string)
                .as_deref(),
            Some("data needs a live chart")
        );
    }

    /// A `data.bars` interval finer than the one its reader computes on
    /// binds where its bars nest in that one by the calendar (1m in 5m, 5m
    /// in 1h) and faults where not (2m in 5m, 7m in 1h) or on another
    /// symbol's calendar; a finer entry's
    /// `ctx.last` panics naming `ctx.intrabars`. An `interval_input` reads the
    /// interval off the binding's params, its default where they give none.
    #[test]
    fn heavy_a_data_entry_reads_its_interval_off_the_params_and_a_finer_one_binds_where_it_nests() {
        let five = regular(&[24, 25], (9, 30), 300);
        // Inputs name each case's interval and symbol: one compile serves several.
        let (mut store, _, _) = scripted(&[
            (
                "tf",
                1,
                &reach(
                    r#"h: Series = d.bars("h").interval_input("tf").done();"#,
                    "out.set(a, ctx.last(self.h).time);",
                ),
            ),
            (
                "sym",
                1,
                &reach(
                    r#"_sym: String = d.symbol("sym", "SPY");
h: Series = d.bars("h").interval_input("tf").symbol_input("sym").done();"#,
                    "out.set(a, ctx.last(self.h).time);",
                ),
            ),
            (
                "intra",
                1,
                &reach(r#"h: Series = d.bars("h").interval("5m").done();"#, INTRA),
            ),
        ]);
        store.set_subscriber(crate::data::Subscriber::none());
        let (mut engine, _) = engine(&five, &[]);
        let on = |symbol: &str| json!({"tf": "1m", "sym": symbol});
        let vix = seat(&mut engine, "sym", on("index:$VIX"));
        let opt = seat(&mut engine, "sym", on("option:SPY261106C00700000"));
        let last = seat(&mut engine, "tf", json!({"tf": "1m"}));
        let two = seat(&mut engine, "tf", json!({"tf": "2m"}));
        let seven = seat(&mut engine, "tf", json!({"tf": "7m", "calc": "1h"}));
        let coin = seat(&mut engine, "sym", on("crypto:BTC/USD"));
        let hourly = seat(&mut engine, "intra", json!({"calc": "1h"}));
        let unset = seat(&mut engine, "tf", json!({}));
        let daily = seat(&mut engine, "tf", json!({"tf": "D"}));
        let bad = seat(&mut engine, "tf", json!({"tf": "7x"}));
        spy_pass(&mut store, &engine);
        let series = |id: ObjectId| store.bound[&id].key.sources[0].series.clone();
        assert_eq!(series(unset), spy(Timeframe::OneHour));
        assert_eq!(series(daily), spy(Timeframe::Daily));
        assert_eq!(store.read(unset).unwrap().fault, None);
        let fault = store.read(bad).unwrap().fault;
        assert!(
            fault.as_ref().is_some_and(|f| f.to_string().contains("7x")),
            "{fault:?}"
        );
        for (id, fault) in [
            (two, "data h: 2m does not nest in the 5m it computes on"),
            (seven, "data h: 7m does not nest in the 1h it computes on"),
            (
                coin,
                "data h: crypto:BTC/USD trades on another calendar than equity:SPY",
            ),
        ] {
            let read = store.read(id).unwrap();
            assert_eq!(
                read.fault.as_ref().map(ToString::to_string).as_deref(),
                Some(fault)
            );
            assert!(read.times.is_empty());
        }
        // An index and an option trade on equities' calendar: they bind.
        for id in [vix, opt] {
            let fault = store.read(id).unwrap().fault;
            assert!(
                fault.as_ref().is_some_and(|f| f
                    .message
                    .ends_with("is finer than the interval it computes on: read ctx.intrabars(h)")),
                "{fault:?}"
            );
        }
        let fault = store.read(last).unwrap().fault;
        assert!(
            fault.as_ref().is_some_and(|f| f.message.ends_with(
                "ctx.last(h): 1m is finer than the interval it computes on: read ctx.intrabars(h)"
            )),
            "{fault:?}"
        );
        assert_eq!(series(last), spy(Timeframe::OneMinute));
        assert_eq!(store.read(hourly).unwrap().fault, None);
        let inner = &store.bound[&hourly].key.sources[0];
        assert_eq!(inner.sources[0].series, spy(Timeframe::FiveMinute));
    }

    /// Count, first time, last close and volume summed oldest first of each
    /// bar's `ctx.intrabars(h)`.
    const INTRA: &str = "let ib = ctx.intrabars(self.h);
        let mut v = 0.0;
        for x in ib {
            v += x.volume;
        }
        out.set(a, ib.len() as f64);
        out.set(b, ib.first().map_or(NA, |x| x.time));
        out.set(c, ib.last().map_or(NA, |x| x.close));
        out.set(d, v);";

    /// [`INTRA`]'s columns by the test's own selection: per 5m bar, the
    /// bars of `minutes`, then `ticking`, opening inside it.
    fn intra_cols(five: &[OHLCV], minutes: &[OHLCV], ticking: Option<&OHLCV>) -> Vec<Vec<f64>> {
        let mut cols = vec![Vec::new(); 4];
        for o in five {
            let inside: Vec<&OHLCV> = minutes
                .iter()
                .chain(ticking)
                .filter(|m| o.time <= m.time && m.time < o.time + 300)
                .collect();
            cols[0].push(inside.len() as f64);
            cols[1].push(inside.first().map_or(f64::NAN, |m| m.time as f64));
            cols[2].push(inside.last().map_or(f64::NAN, |m| px::to_f64(m.close)));
            cols[3].push(inside.iter().fold(0.0, |v, m| v + px::to_f64(m.volume)));
        }
        cols
    }

    /// 1m bars from 09:30 on the 24th through 10:29 on the 25th: the last is
    /// the 10:25 bar's last intrabar.
    fn minutes() -> Vec<OHLCV> {
        regular(&[24, 25], (9, 30), 60)
            .into_iter()
            .filter(|o| o.time < et(25, 10, 30))
            .collect()
    }

    /// Each 5m bar's `ctx.intrabars` are its own 1m bars, oldest first; the
    /// forming 5m bar holds the 1m bars closed so far and the forming one;
    /// through a tick and a close as a cold computation of the bars then
    /// held has it. A restated 1m bar recomputes the 5m bar holding it.
    #[test]
    fn heavy_intrabars_are_each_bars_own_through_a_tick_a_close_and_a_restatement() {
        let (five, _) = to_a_completing_hour();
        let mut minutes = minutes();
        let (mut store, _, _) = scripted(&[(
            "intra",
            1,
            &reach(r#"h: Series = d.bars("h").interval("1m").done();"#, INTRA),
        )]);
        store.set_subscriber(crate::data::Subscriber::none());
        let (mut engine, _) = engine(&five[..five.len() - 1], &[]);
        let custom = seat(&mut engine, "intra", json!({}));
        let mut stages = 0;
        tick_then_close(
            &mut store,
            &mut engine,
            (&five, (Timeframe::OneMinute, &minutes)),
            |store, five, minutes, ticking| {
                let want = intra_cols(five, minutes, ticking);
                assert!(want[0].iter().all(|&n| n == 5.0), "{:?}", want[0]);
                leads_with(store, custom, &want);
                assert!(!store.read(custom).unwrap().look.repaints);
                stages += 1;
            },
        );
        assert_eq!(stages, 3);

        let was = intra_cols(&five, &minutes, None);
        let series = spy(Timeframe::OneMinute);
        let id = store.held_request(&series).expect("a holder");
        let k = minutes.len() - 7;
        minutes[k].volume *= rust_decimal::Decimal::TEN;
        assert!(store.hear(&DataMessage::HistoricalExtension {
            bars: vec![minutes[k]],
            request_id: id,
            key: series,
        }));
        spy_pass(&mut store, &engine);
        let want = intra_cols(&five, &minutes, None);
        let at = five
            .iter()
            .rposition(|o| o.time <= minutes[k].time)
            .unwrap();
        assert_ne!(want[3][at], was[3][at]);
        leads_with(&store, custom, &want);
    }

    /// A `Keyed::Bars` instance over `bars` on `series`, as the store makes
    /// one.
    fn held_on(series: &SubscriptionKey, bars: &[OHLCV]) -> Instance {
        let (bars, ends) = classified_on(series, bars);
        let mut inst = Instance::new(Recipe::Bars, None).unwrap();
        inst.recompute(&bars, false, &[], &ends, &[], &Value::Null);
        inst
    }

    /// Past the cap, chart bars from the earliest whose intrabars through the
    /// newest fit are served whole, every earlier one empty, never a part;
    /// the chart bar holding the first held intrabar is whole only on an
    /// intraday chart opening on it; a daily bar holds its session date's
    /// alone, past the undated rows outside every session window before and
    /// after them.
    #[test]
    fn intrabars_are_whole_within_the_cap_and_a_daily_bars_are_its_sessions_alone() {
        let minutes = regular(&[24, 25], (9, 30), 60);
        let up = held_on(&spy(Timeframe::OneMinute), &minutes);
        let (five, ends) = classified_on(
            &spy(Timeframe::FiveMinute),
            &regular(&[24, 25], (9, 30), 300),
        );
        let n = five.len();
        let at = |up: &Instance, i: usize, cap: usize| intrabars(up, &five[i], ends[i], cap);
        for (cap, served) in [(12, 2), (15, 3), (INTRABARS, n)] {
            for (i, bar) in five.iter().enumerate() {
                let r = at(&up, i, cap);
                if i + served < n {
                    assert!(r.is_empty(), "cap {cap} bar {i}");
                } else {
                    assert_eq!(r.len(), 5, "cap {cap} bar {i}");
                    assert_eq!(up.times[r.start], bar.time);
                }
            }
        }
        let late = held_on(&spy(Timeframe::OneMinute), &minutes[1..]);
        assert!(at(&late, 0, INTRABARS).is_empty());
        assert_eq!(at(&late, 1, INTRABARS).len(), 5);

        let days: Vec<OHLCV> = [24, 25]
            .map(|day| OHLCV {
                time: jiff::civil::date(2025, 11, day)
                    .to_zoned_datetime(jiff::tz::TimeZone::UTC)
                    .unwrap()
                    .timestamp()
                    .as_second(),
                ..minutes[0]
            })
            .to_vec();
        let (daily, ends) = classified_on(&spy(Timeframe::Daily), &days);
        assert!(intrabars(&up, &daily[0], ends[0], INTRABARS).is_empty());
        let r = intrabars(&up, &daily[1], ends[1], INTRABARS);
        assert_eq!(r.len(), 390);
        assert_eq!(up.times[r.start], et(25, 9, 30));

        let mut minutes = regular(&[24, 25], (0, 0), 60);
        let o = minutes[0];
        for day in [24, 25] {
            minutes.extend((0..60).map(|k| OHLCV {
                time: et(day, 21, 0) + k * 60,
                ..o
            }));
        }
        minutes.sort_by_key(|o| o.time);
        let up = held_on(&spy(Timeframe::OneMinute), &minutes);
        let dates = &up.cols[5];
        assert!(dates.iter().any(|d| d.is_nan()));
        for (i, end) in [(0, ends[0]), (1, ends[1]), (1, i64::MAX)] {
            let want: Vec<usize> = (0..dates.len())
                .filter(|&k| dates[k] == daily[i].date)
                .collect();
            assert!(!want.is_empty());
            let r = intrabars(&up, &daily[i], end, INTRABARS);
            assert_eq!(r, want[0]..want[want.len() - 1] + 1, "day {i} end {end}");
        }
    }

    /// Midnight UTC of 2025-11-`day`s, a daily or weekly bar's time.
    fn midnights(days: &[i8], o: OHLCV) -> Vec<OHLCV> {
        days.iter()
            .map(|&day| OHLCV {
                time: jiff::civil::date(2025, 11, day)
                    .to_zoned_datetime(jiff::tz::TimeZone::UTC)
                    .unwrap()
                    .timestamp()
                    .as_second(),
                ..o
            })
            .collect()
    }

    /// A Globex daily bar's intrabars run from its session's 18:00 ET open
    /// the evening before, across midnight, to its 17:00 close; a weekly
    /// bar's are every session's of its week, the Friday after Thanksgiving's
    /// short one last. The bar holding the first held intrabar is not whole.
    #[test]
    fn a_globex_daily_and_a_weekly_bars_intrabars_are_their_sessions_whole() {
        let globex = |tf| SubscriptionKey::new(crate::it("future:ESZ25"), tf);
        // Every minute of the sessions dated the 24th and 25th.
        let times: Vec<i64> = [23, 24]
            .into_iter()
            .flat_map(|day| {
                let open = et(day, 18, 0);
                (0..23 * 60).map(move |k| open + k * 60)
            })
            .collect();
        let nights: Vec<OHLCV> = ohlcv(times.len())
            .into_iter()
            .zip(&times)
            .map(|(o, &time)| OHLCV { time, ..o })
            .collect();
        let weeks = regular(&[17, 18, 19, 20, 21, 24, 25, 26, 28], (9, 30), 60);
        for (case, on, long, days, minutes, rows, first, last) in [
            (
                "a Globex day",
                globex(Timeframe::OneMinute),
                globex(Timeframe::Daily),
                [24, 25],
                nights,
                23 * 60..2 * 23 * 60,
                et(24, 18, 0),
                et(25, 16, 59),
            ),
            (
                "a week",
                spy(Timeframe::OneMinute),
                spy(Timeframe::Weekly),
                [17, 24],
                weeks,
                5 * 390..5 * 390 + 3 * 390 + 210,
                et(24, 9, 30),
                et(28, 12, 59),
            ),
        ] {
            let up = held_on(&on, &minutes);
            let (bars, ends) = classified_on(&long, &midnights(&days, minutes[0]));
            assert!(
                intrabars(&up, &bars[0], ends[0], INTRABARS).is_empty(),
                "{case}: the first is not whole"
            );
            let r = intrabars(&up, &bars[1], ends[1], INTRABARS);
            assert_eq!(r, rows, "{case}");
            assert_eq!(r.end, minutes.len(), "{case}: through the last held");
            assert_eq!(up.times[r.start], first, "{case}");
            assert_eq!(up.times[r.end - 1], last, "{case}");
        }
    }

    /// On an extended-hours chart a `calc` of a day or longer reads a 1m
    /// `data` entry's regular-hours minutes as its intrabars (390 a day), not a refusal.
    #[test]
    fn heavy_a_daily_calc_on_an_extended_hours_chart_reads_regular_hours_intrabars() {
        let minutes = regular(&[24, 25], (9, 30), 60);
        let (mut store, _, _) = scripted(&[(
            "intra",
            1,
            &reach(r#"h: Series = d.bars("h").interval("1m").done();"#, INTRA),
        )]);
        store.set_subscriber(crate::data::Subscriber::none());
        let five = SubscriptionKey::new(crate::it("equity:SPY"), Timeframe::FiveMinute)
            .session(EquitySession::Extended);
        let (mut engine, _) = engine(&regular(&[24, 25], (9, 30), 300), &[]);
        let custom = seat(&mut engine, "intra", json!({"calc": "D"}));
        pass_on(&mut store, &five, &[(1, &engine)], Instant::now());
        assert_eq!(store.read(custom).unwrap().fault, None);
        let inner = store.bound[&custom].key.sources[0].clone();
        let series = spy(Timeframe::OneMinute);
        assert_eq!(inner.sources[0].series, series);
        for (series, bars) in [
            (spy(Timeframe::Daily), midnights(&[24, 25], minutes[0])),
            (series, minutes),
        ] {
            let id = store.held_request(&series).expect("a holder");
            assert!(store.hear(&loaded_on(&series, id, &bars)));
        }
        pass_on(&mut store, &five, &[(1, &engine)], Instant::now());
        assert_eq!(store.read(custom).unwrap().fault, None);
        assert_eq!(store.instances[&inner].cols[0], [0.0, 390.0]);
    }

    /// SPY's rows around 24–25 November 2025: a dividend ex the 24th and a
    /// split ex the 25th, each knowable when its ex date ends (Alpaca's);
    /// reports after the close on the 21st and the 24th (knowable when
    /// their day ends) and before the open on the 25th (at 09:30).
    fn spy_rows() -> Rows {
        let _vendors = crate::wire::fixture::composed();
        Rows {
            actions: json!([
                {"type": "cash_dividend", "ex_date": "2025-11-24", "rate": 1.5},
                {"type": "split", "kind": "forward", "ex_date": "2025-11-25", "old_rate": 1, "new_rate": 2},
            ]),
            earnings: json!([
                {"date": "2025-11-21", "timing": "pm", "eps_estimate": "1.00", "eps_actual": "1.20"},
                {"date": "2025-11-24", "timing": "pm", "eps_estimate": "2.00", "eps_actual": "1.50"},
                {"date": "2025-11-25", "timing": "am", "eps_estimate": "3.00", "eps_actual": "3.30"},
            ]),
        }
    }

    /// A dividend's and a split's `ctx.event` is the newest dated by a bar's
    /// close, from the first bar of its ex date; an earnings report's the
    /// newest out by it, though fetched at noon on the 24th, before that
    /// day's after-close report; `ctx.event_changed` where it moves;
    /// through a tick and a close as a cold computation of the bars then
    /// held has it.
    #[test]
    fn heavy_data_events_serve_actions_from_their_ex_date_and_a_report_once_out() {
        let (five, hour) = to_a_completing_hour();
        let data = r#"h: Series = d.bars("h").interval("1h").done();
dv: Events = d.events("dv", Event::Dividends);
amount: EventNumber = d.event_number(dv, "amount");
sp: Events = d.events("sp", Event::Splits);
ratio: EventNumber = d.event_number(sp, "ratio_to");
er: Events = d.events("er", Event::Earnings);
surprise: EventNumber = d.event_number(er, "eps_surprise");"#;
        let body = "out.set(a, ctx.event_date(self.dv));
        out.set(b, ctx.event(self.amount));
        out.set(c, ctx.event(self.ratio));
        out.set(d, ctx.event_date(self.er));
        out.set(e, ctx.event(self.surprise));
        out.set(f, u8::from(ctx.event_changed(self.er)));";
        let (mut store, _, _) = scripted(&[("ev", 1, &reach(data, body))]);
        store.set_subscriber(crate::data::Subscriber::none());
        store.set_read_actions(Arc::new(|symbol, from, read| match read {
            EventRead::Earnings => Ok(fetched_at(&spy_rows(), symbol, et(24, 12, 0))),
            EventRead::Actions => read_actions(
                symbol,
                from,
                read,
                &spy_rows(),
                chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now()).timestamp(),
            ),
        }));
        let (mut engine, _) = engine(&five[..five.len() - 1], &[]);
        let custom = seat(&mut engine, "ev", json!({}));
        spy_pass(&mut store, &engine);
        let waits = store.read(custom).unwrap().fault;
        assert!(
            waits.as_ref().is_some_and(|f| waiting(&f.message)),
            "{waits:?}"
        );
        until(
            &mut store,
            &spy(Timeframe::FiveMinute),
            &engine,
            Instant::now(),
            "the events never arrived",
            |s| s.read(custom).unwrap().fault.is_none(),
        );
        assert!(matches!(
            store.bound[&custom].key.keyed,
            Keyed::Script {
                events: Some(_),
                ..
            }
        ));
        // (date, when out, field) per kind.
        let dividends = [(20_251_124.0, i64::MIN, 1.5)];
        let splits = [(20_251_125.0, i64::MIN, 2.0)];
        let earnings = [
            (20_251_121.0, et(24, 12, 0), 0.2),
            (20_251_124.0, et(25, 0, 0), -0.5),
            (20_251_125.0, et(25, 9, 30), 0.3),
        ];
        let data = (Timeframe::OneHour, hour.as_slice());
        tick_then_close(
            &mut store,
            &mut engine,
            (&five, data),
            |store, five, _, _| {
                let newest = |rows: &[(f64, i64, f64)], o: &OHLCV| {
                    let end = closes_at(o.time, 300);
                    let day = last_date(end).unwrap();
                    rows.iter()
                        .rev()
                        .find(|(date, out, _)| *date <= day && *out <= end)
                        .copied()
                };
                let col =
                    |rows: &[(f64, i64, f64)], pick: fn((f64, i64, f64)) -> f64| -> Vec<f64> {
                        five.iter()
                            .map(|o| newest(rows, o).map_or(f64::NAN, pick))
                            .collect()
                    };
                let (date, field) = (|r: (f64, i64, f64)| r.0, |r: (f64, i64, f64)| r.2);
                let d = col(&earnings, date);
                let changed: Vec<f64> = (0..five.len())
                    .map(|i| {
                        let moved =
                            d[i].is_finite() && (i == 0 || d[i - 1].to_bits() != d[i].to_bits());
                        f64::from(u8::from(moved))
                    })
                    .collect();
                let on_24 = five.iter().filter(|o| o.time < et(25, 0, 0)).count();
                assert!(
                    d[..on_24].iter().all(|x| x.is_nan() || *x == 20_251_121.0)
                        && d[..on_24].contains(&20_251_121.0),
                    "{d:?}"
                );
                assert_eq!(d.last(), Some(&20_251_125.0));
                assert_eq!(col(&dividends, date)[0], 20_251_124.0);
                assert_eq!(col(&splits, field)[on_24], 2.0);
                leads_with(
                    store,
                    custom,
                    &[
                        col(&dividends, date),
                        col(&dividends, field),
                        col(&splits, field),
                        d,
                        col(&earnings, field),
                        changed,
                    ],
                );
            },
        );
    }

    /// On daily bars a dividend and a split land on their ex-date bars and an
    /// after-close report on the session after it, where the Earnings anchor
    /// marks the report date's own bar.
    #[test]
    fn heavy_data_events_land_dividends_and_splits_on_their_ex_date_bars() {
        let (series, bars) = daily(12);
        let data = r#"dv: Events = d.events("dv", Event::Dividends);
sp: Events = d.events("sp", Event::Splits);
er: Events = d.events("er", Event::Earnings);"#;
        let body = "out.set(a, ctx.event_date(self.dv));
        out.set(b, u8::from(ctx.event_changed(self.dv)));
        out.set(c, ctx.event_date(self.sp));
        out.set(d, u8::from(ctx.event_changed(self.sp)));
        out.set(e, ctx.event_date(self.er));
        out.set(f, u8::from(ctx.event_changed(self.er)));";
        let (mut store, _, _) = scripted(&[("ev", 1, &reach(data, body))]);
        store.set_read_actions(Arc::new(|symbol, from, read| {
            read_actions(
                symbol,
                from,
                read,
                &actioned(),
                chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now()).timestamp(),
            )
        }));
        let (mut engine, _) = engine(&bars, &[]);
        let custom = seat(&mut engine, "ev", json!({}));
        until(
            &mut store,
            &series,
            &engine,
            Instant::now(),
            "the events never arrived",
            |s| s.read(custom).unwrap().fault.is_none(),
        );
        // From bar `at` (2024-01-02 is bar 0) on, `date`; `changed` on `at`.
        let from = |marks: &[(usize, f64)]| -> [Vec<f64>; 2] {
            let date = (0..bars.len())
                .map(|i| {
                    marks
                        .iter()
                        .rev()
                        .find(|(at, _)| *at <= i)
                        .map_or(f64::NAN, |m| m.1)
                })
                .collect();
            let changed = (0..bars.len())
                .map(|i| f64::from(u8::from(marks.iter().any(|(at, _)| *at == i))))
                .collect();
            [date, changed]
        };
        let [dv, dv_changed] = from(&[(7, 20_240_109.0)]);
        let [sp, sp_changed] = from(&[(9, 20_240_111.0)]);
        let [er, er_changed] = from(&[(2, 20_240_104.0), (9, 20_240_110.0)]);
        leads_with(
            &store,
            custom,
            &[dv, dv_changed, sp, sp_changed, er, er_changed],
        );
    }

    /// A custom declaring its input `tf`, then `data`, then its plots `a` to
    /// `f`, whose `next` runs `body` with each plot bound by its name. Each
    /// line of `data` is a field, `<name>: <Type> = <its declaration on d>;`.
    fn reach(data: &str, body: &str) -> String {
        let (mut fields, mut lets, mut names) = (String::new(), String::new(), String::new());
        for line in data.lines() {
            let (field, declared) = line.split_once(" = ").expect("`<name>: <Type> = <expr>;`");
            let name = field.split_once(':').expect("`<name>: <Type>`").0;
            fields.push_str(&format!("    {field},\n"));
            lets.push_str(&format!("        let {name} = {declared}\n"));
            names.push_str(&format!("{name}, "));
        }
        format!(
            r#"use taji::*;

#[derive(Clone)]
pub struct Reach {{
    plots: [Plot; 6],
{fields}}}

impl Indicator for Reach {{
    const NAME: &'static str = "Reach";
    const PANE: Pane = Pane::Own;
    fn new(d: &mut Declare) -> Self {{
        let _ = d.interval("tf", "1h");
{lets}        let plots = ["a", "b", "c", "d", "e", "f"].map(|p| d.plot(p, Kind::Line));
        Reach {{ {names}plots }}
    }}
    fn next(&mut self, _: &Bar, ctx: &Ctx, out: &mut Out<'_>) {{
        let [a, b, c, d, e, f] = self.plots;
        {body}
    }}
}}

taji::export!(Reach);
"#
        )
    }

    /// [`reach`]'s `p`, `toy-p5.levels` at its default words, and its `value`.
    const TOY_VALUE: &str = r#"p: Product = d.product("p", "toy-p5.levels").done();
value: NumberColumn = d.number(p, "value");"#;

    /// [`TOY_VALUE`] and the rest of `toy-p5.levels`' served number, list and bool columns.
    const LEVELS: &str = r#"p: Product = d.product("p", "toy-p5.levels").done();
value: NumberColumn = d.number(p, "value");
strike: NumberColumn = d.number(p, "strike");
levels: ListColumn = d.list(p, "levels");
up: BoolColumn = d.boolean(p, "up");"#;

    /// `toy-p5.levels`, registered once: a plugin product taking `dte` (an
    /// int, 0 to 365, 30 by default), its rows a time, a float, a decimal, a
    /// decimal list, a string and a bool.
    fn toy_levels() -> DataProduct {
        static TOY: std::sync::OnceLock<DataProduct> = std::sync::OnceLock::new();
        *TOY.get_or_init(|| {
            use taji_brokerage::read::DEC;
            let list = DataType::List(Arc::new(Field::new("item", DEC, false)));
            let schema = Arc::new(Schema::new(vec![
                Field::new("ts_utc", DataType::Int64, false),
                Field::new("value", DataType::Float64, false),
                Field::new("strike", DEC, false),
                Field::new("levels", list, false),
                Field::new("name", DataType::Utf8, true),
                Field::new("up", DataType::Boolean, true),
            ]));
            crate::plugin::declare_product_words(
                "toy-p5.levels",
                vec![taji_plugin::Word {
                    name: "dte".into(),
                    r#type: taji_plugin::WordType::Int,
                    default: json!(30),
                    min: Some(0.into()),
                    max: Some(365.into()),
                    values: None,
                    doc: None,
                }],
            );
            DataProduct::register(
                "toy-p5.levels",
                "Toy levels.",
                &[("dte".into(), "30".into())],
                schema,
            )
            .expect("registers")
        })
    }

    /// A store reading `rows` as `product` under `words`, once the custom
    /// `name`, over `data` and `body` ([`reach`]), is seated on `daily(8)` and
    /// has computed once with none: the rows `ends` builds off that custom's
    /// bar closes. The custom's id once the rows arrive, and its store.
    fn product_read(
        product: DataProduct,
        words: &'static [(&str, &str)],
        name: &str,
        data: &str,
        body: &str,
        rows: impl Fn(&[i64]) -> RecordBatch,
    ) -> (Store, ObjectId) {
        let (series, bars) = daily(8);
        let (mut store, _, _) = scripted(&[(name, 1, &reach(data, body))]);
        let (mut engine, _) = engine(&bars, &[]);
        let custom = seat(&mut engine, name, json!({}));
        let now = Instant::now();
        pass_on(&mut store, &series, &[(1, &engine)], now);
        let ends = store.classified(&series, &bars).1;
        let rows = rows(&ends);
        store.set_read_products(Arc::new(move |_, p, asked, _| {
            assert_eq!(p, product);
            assert_eq!(asked.len(), words.len());
            for (w, v) in words {
                assert_eq!(asked[*w].as_str(), *v);
            }
            Ok(ProductAnswer {
                batches: vec![rows.clone()],
                ..Default::default()
            })
        }));
        until(
            &mut store,
            &series,
            &engine,
            now,
            "the rows never arrived",
            |s| {
                (s.instances.values())
                    .any(|i| matches!(&i.recipe, Recipe::Product(r) if !r.knowable.is_empty()))
            },
        );
        (store, custom)
    }

    /// A row is the newest (`ctx.number`) from the bar whose close reaches
    /// its knowable instant, `ctx.product_changed` there alone, in that bar's
    /// `ctx.rows`; a decimal list is a list, a decimal a number, a bool a
    /// bool, and the string column absent.
    #[test]
    fn heavy_data_product_serves_a_row_from_the_bar_whose_close_reaches_it() {
        let body = "out.set(a, ctx.number(self.value));
        out.set(b, u8::from(ctx.product_changed(self.p)));
        out.set(c, ctx.rows(self.p) as f64);
        out.set(d, if ctx.none(self.levels) { -1.0 } else { ctx.list(self.levels)[1] });
        out.set(e, ctx.number(self.strike));
        out.set(f, if ctx.none(self.up) { -1.0 } else { f64::from(u8::from(ctx.boolean(self.up))) });";
        let (store, custom) = product_read(
            toy_levels(),
            &[("dte", "30")],
            "levels",
            LEVELS,
            body,
            |ends| {
                let row = |at: i64, value: f64, up: bool| json!({ "ts_utc": at, "value": value, "strike": "500.5", "levels": ["1.5", value.to_string()], "name": "x", "up": up });
                let rows = json!([
                    row(ends[2], 10.0, true),
                    row(ends[2] + 1, 11.0, false),
                    row(ends[2] + 2, 12.0, false)
                ]);
                toy_levels().batch(&rows).expect("a batch")
            },
        );
        let nan = f64::NAN;
        assert!(store.read(custom).unwrap().columns.len() >= 6);
        leads_with(
            &store,
            custom,
            &[
                vec![nan, nan, 10.0, 12.0, 12.0, 12.0, 12.0, 12.0],
                vec![0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0],
                vec![0.0, 0.0, 1.0, 2.0, 0.0, 0.0, 0.0, 0.0],
                vec![-1.0, -1.0, 10.0, 12.0, 12.0, 12.0, 12.0, 12.0],
                vec![nan, nan, 500.5, 500.5, 500.5, 500.5, 500.5, 500.5],
                vec![-1.0, -1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            ],
        );
        let served = product_columns(
            version("levels", 1, &reach(LEVELS, ""))
                .manifest
                .as_ref()
                .unwrap(),
        )
        .unwrap();
        let names: Vec<&str> = (served["p"].as_array().unwrap().iter())
            .map(|c| c[0].as_str().unwrap())
            .collect();
        assert!(
            names.contains(&"value") && !names.contains(&"name"),
            "{served}"
        );
    }

    /// `option_flow` rows net to call minus put premium bought: a call bought
    /// adds, a put bought subtracts, a call sold subtracts, a put sold adds,
    /// and a null side or premium, served NaN, adds nothing.
    #[test]
    fn heavy_data_product_option_flow_nets_call_minus_put_premium_bought() {
        let body = "let mut n = 0.0;
        for i in 0..ctx.rows(self.flow) {
            let (side, premium) = (ctx.number_at(self.side, i), ctx.number_at(self.premium, i));
            if !na(side) && !na(premium) {
                n += side * premium * if ctx.boolean_at(self.call, i) { 1.0 } else { -1.0 };
            }
        }
        out.set(a, n);
        out.set(b, ctx.rows(self.flow) as f64);";
        let (store, custom) = product_read(
            DataProduct::OptionFlow,
            &[],
            "flow",
            r#"flow: Product = d.product("flow", "option_flow").done();
side: NumberColumn = d.number(flow, "side");
premium: NumberColumn = d.number(flow, "premium");
call: BoolColumn = d.boolean(flow, "call");"#,
            body,
            |ends| {
                let row = |at: i64, call: bool, side: Option<i64>, premium: Option<i64>| {
                    taji_brokerage::reference::option_flow::Row {
                        symbol: "SPY".into(),
                        contract: "option:SPY261218C00600000".into(),
                        ts_event: at * 1_000_000_000,
                        ts_init: at * 1_000_000_000,
                        ts_utc: at,
                        call: Some(call),
                        side,
                        premium: premium.map(rust_decimal::Decimal::from),
                        ..Default::default()
                    }
                };
                taji_brokerage::reference::option_flow::to_batch(&[
                    row(ends[1], true, Some(1), Some(100)),
                    row(ends[1], false, Some(1), Some(40)),
                    row(ends[2], true, Some(-1), Some(25)),
                    row(ends[2], false, Some(-1), Some(10)),
                    row(ends[2], true, None, Some(999)),
                    row(ends[3], true, Some(1), None),
                ])
                .expect("a batch")
            },
        );
        let read = store.read(custom).unwrap();
        assert_eq!(read.fault, None);
        let col = |c: usize| read.columns[c][..5].to_vec();
        assert_eq!(col(0), vec![0.0, 60.0, -15.0, 0.0, 0.0]);
        assert_eq!(col(1), vec![0.0, 2.0, 3.0, 1.0, 0.0]);
    }

    /// `ctx.rows` reaches a bar's newest 4,096 rows, oldest first.
    #[test]
    fn heavy_data_product_rows_cap_at_the_newest_4096() {
        let body = "let n = ctx.rows(self.p);
        out.set(a, n as f64);
        out.set(b, if n > 0 { ctx.number_at(self.value, 0) } else { NA });
        out.set(c, if n > 0 { ctx.number_at(self.value, n - 1) } else { NA });
        out.set(d, ctx.number(self.value));";
        let (store, custom) = product_read(
            toy_levels(),
            &[("dte", "30")],
            "many",
            r#"p: Product = d.product("p", "toy-p5.levels").word("dte", 30).done();
value: NumberColumn = d.number(p, "value");"#,
            body,
            |ends| {
                let rows = (0..5_000)
                    .map(|i| json!({ "ts_utc": ends[2] - 5_000 + i, "value": i, "strike": "1", "levels": [] }))
                    .collect();
                toy_levels().batch(&rows).expect("a batch")
            },
        );
        let read = store.read(custom).unwrap();
        assert_eq!(read.fault, None);
        let at = |c: usize| read.columns[c][2];
        assert_eq!(
            (at(0), at(1), at(2), at(3)),
            (4_096.0, 904.0, 4_999.0, 4_999.0)
        );
        assert_eq!((read.columns[0][1], read.columns[0][3]), (0.0, 0.0));
    }

    /// A store whose pages are `rows`' at or past each `from`, cut as the hub
    /// cuts one (`taji_trading`'s `page`): over [`MAX_LIMIT`] rows, the whole
    /// seconds before the row at the limit, else the first second whole, and the
    /// second after the last. Every `from` asked is noted.
    ///
    /// [`MAX_LIMIT`]: taji_trading::hub::MAX_LIMIT
    fn pages(
        product: DataProduct,
        rows: Arc<std::sync::Mutex<Vec<Value>>>,
        asked: Arc<std::sync::Mutex<Vec<i64>>>,
    ) -> impl FnMut(i64) -> Result<(Vec<RecordBatch>, Option<i64>), String> {
        move |from| {
            asked.lock().unwrap().push(from);
            let second = |row: &Value| row["ts_utc"].as_i64().unwrap();
            let mut page = since(&rows.lock().unwrap(), from);
            let mut next = None;
            if page.len() > taji_trading::hub::MAX_LIMIT {
                let edge = second(&page[taji_trading::hub::MAX_LIMIT - 1]);
                let edge = edge.max(second(&page[0]) + 1);
                let whole = page.iter().take_while(|row| second(row) < edge).count();
                next = (whole < page.len()).then(|| second(&page[whole - 1]) + 1);
                page.truncate(whole);
            }
            Ok((vec![product.batch(&Value::Array(page))?], next))
        }
    }

    /// `rows` at or past UTC second `from`.
    fn since(rows: &[Value], from: i64) -> Vec<Value> {
        (rows.iter())
            .filter(|row| row["ts_utc"].as_i64() >= Some(from))
            .cloned()
            .collect()
    }

    /// Streams `store`'s products by hand: each call sends one row on the stream held.
    fn ticked(store: &mut Store) -> impl Fn() + use<> {
        use taji_trading::hub::{Feed, TickEvent};
        let ticks = Arc::new(std::sync::Mutex::new(None));
        let tx = ticks.clone();
        store.set_watch_products(Arc::new(move |item, p, _| {
            let (ticks, feed) = Feed::fed(p, item, EquitySession::H24, taji_databento::provider());
            *tx.lock().unwrap() = Some(ticks);
            Ok(feed)
        }));
        move || {
            let batch = toy_levels().batch(&json!([])).unwrap();
            let ticks = ticks.lock().unwrap();
            let held = ticks.as_ref().expect("a stream held");
            held.send(TickEvent::Batch(batch)).unwrap();
        }
    }

    /// A read past one page reads on from the second each cut page names until
    /// one is whole, though a page cut on a whole second is under the limit; a
    /// second wider than a page is one page. Over 2,000,000 rows it refuses for
    /// good, and a cut page naming no later second is refused for now.
    #[test]
    fn a_product_read_pages_from_each_newest_second() {
        let product = toy_levels();
        let row = |ts: i64, value: i64| json!({ "ts_utc": ts, "value": value, "strike": "1", "levels": [] });
        let crowded = |i: i64| if i < 10_001 { 1_000 } else { 1_001 + i / 9_000 };
        type Second<'a> = &'a dyn Fn(i64) -> i64;
        for (what, second, froms) in [
            (
                "three a second",
                &(|i: i64| 1_000 + i / 3) as Second,
                &[1_000, 4_333, 7_666][..],
            ),
            ("a crowded second", &crowded, &[1_000, 1_001, 1_003]),
        ] {
            let rows: Vec<Value> = (0..25_000).map(|i| row(second(i), i)).collect();
            let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
            let read = paged(
                "toy-p5.levels",
                1_000,
                pages(product, Arc::new(rows.into()), asked.clone()),
            )
            .expect(what);
            let values: Vec<f64> = (read.iter())
                .flat_map(|b| {
                    let col = b.column_by_name("value").unwrap();
                    let col = arrow::compute::cast(col, &DataType::Float64).unwrap();
                    arrow::array::AsArray::as_primitive::<arrow::datatypes::Float64Type>(&col)
                        .values()
                        .to_vec()
                })
                .collect();
            let every = (0..25_000).map(f64::from).collect::<Vec<_>>();
            assert_eq!(values.len(), every.len(), "{what}");
            assert_eq!(values, every, "{what}");
            assert_eq!(*asked.lock().unwrap(), froms, "{what}");
        }

        assert_eq!(
            paged("toy-p5.levels", 0, endless).err(),
            Some(Refused {
                why: "`toy-p5.levels` has over 2,000,000 rows on this chart: load fewer bars"
                    .into(),
                for_good: true,
            })
        );
        assert_eq!(
            paged("toy-p5.levels", 0, |from| Ok((Vec::new(), Some(from)))).err(),
            Some(
                "`toy-p5.levels` answered a part of its rows and not where the rest start"
                    .to_string()
                    .into()
            )
        );
    }

    /// A page of 10,000 rows, a second each, after which more always follow.
    #[allow(clippy::unnecessary_wraps)]
    fn endless(from: i64) -> Result<(Vec<RecordBatch>, Option<i64>), String> {
        let ts = arrow::array::Int64Array::from_iter_values(from..from + 10_000);
        let schema = Schema::new(vec![Field::new("ts_utc", DataType::Int64, false)]);
        let batch = RecordBatch::try_new(Arc::new(schema), vec![Arc::new(ts)]).unwrap();
        Ok((vec![batch], Some(from + 10_000)))
    }

    /// A product's read off the hub, which cuts a page on a whole second under
    /// the limit, is every row, not its oldest page.
    #[test]
    fn a_product_read_past_a_page_is_every_row_off_the_hub() {
        use taji_plugin::vendor::{Facts, Plan, Seated, Source, Span, Unit, VendorError};
        struct Long(&'static Facts, Value);
        #[taji_plugin::async_trait]
        impl Source for Long {
            fn facts(&self) -> &'static Facts {
                self.0
            }
            fn seat(&self, _: &taji_plugin::Cx) -> Option<Seated> {
                Some(Seated {
                    history: None,
                    live: None,
                    kept: true,
                })
            }
            async fn probe(&self, _: &taji_plugin::Cx) -> Option<Plan> {
                None
            }
            async fn read(&self, _: &taji_plugin::Cx, _: &Unit) -> Result<Value, VendorError> {
                Ok(self.1.clone())
            }
        }
        let columns = ["ts_utc", "knowable_utc", "value"];
        let columns = columns.map(|c| Field::new(c, DataType::Int64, false));
        let schema = Arc::new(Schema::new(columns.to_vec()));
        let product = DataProduct::register("toy-long.sums", "Toy sums.", &[], schema);
        let product = product.expect("registers");
        let index = taji_brokerage::InstrumentClass::Index;
        let facts = Box::leak(Box::new(Facts {
            id: "toy-long",
            reads: Box::leak(Box::new([(index, product, Span::History)])),
            permits: 2,
            ..Facts::NONE
        }));
        let now = taji_types::clock::now().as_second();
        let from = now - 20_000;
        let rows: Vec<Value> = (0..25_000)
            .map(|i| (from + i / 3, i))
            .map(|(at, i)| json!({ "ts_utc": at, "knowable_utc": at, "value": i }))
            .collect();
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let hub = taji_trading::hub::Hub::sourced(
            Vec::new(),
            vec![Arc::new(Long(facts, json!({ "rows": rows })))],
            runtime.handle().clone(),
            taji_trading::hub::store::Store::temp(),
        );
        let provider = taji_brokerage::ProviderId::from_wire("toy-long").expect("registered");
        taji_trading::hub::fake::reseat(&hub, provider);
        let answer = read_product(
            &"index:$TOY".parse().expect("an item"),
            product,
            &Default::default(),
            from,
            &*hub,
            taji_brokerage::read::Lane::Interactive,
            now,
        )
        .expect("rows");
        let columns = [("value".to_string(), Served::Number)];
        let rows = ProductRows::answered(answer, &columns).expect("its columns");
        assert_eq!(rows.data.len(), 25_000);
        assert_eq!(rows.data.last(), Some(&24_999.0));
    }

    /// A row on the product's stream reads again from the newest held
    /// second, so a row inside the last bar recomputes it with no bar
    /// opening; a read that changed no row moves no generation.
    #[test]
    fn heavy_a_row_on_the_products_stream_reads_from_the_newest_second() {
        let product = toy_levels();
        let body = "out.set(a, ctx.number(self.value));";
        let (mut store, _, _) = scripted(&[("tail", 1, &reach(TOY_VALUE, body))]);
        let (series, bars) = daily(8);
        let (mut engine, _) = engine(&bars, &[]);
        let custom = seat(&mut engine, "tail", json!({}));
        let row = |ts: i64, value: f64| json!({ "ts_utc": ts, "value": value, "strike": "1", "levels": [] });
        let rows = Arc::new(std::sync::Mutex::new(vec![row(bars[2].time + 1, 5.0)]));
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        let page = std::sync::Mutex::new(pages(product, rows.clone(), asked.clone()));
        store.set_read_products(Arc::new(move |_, _, _, from| {
            paged("toy-p5.levels", from, &mut *page.lock().unwrap()).map(|batches| ProductAnswer {
                batches,
                ..Default::default()
            })
        }));
        let tick = ticked(&mut store);
        let now = Instant::now();
        let last = |s: &Store| s.read(custom).and_then(|r| r.columns[0].last().copied());
        until(
            &mut store,
            &series,
            &engine,
            now,
            "the rows never arrived",
            |s| last(s) == Some(5.0),
        );
        let key = store.bound[&custom].key.sources.last().cloned().unwrap();

        rows.lock().unwrap().push(row(bars[7].time + 1, 7.0));
        tick();
        until(
            &mut store,
            &series,
            &engine,
            now,
            "the new row never arrived",
            |s| last(s) == Some(7.0),
        );
        assert_eq!(asked.lock().unwrap()[1..], [bars[2].time + 1]);

        let generation = store.instances[&key].generation;
        tick();
        until(
            &mut store,
            &series,
            &engine,
            now,
            "the read never answered",
            |s| asked.lock().unwrap().len() == 3 && s.products[&key].on.out.is_none(),
        );
        assert_eq!(asked.lock().unwrap()[2], bars[7].time + 1);
        assert_eq!(store.instances[&key].generation, generation);
    }

    /// Rows with no `ts_utc` are answered whole by each read on, so a sum over them stands however
    /// often they are read again; one asked before older bars loaded takes none of the rows since read back.
    #[test]
    fn heavy_rows_of_no_second_are_replaced_whole_by_each_read_on() {
        crate::plugin::declare_product_words("toy-undated.prints", Vec::new());
        let product = DataProduct::register(
            "toy-undated.prints",
            "Toy prints.",
            &[],
            Arc::new(Schema::new(vec![
                Field::new("ts_init", DataType::Int64, false),
                Field::new("value", DataType::Float64, false),
            ])),
        )
        .expect("registers");
        let data = TOY_VALUE.replace("toy-p5.levels", product.wire());
        let body = "let mut sum = 0.0; for i in 0..ctx.rows(self.p) { sum += ctx.number_at(self.value, i); } out.set(a, sum);";
        let (mut store, _, _) = scripted(&[("undated", 1, &reach(&data, body))]);
        let (series, bars) = daily(8);
        let rows: Vec<(i64, f64)> = (bars.iter().zip(1..))
            .map(|(o, v)| (o.time + 1, f64::from(v)))
            .collect();
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        let gate = Arc::new(std::sync::Mutex::new(()));
        let (log, shut, late) = (asked.clone(), gate.clone(), bars[4].time);
        store.set_read_products(Arc::new(move |_, _, _, from| {
            log.lock().unwrap().push(from);
            if from == late {
                drop(shut.lock().unwrap());
            }
            let since: Vec<Value> = (rows.iter().filter(|(at, _)| *at >= from))
                .map(|(at, v)| json!({ "ts_init": at * 1_000_000_000, "value": v }))
                .collect();
            let since = Value::Array(since);
            Ok(ProductAnswer {
                batches: vec![product.batch(&since).expect("a batch")],
                ..Default::default()
            })
        }));
        let tick = ticked(&mut store);
        let (mut engine, _) = engine(&bars[4..], &[]);
        let custom = seat(&mut engine, "undated", json!({}));
        let sums = |s: &Store| s.read(custom).expect("listed").columns[0].to_vec();
        let answered = |s: &Store, reads: usize| {
            asked.lock().unwrap().len() >= reads
                && (s.products.values()).all(|r| r.on.out.is_none() && r.back.out.is_none())
        };
        let now = Instant::now();
        until(&mut store, &series, &engine, now, "never read", |s| {
            sums(s) == [5.0, 6.0, 7.0, 8.0]
        });
        for reads in [2, 3] {
            tick();
            until(&mut store, &series, &engine, now, "never read on", |s| {
                answered(s, reads)
            });
            assert_eq!(sums(&store), [5.0, 6.0, 7.0, 8.0], "read {reads}");
        }

        let held = gate.lock().unwrap();
        tick();
        until(&mut store, &series, &engine, now, "never asked on", |_| {
            asked.lock().unwrap().len() == 4
        });
        engine.set_data(bars.clone());
        store.event(&series, &Event::Reload, &bars, false);
        let whole = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
        until(&mut store, &series, &engine, now, "never read back", |s| {
            sums(s) == whole
        });
        drop(held);
        until(&mut store, &series, &engine, now, "never settled", |s| {
            answered(s, 6)
        });
        assert_eq!(sums(&store), whole);
        assert_eq!(asked.lock().unwrap()[4..], [bars[0].time; 2]);
    }

    /// A script reading a product computes nothing while the product's first read is out: a
    /// count of its rows is no row, not 0 on every bar, until that read answers.
    #[test]
    fn heavy_a_script_computes_nothing_until_its_products_first_read_answers() {
        let product = toy_levels();
        let body = "out.set(a, ctx.rows(self.p) as f64);";
        let (mut store, _, _) = scripted(&[("count", 1, &reach(TOY_VALUE, body))]);
        let (series, bars) = daily(8);
        let (mut engine, _) = engine(&bars, &[]);
        let custom = seat(&mut engine, "count", json!({}));
        let (answer, held) = std::sync::mpsc::channel::<()>();
        let held = std::sync::Mutex::new(held);
        let at = bars[2].time + 1;
        store.set_read_products(Arc::new(move |_, _, _, _| {
            held.lock().unwrap().recv().map_err(|e| e.to_string())?;
            let rows = json!([{ "ts_utc": at, "value": 5.0, "strike": "1", "levels": [] }]);
            Ok(ProductAnswer {
                batches: vec![product.batch(&rows).expect("a batch")],
                ..Default::default()
            })
        }));
        let now = Instant::now();
        until(&mut store, &series, &engine, now, "never asked", |s| {
            s.products.values().any(|r| r.back.out.is_some())
        });
        for _ in 0..3 {
            pass_on(&mut store, &series, &[(1, &engine)], now);
        }
        let counts = |s: &Store| s.read(custom).map(|r| r.columns[0].to_vec());
        assert_eq!(counts(&store), Some(Vec::new()), "computed before its read");
        let said = |s: &Store| s.read(custom).and_then(|r| Some(r.fault?.message));
        let why = said(&store).expect("says what it waits on");
        assert_eq!(why, "reading toy-p5.levels back to 2024-01-01 19:00 ET");
        assert!(waiting(&why), "an alert on it waits");
        let threw = Fault {
            kind: Some("threw"),
            ..Fault::from("reading past the end".to_string())
        };
        assert!(!waiting(&unsourced("boom", &threw)), "a throw is no wait");
        answer.send(()).unwrap();
        until(&mut store, &series, &engine, now, "never computed", |s| {
            counts(s).is_some_and(|c| c.len() == 8 && c.iter().sum::<f64>() == 1.0)
        });
        assert_eq!(said(&store), None, "it draws");
    }

    /// Bars loaded behind a product's first read have no value until the read of their rows
    /// answers, never a sum over rows not read. While it is out newer rows still arrive and the
    /// bars read still move; refused, it is asked again a wait after the refusal, however long it
    /// took to refuse, and once it answers every bar is the sum over its rows.
    #[test]
    fn heavy_bars_older_than_a_products_read_have_no_value_until_their_rows_are_read() {
        let product = toy_levels();
        let body = "let mut sum = 0.0; for i in 0..ctx.rows(self.p) { sum += ctx.number_at(self.value, i); } out.set(a, sum);";
        let (mut store, _, _) = scripted(&[("sums", 1, &reach(TOY_VALUE, body))]);
        let (series, bars) = daily(8);
        let row = |ts: i64, value: f64| json!({ "ts_utc": ts, "value": value, "strike": "1", "levels": [] });
        let rows: Vec<Value> = (bars.iter().zip(1..))
            .map(|(o, v)| row(o.time + 1, f64::from(v)))
            .collect();
        let rows = Arc::new(std::sync::Mutex::new(rows));
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        let (refuse, refusal) = std::sync::mpsc::channel::<String>();
        let refusal = std::sync::Mutex::new(refusal);
        let (held, log, oldest) = (rows.clone(), asked.clone(), bars[0].time);
        store.set_read_products(Arc::new(move |_, _, _, from| {
            let mut asked = log.lock().unwrap();
            asked.push(from);
            let slow = from == oldest && asked.iter().filter(|&&at| at == oldest).count() == 1;
            drop(asked);
            if slow {
                let why = refusal.lock().unwrap().recv().map_err(|e| e.to_string())?;
                return Err(why.into());
            }
            let rows = since(&held.lock().unwrap(), from);
            Ok(ProductAnswer {
                batches: vec![product.batch(&json!(rows)).expect("a batch")],
                ..Default::default()
            })
        }));
        let tick = ticked(&mut store);
        let (mut engine, _) = engine(&bars[4..], &[]);
        let custom = seat(&mut engine, "sums", json!({}));
        let sums = |s: &Store| {
            let read = s.read(custom).expect("listed");
            (read.times.to_vec(), read.columns[0].to_vec())
        };
        let from = |at: usize, last: f64| -> (Vec<i64>, Vec<f64>) {
            let values = (at + 1..8).map(|v| v as f64).chain([last]);
            (bars[at..].iter().map(|o| o.time)).zip(values).unzip()
        };
        let back = |s: &Store| s.products.values().any(|r| r.back.out.is_some());
        let t0 = Instant::now();
        until(&mut store, &series, &engine, t0, "never read", |s| {
            sums(s) == from(4, 8.0)
        });

        engine.set_data(bars.clone());
        store.event(&series, &Event::Reload, &bars, false);
        until(&mut store, &series, &engine, t0, "never asked", back);
        rows.lock().unwrap().push(row(bars[7].time + 2, 0.5));
        tick();
        let t1 = t0 + Duration::from_secs(600);
        until(
            &mut store,
            &series,
            &engine,
            t1,
            "a newer row waited for the older",
            |s| sums(s) == from(4, 8.5),
        );
        refuse.send("its timeout passed".into()).unwrap();
        until(&mut store, &series, &engine, t1, "never refused", |s| {
            !back(s)
        });
        assert_eq!(sums(&store), from(4, 8.5), "a sum over rows not read");

        let soon = t1 + REREAD - Duration::from_secs(1);
        pass_on(&mut store, &series, &[(1, &engine)], soon);
        assert!(!back(&store), "asked again before its wait");
        until(
            &mut store,
            &series,
            &engine,
            t1 + REREAD,
            "never read whole",
            |s| sums(s) == from(0, 8.5),
        );
        let asked = asked.lock().unwrap();
        assert_eq!(asked.iter().filter(|&&at| at == oldest).count(), 2);
    }

    /// A cross on live rows fires as it happens while a read back is out. The older rows' landing
    /// moves a running sum over the level again and fires nothing; a row newer than the live ones
    /// that the read back answered too is still a live move after it.
    #[test]
    fn heavy_a_live_cross_fires_while_older_rows_are_read_and_their_landing_fires_none() {
        let product = toy_levels();
        let data = format!("{TOY_VALUE}\nsum: f64 = 0.0;");
        let body = "for i in 0..ctx.rows(self.p) { self.sum += ctx.number_at(self.value, i); } out.set(a, self.sum);";
        let (mut store, _, desk) = scripted(&[("run", 1, &reach(&data, body))]);
        let (_, bars) = daily(8);
        let row = |ts: i64, value: f64| json!({ "ts_utc": ts, "value": value, "strike": "1", "levels": [] });
        let rows: Vec<Value> = (bars.iter().enumerate())
            .map(|(i, o)| row(o.time + 1, if i < 4 { -10.0 } else { -1.0 }))
            .collect();
        let rows = Arc::new(std::sync::Mutex::new(rows));
        let (land, gate) = std::sync::mpsc::channel::<()>();
        let gate = std::sync::Mutex::new(gate);
        let (held, oldest) = (rows.clone(), bars[0].time);
        store.set_read_products(Arc::new(move |_, _, _, from| {
            if from == oldest {
                gate.lock().unwrap().recv().map_err(|e| e.to_string())?;
            }
            let rows = since(&held.lock().unwrap(), from);
            Ok(ProductAnswer {
                batches: vec![product.batch(&json!(rows)).expect("a batch")],
                ..Default::default()
            })
        }));
        let tick = ticked(&mut store);
        let body = json!({"symbol": "equity:AAPL", "when": "crosses", "price": 0, "trigger": "every",
            "of": {"indicator": {"name": "run@1", "params": {}, "plot": "a"}}});
        let (mut trigger, alert) =
            crate::watches::adding(&serde_json::from_value(body).expect("a body"), 0)
                .expect("takes");
        crate::watches::chart_interval(&mut trigger, Timeframe::Daily);
        crate::watches::bind(
            &mut trigger,
            &alert,
            &crate::watches::Sets::new(),
            true,
            0,
            &store.host,
            desk,
            taji_pane_layout::desk::BarSession::Extended,
            false,
        )
        .expect("binds");
        let mut watch: taji_pane_layout::Watch = crate::watches::new(trigger, alert, 0);
        let watched = crate::watches::watched(desk, std::slice::from_ref(&watch));
        let series = watched[0].series.clone();
        store.set_watched(watched);
        let (mut engine, _) = engine(&bars[4..], &[]);
        let zone = crate::watches::zone("America/New_York");
        let now = Instant::now();
        let id = watch.id;
        let reads = |want: f64| move |s: &Store| matches!(s.watched(id, 0, "a"), Some(Ok((rows, _))) if rows.last() == Some(&want));
        let mut minute = 0;
        let mut poll = |store: &Store| {
            minute += 1;
            let plots = crate::watches::slots(store, &mut watch);
            let (why, closes) =
                crate::watches::replot(&mut watch, plots, Some(1.0), &store.host, DeskId::new());
            assert_eq!(why, None);
            crate::watches::trip(&mut watch, 1.0, &closes, minute * 60, &zone).is_some()
        };
        let sum = |store: &mut Store, engine: &ChartEngine, want: f64, what: &str| {
            until(store, &series, engine, now, what, reads(want));
        };
        sum(&mut store, &engine, -4.0, "never read");
        assert!(!poll(&store), "the first poll seeds");

        engine.set_data(bars.clone());
        store.event(&series, &Event::Reload, &bars, false);
        until(&mut store, &series, &engine, now, "never asked", |s| {
            s.products.values().any(|r| r.back.out.is_some())
        });
        rows.lock().unwrap().push(row(bars[7].time + 2, 6.0));
        tick();
        sum(&mut store, &engine, 2.0, "a live row waited for the older");
        assert!(poll(&store), "the live cross never fired");
        assert!(!poll(&store), "it fired twice");

        // Printed as the read back answers, before its tick.
        rows.lock().unwrap().push(row(bars[7].time + 3, 60.0));
        land.send(()).unwrap();
        sum(&mut store, &engine, -38.0, "the older rows never landed");
        assert!(!poll(&store), "the older rows' landing fired");
        sum(&mut store, &engine, 22.0, "the row past them never read on");
        assert!(poll(&store), "a live cross was taken for older rows");
    }

    /// Before any read of a product has answered, a refused one is asked again at once by a row
    /// on its stream or a bar, and with neither a wait after; its reader waits meanwhile, saying
    /// why.
    #[test]
    fn a_refused_first_read_is_asked_again_by_the_next_row_or_bar() {
        for what in ["a row", "a bar", "neither"] {
            let (series, bars) = daily(8);
            let (mut engine, ids) = engine(&bars, &[("iv_rank", "{}")]);
            let mut store = Store::new(IndicatorHost::of(defs::DEFS));
            let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let count = asked.clone();
            store.set_read_products(Arc::new(move |_, _, _, _| {
                if count.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                    return Err("its places are taken".to_string().into());
                }
                Ok(ProductAnswer::default())
            }));
            let tick = ticked(&mut store);
            let reads = || asked.load(std::sync::atomic::Ordering::SeqCst);
            let fault = |s: &Store| json!(s.read(ids[0]).expect("listed").fault);
            let said = |why: &str| json!({ "kind": "waiting", "message": format!("reading statistics back to 2024-01-01 19:00 ET{why}") });
            let t0 = Instant::now();
            pass_on(&mut store, &series, &[(1, &engine)], t0);
            assert_eq!(fault(&store), said(""), "{what}");
            let refused = said("; the last read refused: its places are taken");
            until(&mut store, &series, &engine, t0, what, |s| {
                fault(s) == refused
            });
            assert_eq!(store.drain_changed(), [(ids[0], i64::MIN)], "{what}");
            let soon = t0 + REREAD - Duration::from_secs(1);
            pass_on(&mut store, &series, &[(1, &engine)], soon);
            assert_eq!(reads(), 1, "{what}: asked again unprompted");
            let mut now = soon;
            match what {
                "a row" => tick(),
                "a bar" => {
                    let next = OHLCV {
                        time: bars[7].time + 86_400,
                        ..bars[7]
                    };
                    live_on(&mut store, &mut engine, &series, next, true);
                }
                _ => now = t0 + REREAD,
            }
            until(&mut store, &series, &engine, now, what, |s| {
                fault(s) == Value::Null
            });
            assert_eq!(reads(), 2, "{what}");
        }
    }

    /// A product over the row limit is asked once: its reader says the refusal, no wait, and
    /// neither time, a row nor a bar asks again, but a later first bar does.
    #[test]
    fn a_product_over_the_row_limit_is_asked_again_from_a_later_first_bar_alone() {
        let (series, bars) = daily(8);
        let (mut engine, ids) = engine(&bars, &[("iv_rank", "{}")]);
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        let (log, later) = (asked.clone(), bars[4].time);
        store.set_read_products(Arc::new(move |_, p, _, from| {
            log.lock().unwrap().push(from);
            if from < later {
                paged(p.wire(), from, endless)?;
            }
            Ok(ProductAnswer::default())
        }));
        let tick = ticked(&mut store);
        let fault = |s: &Store| json!(s.read(ids[0]).expect("listed").fault);
        let over = json!({ "message": "`statistics` has over 2,000,000 rows on this chart: load fewer bars" });
        let t0 = Instant::now();
        until(&mut store, &series, &engine, t0, "never refused", |s| {
            fault(s) == over
        });
        tick();
        let next = OHLCV {
            time: bars[7].time + 86_400,
            ..bars[7]
        };
        live_on(&mut store, &mut engine, &series, next, true);
        pass_on(
            &mut store,
            &series,
            &[(1, &engine)],
            t0 + Duration::from_secs(86_400),
        );
        let out = store.products.values().any(|r| r.back.out.is_some());
        assert!(!out, "asked again from the same bar");
        assert_eq!(fault(&store), over);

        engine.set_data(bars[4..].to_vec());
        store.event(&series, &Event::Reload, &bars[4..], false);
        until(&mut store, &series, &engine, t0, "never read", |s| {
            fault(s) == Value::Null
        });
        assert_eq!(*asked.lock().unwrap(), [bars[0].time, later]);
    }

    /// A read answered while a provider still reads behind may lack that
    /// provider's rows, older ones too, so it is asked again whole [`REREAD`]
    /// after, like a refusal, until none does.
    #[test]
    fn heavy_a_product_read_with_a_provider_pending_is_asked_again_after_a_wait() {
        let product = toy_levels();
        let body = "out.set(a, ctx.number(self.value));";
        let (mut store, _, _) = scripted(&[("behind", 1, &reach(TOY_VALUE, body))]);
        let (series, bars) = daily(8);
        let (mut engine, _) = engine(&bars, &[]);
        let custom = seat(&mut engine, "behind", json!({}));
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = asked.clone();
        let row = |ts: i64, value: f64| json!({ "ts_utc": ts, "value": value, "strike": "1", "levels": [] });
        let (late, first) = (row(bars[2].time + 1, 5.0), row(bars[5].time + 1, 7.0));
        store.set_read_products(Arc::new(move |_, _, _, from| {
            let mut asked = log.lock().unwrap();
            asked.push(from);
            let pending = asked.len() == 1;
            let rows = if pending {
                vec![first.clone()]
            } else {
                since(&[late.clone(), first.clone()], from)
            };
            Ok(ProductAnswer {
                batches: vec![product.batch(&json!(rows)).expect("a batch")],
                pending,
                ..Default::default()
            })
        }));
        let _tick = ticked(&mut store);
        let values = |s: &Store| s.read(custom).map(|r| r.columns[0].to_vec());
        let drawn = |s: &Store, want: [f64; 8]| {
            let bits = |v: &[f64]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
            values(s).is_some_and(|got| bits(&got) == bits(&want))
        };
        let nan = f64::NAN;
        let t0 = Instant::now();
        until(&mut store, &series, &engine, t0, "never read", |s| {
            drawn(s, [nan, nan, nan, nan, nan, 7.0, 7.0, 7.0])
        });
        pass_on(
            &mut store,
            &series,
            &[(1, &engine)],
            t0 + Duration::from_secs(59),
        );
        assert_eq!(asked.lock().unwrap().len(), 1);
        let t1 = t0 + Duration::from_secs(60);
        until(
            &mut store,
            &series,
            &engine,
            t1,
            "the late provider's older row never arrived",
            |s| drawn(s, [nan, nan, 5.0, 5.0, 5.0, 7.0, 7.0, 7.0]),
        );
        pass_on(&mut store, &series, &[(1, &engine)], t1 + REREAD_MAX);
        assert!(store.products.values().all(|r| r.back.out.is_none()));
        assert_eq!(*asked.lock().unwrap(), [bars[0].time; 2]);
    }

    /// Rows replaced from a second on keep the rows before it, append past
    /// them, and say whether any changed.
    #[test]
    fn product_rows_replace_from_a_second() {
        let rows = |held: &[(i64, f64)]| {
            let mut out = ProductRows::default();
            for &(ts, v) in held {
                out.push(ts * 1_000_000_000, ts, &[v]);
            }
            out
        };
        let mut held = rows(&[(1, 1.0), (2, 2.0), (2, 2.5)]);
        assert!(!held.replace_from(2, &rows(&[(2, 2.0), (2, 2.5)])));
        assert!(held.replace_from(2, &rows(&[(2, 2.0), (2, 2.5), (3, 3.0)])));
        assert!(held.same(&rows(&[(1, 1.0), (2, 2.0), (2, 2.5), (3, 3.0)])));
        assert!(held.replace_from(i64::MIN, &rows(&[(0, 0.0)])));
        assert!(held.same(&rows(&[(0, 0.0)])));
        assert_eq!(held.newest(), Some(0));

        // A read back of the older rows, against 5, 5, 6 held.
        for (what, back, want) in [
            (
                "older",
                &[(1, 1.0), (4, 4.0)][..],
                &[(1, 1.0), (4, 4.0), (5, 5.0), (5, 5.5), (6, 6.0)][..],
            ),
            ("none", &[], &[(5, 5.0), (5, 5.5), (6, 6.0)]),
            (
                "a second it read half of",
                &[(4, 4.0), (5, 5.0)],
                &[(4, 4.0), (5, 5.0), (5, 5.5), (6, 6.0)],
            ),
            (
                "a late provider's in that second",
                &[(4, 4.0), (5, 5.0), (5, 5.5), (5, 9.0)],
                &[(4, 4.0), (5, 5.0), (5, 5.5), (5, 9.0), (6, 6.0)],
            ),
            (
                "one restated",
                &[(5, 5.0), (5, 8.5), (5, 9.0)],
                &[(5, 5.0), (5, 8.5), (5, 9.0), (6, 6.0)],
            ),
            (
                "newer",
                &[(4, 4.0), (6, 6.0), (7, 7.0)],
                &[(4, 4.0), (6, 6.0)],
            ),
        ] {
            let was = [(5, 5.0), (5, 5.5), (6, 6.0)];
            let mut held = rows(&was);
            assert_eq!(held.read_back(&rows(back)), want != was, "{what}");
            assert!(
                held.same(&rows(want)),
                "{what}: {:?} {:?}",
                held.ts,
                held.data
            );
        }

        // A read on asked from 3 with no row held, landing after a read back of older rows.
        let product = toy_levels();
        let reader: ReadProducts = Arc::new(move |_, _, _, from| {
            let row = |ts: i64| json!({ "ts_utc": ts, "value": ts, "strike": "1", "levels": [] });
            Ok(ProductAnswer {
                batches: vec![product.batch(&json!([row(from + 1), row(from + 2)]))?],
                ..Default::default()
            })
        });
        let columns = [("value".to_string(), Served::Number)];
        let item = "equity:AAPL".parse().expect("an item");
        let read = (&item, product, &Default::default());
        let (from, on) = ProductRows::read_on(&reader, read, &columns, None, 3).expect("two rows");
        let mut held = rows(&[(1, 1.0), (4, 4.0)]);
        assert!(held.replace_from(from, &on));
        assert_eq!((held.ts, held.data), (vec![1, 4, 5], vec![1.0, 4.0, 5.0]));
    }

    /// A print or a quote is of the second it was received in, so a read on starts at the newest
    /// held; a tape's row, whose instant may repeat, and one of its own second are left as they are.
    #[test]
    fn a_trades_or_quotes_row_is_of_its_receive_second() {
        let ns = arrow::array::Int64Array::from(vec![1_999_999_999, 2_000_000_000]);
        let field = Field::new("ts_init", DataType::Int64, false);
        let batch = RecordBatch::try_new(Arc::new(Schema::new(vec![field])), vec![Arc::new(ns)]);
        let batch = batch.expect("a batch");
        let tape = [("tape".to_string(), "1s".to_string())].into();
        for (product, words, want) in [
            (DataProduct::Trades, Default::default(), Some(vec![1, 2])),
            (DataProduct::Quotes, Default::default(), Some(vec![1, 2])),
            (DataProduct::Quotes, tape, None),
            (DataProduct::Statistics, Default::default(), None),
        ] {
            let got = dated(product, &words, batch.clone()).expect("a batch");
            assert_eq!(ts_utc(&got), Ok(want), "{product:?} {words:?}");
        }
    }

    /// A write refuses a snapshot product with the sentence, a word the
    /// product does not declare, and a word out of its range: its check
    /// answers [`product_entry`]'s sentence, which each case reads without a
    /// compile.
    #[test]
    fn heavy_data_product_refuses_a_snapshot_an_undeclared_word_and_one_out_of_range() {
        toy_levels();
        let source = reach(r#"p: Product = d.product("p", "chains").done();"#, "");
        let errors = crate::customs::check(&source).errors;
        assert_eq!(
            errors.first().map(|e| e.message.as_str()),
            Some(
                "data p: `chains` is a snapshot, many rows an instant: a product is read a row an instant."
            )
        );
        let refused = |product: &str, words: Value| {
            product_entry("p", product, words.as_object().unwrap())
                .err()
                .unwrap_or_default()
        };
        assert_eq!(
            refused("toy-p5.levels", json!({"strikes": 4})),
            "data p: toy-p5.levels takes no word strikes"
        );
        assert_eq!(
            refused("trades", json!({"dte": 4})),
            "data p: trades takes no word dte"
        );
        assert_eq!(
            refused("option_flow", json!({"dte": 4})),
            "data p: option_flow takes no word dte"
        );
        assert_eq!(
            refused("toy-p5.levels", json!({"dte": 400})),
            "data p: word dte: 400 is above its max 365"
        );
        assert_eq!(refused("toy-p5.levels", json!({"dte": 7})), "");
        assert_eq!(
            refused("trades", json!({"stat": "iv_rank"})),
            "data p: trades takes no word stat"
        );
        assert!(
            refused("statistics", json!({"stat": "ivrank"}))
                .starts_with("data p: word stat: \"ivrank\" is no statistic; one of open, ")
        );
    }

    /// SPY's daily option statistics, each knowable at 21:00 UTC: Robinhood's
    /// `iv` over the 281 weekdays to Monday 2026-11-30 (a year and 30
    /// sessions) and call and put volume over the last 30, IBKR's call and put
    /// volume over those 30 alone. An unpinned read walks IBKR, then
    /// Robinhood; a fetch answers the rows its span holds.
    struct OptionStats(
        Vec<(
            taji_brokerage::ProviderId,
            taji_brokerage::reference::statistics::Row,
        )>,
    );

    const STATS_LAST: i64 = 1_795_996_800;

    fn option_stats() -> OptionStats {
        use taji_brokerage::reference::Stat;
        let mut days = Vec::new();
        let mut day = STATS_LAST;
        while days.len() < 281 {
            // 1970-01-01 was a Thursday: days 2 and 3 of the week are a weekend.
            if (day / 86_400).rem_euclid(7) < 2 || (day / 86_400).rem_euclid(7) > 3 {
                days.push(day);
            }
            day -= 86_400;
        }
        days.reverse();
        let row = |at: i64, stat: Stat, price: f64| taji_brokerage::reference::statistics::Row {
            symbol: "SPY".into(),
            ts_event: at * 1_000_000_000,
            ts_init: (at + 21 * 3_600) * 1_000_000_000,
            stat: Some(stat),
            price: rust_decimal::Decimal::from_f64_retain(price),
            ..Default::default()
        };
        let (robinhood, ibkr) = (taji_robinhood::provider(), taji_ibkr::provider());
        let mut rows = Vec::new();
        for (k, at) in days.iter().enumerate() {
            let k = k as f64;
            rows.push((
                robinhood,
                row(*at, Stat::Iv, 0.12 + 0.04 * (k / 9.0).sin() + k / 4_000.0),
            ));
            if days.len() - (k as usize) <= 30 {
                for (p, base) in [(robinhood, 0.0), (ibkr, 500_000.0)] {
                    rows.push((
                        p,
                        row(*at, Stat::CallVolume, base + 2_000_000.0 + 1_000.0 * k),
                    ));
                    rows.push((
                        p,
                        row(*at, Stat::PutVolume, base + 2_600_000.0 - 1_000.0 * k),
                    ));
                }
            }
        }
        OptionStats(rows)
    }

    fn option_stats_order() -> [taji_brokerage::ProviderId; 2] {
        [taji_ibkr::provider(), taji_robinhood::provider()]
    }

    #[async_trait::async_trait]
    impl taji_trading::hub::HistoryPlane for OptionStats {
        fn source(
            &self,
            _: &taji_brokerage::Get,
            _: taji_trading::hub::products::Span,
            _: taji_brokerage::InstrumentClass,
            policy: &taji_brokerage::Policy,
        ) -> Result<Vec<taji_brokerage::ProviderId>, taji_brokerage::ReadError> {
            Ok(policy
                .provider
                .map_or_else(|| option_stats_order().to_vec(), |p| vec![p]))
        }

        async fn get(
            &self,
            g: &taji_brokerage::Get,
            policy: &taji_brokerage::Policy,
            now: i64,
        ) -> Result<Result<taji_brokerage::Answer, taji_brokerage::Miss>, taji_brokerage::ReadError>
        {
            let empty = tempfile::tempdir().expect("an empty store");
            let empty = taji_trading::hub::store::Store::new(empty.path().to_path_buf());
            taji_trading::hub::answer(self, &empty, g, policy, now).await
        }

        async fn fetch(
            &self,
            g: &taji_brokerage::Get,
            policy: &taji_brokerage::Policy,
            _: &taji_trading::hub::store::Paid,
        ) -> Result<taji_brokerage::Answer, taji_brokerage::ReadError> {
            let provider = policy.provider.unwrap_or(option_stats_order()[0]);
            let span = g.from.expect("a span") * 1_000_000_000..g.to * 1_000_000_000;
            let rows: Vec<_> = (self.0.iter())
                .filter(|(p, r)| *p == provider && span.contains(&r.ts_event))
                .map(|(_, r)| r.clone())
                .collect();
            let batch = taji_brokerage::reference::statistics::to_batch(&rows).expect("rows");
            Ok(taji_brokerage::Answer {
                product: g.product,
                parts: vec![taji_brokerage::Part {
                    tried: Vec::new(),
                    symbol: g.symbols.first().cloned(),
                    class: Some(taji_brokerage::InstrumentClass::Equity),
                    provider: Some(provider),
                    source: taji_brokerage::Source::Vendor,
                    fetched_at_utc: None,
                    through_utc: None,
                    count: rows.len(),
                    clamped: false,
                    rows: taji_brokerage::Rows::Batch(batch),
                    error: None,
                    cost_usd: None,
                    segments: Vec::new(),
                }],
                missing: Vec::new(),
            })
        }
    }

    /// The exit: a script writes `data.product("statistics", { stat })` for
    /// `iv_rank` and `put_call_volume`, and its read of SPY over 30 sessions
    /// is 30 rows of that stat, each naming its provider; the rank Taji
    /// derives over the year of Robinhood's `iv` before each day, the
    /// ratio off IBKR's volumes, which rank first, each marked `computed`. The
    /// read of every stat names both.
    #[test]
    fn heavy_data_product_reads_iv_rank_and_put_call_of_spy_over_30_sessions() {
        use arrow::array::AsArray;
        let _vendors = crate::wire::fixture::composed();
        let plane = option_stats();
        let spy: Subject = "equity:SPY".parse().expect("an item");
        let (robinhood, ibkr) = (taji_robinhood::provider(), taji_ibkr::provider());
        let from = (plane.0.iter())
            .filter(|(p, _)| *p == ibkr)
            .map(|(_, r)| r.ts_event / 1_000_000_000)
            .min()
            .expect("IBKR's rows");
        let now = STATS_LAST + 2 * 86_400;
        for (stat, by) in [("iv_rank", robinhood), ("put_call_volume", ibkr)] {
            let source = reach(
                &format!(
                    r#"s: Product = d.product("s", "statistics").word("stat", "{stat}").done();
price: NumberColumn = d.number(s, "price");"#
                ),
                "out.set(a, ctx.number(self.price));",
            );
            let errors = crate::customs::check(&source).errors;
            assert!(
                errors.is_empty(),
                "{:?}",
                errors.first().map(|e| &e.message)
            );
            let words = [("stat".to_string(), stat.to_string())].into();
            let ProductAnswer {
                batches,
                providers,
                pending,
            } = read_product(
                &spy,
                DataProduct::Statistics,
                &words,
                from,
                &plane,
                taji_brokerage::read::Lane::Interactive,
                now,
            )
            .expect("rows");
            assert_eq!(providers, [by.wire()], "{stat}");
            assert!(!pending, "{stat}");
            let rows: Vec<_> = (batches.iter())
                .flat_map(|b| {
                    let stats = b.column_by_name("stat").expect("stat").as_string::<i32>();
                    let computed = b
                        .column_by_name("computed")
                        .expect("computed")
                        .as_list::<i32>();
                    (0..b.num_rows())
                        .map(|i| (stats.value(i).to_string(), computed.value(i).len()))
                        .collect::<Vec<_>>()
                })
                .collect();
            assert_eq!(rows.len(), 30, "{stat}");
            assert!(rows.iter().all(|(s, computed)| s == stat && *computed == 1));
        }
        let every = Default::default();
        let answer = read_product(
            &spy,
            DataProduct::Statistics,
            &every,
            from,
            &plane,
            taji_brokerage::read::Lane::Interactive,
            now,
        )
        .expect("rows");
        assert_eq!(answer.providers, [ibkr.wire(), robinhood.wire()]);
    }

    /// A row stamped in the read's own second is read: a row on the
    /// product's stream prompts a read that same second, and under a still
    /// clock that second never ends.
    #[test]
    fn data_product_reads_a_row_of_its_own_second() {
        let _vendors = crate::wire::fixture::composed();
        let now = STATS_LAST;
        let row = taji_brokerage::reference::statistics::Row {
            symbol: "SPY".into(),
            ts_event: now * 1_000_000_000,
            ts_init: now * 1_000_000_000,
            stat: Some(taji_brokerage::reference::Stat::Iv),
            price: Some(rust_decimal::Decimal::ONE),
            ..Default::default()
        };
        let plane = OptionStats(vec![(taji_ibkr::provider(), row)]);
        let spy: Subject = "equity:SPY".parse().expect("an item");
        let answer = read_product(
            &spy,
            DataProduct::Statistics,
            &Default::default(),
            now - 86_400,
            &plane,
            taji_brokerage::read::Lane::Interactive,
            now,
        )
        .expect("rows");
        let rows: usize = answer.batches.iter().map(RecordBatch::num_rows).sum();
        assert_eq!(rows, 1);
    }

    /// The four statistics built-ins plot their newest row held in their
    /// units, NaN before the first: IV and HV as percent of the fractions
    /// stated, rank and percentile as stated, the ratio on its basis, each
    /// plot's unit the script's; each row's provider reaches the read.
    #[test]
    fn the_statistics_defs_plot_a_held_row_in_their_units() {
        use taji_brokerage::reference::{Stat, statistics};
        let stated = |stat: &str| match stat {
            "iv" => 0.15,
            "hv" => 0.12,
            "iv_rank" => 25.0,
            "iv_percentile" => 40.0,
            "put_call_volume" => 1.25,
            "put_call_oi" => 1.5,
            other => panic!("read {other}"),
        };
        let (series, bars) = daily(8);
        let run =
            |name: &str, params: Value| {
                let mut store = Store::new(IndicatorHost::of(defs::DEFS));
                let (mut engine, _) = engine(&bars, &[]);
                let id = seat(&mut engine, name, params);
                let now = Instant::now();
                pass_on(&mut store, &series, &[(1, &engine)], now);
                let ends = store.classified(&series, &bars).1;
                store.set_read_products(Arc::new(move |_, p, asked, _| {
                    assert_eq!(p, DataProduct::Statistics);
                    let stat = asked["stat"].as_str();
                    // Two rows, the second knowable mid-bar, so each holds.
                    let rows: Vec<_> = [(ends[2], 1.0), (ends[4] - 3_600, 2.0)]
                        .into_iter()
                        .map(|(at, k)| statistics::Row {
                            symbol: "SPY".into(),
                            ts_event: at * 1_000_000_000,
                            ts_init: at * 1_000_000_000,
                            stat: Some(Stat::of_word(stat).expect("a stat")),
                            price: rust_decimal::Decimal::from_f64_retain(k * stated(stat)),
                            ..Default::default()
                        })
                        .collect();
                    let provider = if stat == "hv" { "alpaca" } else { "ibkr" };
                    Ok(ProductAnswer {
                        batches: vec![statistics::to_batch(&rows).expect("a batch")],
                        providers: vec![provider.to_string()],
                        ..Default::default()
                    })
                }));
                let reads = if name == "iv" { 2 } else { 1 };
                until(
                    &mut store,
                    &series,
                    &engine,
                    now,
                    "the rows never arrived",
                    |s| {
                        (s.instances.values())
                    .filter(|i| matches!(&i.recipe, Recipe::Product(r) if !r.knowable.is_empty()))
                    .count()
                    == reads
                    },
                );
                let read = store.read(id).unwrap();
                assert_eq!(read.fault, None, "{name}");
                let providers: &[&str] = match name {
                    "iv" => &["alpaca", "ibkr"],
                    _ => &["ibkr"],
                };
                assert_eq!(read.providers, providers, "{name}");
                let batch = taji_brokerage::read::decode_ipc(&read.ipc(id, None, None))
                    .expect("an IPC stream");
                assert_eq!(
                    batch.schema().metadata()["provider"],
                    json!(providers).to_string(),
                    "{name}"
                );
                // The units the scripts declared.
                for plot in defs::by_name(name).unwrap().plots {
                    let unit = if plot.name == "ratio" {
                        "ratio"
                    } else {
                        "percent"
                    };
                    let field = batch.schema().field_with_name(plot.name).cloned().unwrap();
                    assert_eq!(field.metadata().get("unit").map(String::as_str), Some(unit));
                }
                (read.columns.iter())
                    .map(|c| c.iter().map(|v| v.to_bits()).collect())
                    .collect::<Vec<Vec<u64>>>()
            };
        // The values the TypeScript scripts plotted on these rows.
        let held = |a: f64, b: f64| -> Vec<u64> {
            [f64::NAN, f64::NAN, a, a, b, b, b, b]
                .map(f64::to_bits)
                .to_vec()
        };
        let none = held(f64::NAN, f64::NAN);
        assert_eq!(run("iv", json!({})), [held(15.0, 30.0), held(12.0, 24.0)]);
        assert_eq!(
            run("iv", json!({"hv": false})),
            [held(15.0, 30.0), none.clone()]
        );
        assert_eq!(run("iv_rank", json!({})), [held(25.0, 50.0)]);
        assert_eq!(run("iv_percentile", json!({})), [held(40.0, 80.0)]);
        assert_eq!(run("put_call", json!({})), [held(1.25, 2.5)]);
        assert_eq!(
            run("put_call", json!({"basis": "open_interest"})),
            [held(1.5, 3.0)]
        );
    }

    /// Two scripts reading one product under the same words, one of them
    /// its default, share one instance.
    #[test]
    fn heavy_two_scripts_on_one_product_and_its_words_share_one_instance() {
        toy_levels();
        let body = "out.set(a, ctx.number(self.value));";
        let (mut store, _, _) = scripted(&[
            ("one", 1, &reach(TOY_VALUE, body)),
            (
                "two",
                1,
                &reach(
                    r#"p: Product = d.product("p", "toy-p5.levels").word("dte", 30).done();
value: NumberColumn = d.number(p, "value");"#,
                    body,
                ),
            ),
        ]);
        let (series, bars) = daily(8);
        let (mut engine, _) = engine(&bars, &[]);
        let one = seat(&mut engine, "one", json!({}));
        let two = seat(&mut engine, "two", json!({}));
        pass_on(&mut store, &series, &[(1, &engine)], Instant::now());
        let product = |id: ObjectId| store.bound[&id].key.sources.last().cloned().unwrap();
        assert_eq!(product(one), product(two));
        assert_eq!(
            product(one).keyed,
            Keyed::Product {
                product: "toy-p5.levels".into(),
                words: r#"{"dte":30}"#.into()
            }
        );
        let held = (store.instances.keys()).filter(|k| matches!(k.keyed, Keyed::Product { .. }));
        assert_eq!(held.count(), 1);
    }

    const FORMING: &str = "let o = ctx.forming(self.h);
        out.set(a, o.time);
        out.set(b, o.open);
        out.set(c, o.high);
        out.set(d, o.low);
        out.set(e, o.close);
        out.set(f, o.volume);";

    /// Each bar's fold of the bars since its 1h bar's open, the hours
    /// counted from each day's first bar (09:30): time, OHLCV.
    fn hour_folds(bars: &[OHLCV]) -> Vec<Vec<f64>> {
        let mut cols = vec![Vec::new(); 6];
        let (mut day, mut fold) = (0, [f64::NAN; 6]);
        for (i, o) in bars.iter().enumerate() {
            if i == 0 || o.time - bars[i - 1].time > 300 {
                day = o.time;
            }
            let hour = (day + (o.time - day) / 3600 * 3600) as f64;
            let f = |x| px::to_f64(x);
            if fold[0].to_bits() != hour.to_bits() {
                fold = [hour, f(o.open), f(o.high), f(o.low), f(o.close), 0.0];
            }
            fold[2] = fold[2].max(f(o.high));
            fold[3] = fold[3].min(f(o.low));
            fold[4] = f(o.close);
            fold[5] += f(o.volume);
            for (col, x) in cols.iter_mut().zip(fold) {
                col.push(x);
            }
        }
        cols
    }

    /// `id`'s first columns equal `want`, bit for bit.
    fn leads_with(store: &Store, id: ObjectId, want: &[Vec<f64>]) {
        let read = store.read(id).unwrap();
        assert_eq!(read.fault, None);
        assert!(read.columns.len() >= want.len(), "a column missing");
        for (got, want) in read.columns.iter().zip(want) {
            bitwise(got, want);
        }
    }

    #[test]
    fn heavy_a_forming_read_folds_the_charts_bars_since_its_hours_open_and_repaints() {
        let five = regular(&[24, 25], (9, 30), 300);
        let n = five.len();
        let (mut store, _, _) = scripted(&[
            (
                "hour",
                1,
                &reach(r#"h: Series = d.bars("h").interval("1h").done();"#, FORMING),
            ),
            (
                "seven",
                1,
                &reach(r#"h: Series = d.bars("h").interval("7m").done();"#, FORMING),
            ),
        ]);
        store.set_subscriber(crate::data::Subscriber::none());
        let (mut engine, _) = engine(&five[..n - 1], &[]);
        let hour = seat(&mut engine, "hour", json!({}));
        let seven = seat(&mut engine, "seven", json!({}));
        spy_pass(&mut store, &engine);
        leads_with(&store, hour, &hour_folds(&five[..n - 1]));
        assert!(store.read(hour).unwrap().look.repaints);
        assert!(
            store.read(seven).unwrap().fault.as_ref().is_some_and(|f| f
                .message
                .ends_with("ctx.forming(h): the chart's bars do not nest in 7m")),
            "{:?}",
            store.read(seven).unwrap().fault
        );
        let fives = spy(Timeframe::FiveMinute);
        let ticked = tick(&five[n - 1], 90.0);
        live_on(&mut store, &mut engine, &fives, ticked, false);
        let mut bars = five[..n - 1].to_vec();
        bars.push(ticked);
        leads_with(&store, hour, &hour_folds(&bars));
        live_on(&mut store, &mut engine, &fives, five[n - 1], true);
        leads_with(&store, hour, &hour_folds(&five));
    }

    /// 5m bars from 09:30 through the 10:25 that completes the 09:30 hour on
    /// the 25th, and the 1h bars through that hour.
    fn to_a_completing_hour() -> (Vec<OHLCV>, Vec<OHLCV>) {
        let five = regular(&[24, 25], (9, 30), 300);
        let hour = regular(&[24, 25], (9, 30), 3600);
        (
            five.into_iter()
                .filter(|o| o.time <= et(25, 10, 25))
                .collect(),
            hour.into_iter()
                .filter(|o| o.time <= et(25, 9, 30))
                .collect(),
        )
    }

    /// `engine` over all of `five` but the last, the holder of the `data`
    /// series (SPY on its interval) loaded with all of its bars but the last;
    /// then both last bars tick, then close. `check` reads the store after
    /// each against the bars it then holds as a cold computation sees them:
    /// 5m through the tick, `data` through its last close, and its ticking
    /// bar while it ticks.
    fn tick_then_close(
        store: &mut Store,
        engine: &mut ChartEngine,
        (five, (tf, data)): (&[OHLCV], (Timeframe, &[OHLCV])),
        mut check: impl FnMut(&Store, &[OHLCV], &[OHLCV], Option<&OHLCV>),
    ) {
        let (n, m) = (five.len(), data.len());
        let (fives, series) = (spy(Timeframe::FiveMinute), spy(tf));
        spy_pass(store, engine);
        let id = load_held(store, engine, &series, &data[..m - 1]);
        check(store, &five[..n - 1], &data[..m - 1], None);
        let ticked = tick(&five[n - 1], 90.0);
        let ticking = tick(&data[m - 1], 90.0);
        assert!(store.hear(&updated_on(&series, id, ticking, false)));
        live_on(store, engine, &fives, ticked, false);
        let mut bars = five[..n - 1].to_vec();
        bars.push(ticked);
        check(store, &bars, &data[..m - 1], Some(&ticking));
        assert!(store.hear(&updated_on(&series, id, data[m - 1], true)));
        live_on(store, engine, &fives, five[n - 1], true);
        spy_pass(store, engine);
        check(store, five, data, None);
    }

    /// On a 5m chart, through a tick and a close: `Asof::Open` reads the hour
    /// the bar before read last, so it differs from the closed one only on a
    /// bar whose close completes an hour; `ctx.at(h, k)` is the `k`th closed
    /// hour before the last.
    #[test]
    fn heavy_a_1h_entry_reads_as_of_its_bars_open_and_at_the_kth_closed_hour_before() {
        let (five, hour) = to_a_completing_hour();
        let data = r#"cl: Series = d.bars("cl").interval("1h").done();
op: Series = d.bars("op").interval("1h").asof(Asof::Open).done();"#;
        let body = "out.set(a, ctx.last(self.cl).time);
        out.set(b, ctx.last(self.op).time);
        out.set(c, u8::from(ctx.changed(self.op)));";
        let back = "out.set(a, ctx.at(self.h, 0).close);
        out.set(b, ctx.at(self.h, 1).close);
        out.set(c, ctx.at(self.h, 2).close);
        out.set(d, ctx.last(self.h).close);";
        let depth = r#"h: Series = d.bars("h").interval("1h").depth(3).done();"#;
        let (mut store, _, _) = scripted(&[
            ("asof", 1, &reach(data, body)),
            ("at", 1, &reach(depth, back)),
        ]);
        store.set_subscriber(crate::data::Subscriber::none());
        let (mut engine, _) = engine(&five[..five.len() - 1], &[]);
        let asof = seat(&mut engine, "asof", json!({}));
        let kth = seat(&mut engine, "at", json!({}));
        tick_then_close(
            &mut store,
            &mut engine,
            (&five, (Timeframe::OneHour, &hour)),
            |store, five, hour, _| {
                let ends: Vec<i64> = hour.iter().map(|o| closes_at(o.time, 3600)).collect();
                let time = |k: Option<usize>| k.map_or(f64::NAN, |k| hour[k].time as f64);
                let close: Vec<f64> = picks(five, hour, false).into_iter().map(time).collect();
                let open: Vec<f64> = five
                    .iter()
                    .map(|o| time(ends.iter().rposition(|&e| e <= o.time)))
                    .collect();
                let changed: Vec<f64> = (0..five.len())
                    .map(|i| {
                        let moved = open[i].is_finite()
                            && (i == 0 || open[i - 1].to_bits() != open[i].to_bits());
                        f64::from(u8::from(moved))
                    })
                    .collect();
                leads_with(store, asof, &[close.clone(), open.clone(), changed]);
                let completing = five
                    .iter()
                    .filter(|o| ends.contains(&closes_at(o.time, 300)))
                    .count();
                let differ = (0..five.len())
                    .filter(|&i| close[i].to_bits() != open[i].to_bits())
                    .count();
                assert_eq!(differ, completing);

                let picks = picks(five, hour, false);
                let at = |k: usize| -> Vec<f64> {
                    picks
                        .iter()
                        .map(|p| {
                            p.and_then(|p| p.checked_sub(k))
                                .map_or(f64::NAN, |p| px::to_f64(hour[p].close))
                        })
                        .collect()
                };
                assert!(at(2).iter().any(|x| x.is_finite()));
                leads_with(store, kth, &[at(0), at(1), at(2), at(0)]);
                assert!(!store.read(kth).unwrap().look.repaints);
            },
        );
    }

    /// A daily `data` entry turns where `request.security(.., "D", close)`
    /// does: on an extended-hours or 24h chart on the bar ending at that
    /// day's extended close, on a regular-hours chart on the one ending at its
    /// regular close.
    #[test]
    fn heavy_a_daily_data_entry_turns_at_the_charts_session_close() {
        let midnight = |day: i8| {
            let date = jiff::civil::date(2025, 11, day);
            date.to_zoned_datetime(jiff::tz::TimeZone::UTC)
                .unwrap()
                .timestamp()
                .as_second()
        };
        let daily: Vec<OHLCV> = ohlcv(3)
            .into_iter()
            .zip([21, 24, 25])
            .map(|(o, day)| OHLCV {
                time: midnight(day),
                ..o
            })
            .collect();
        let ny = jiff::tz::TimeZone::get("America/New_York").unwrap();
        for (session, open, close) in [
            (EquitySession::Extended, (4, 0), (20, 0)),
            (EquitySession::H24, (4, 0), (20, 0)),
            (EquitySession::Regular, (9, 30), (16, 0)),
        ] {
            let thirty: Vec<OHLCV> = [24, 25]
                .into_iter()
                .flat_map(|day| {
                    let (first, end) = (et(day, open.0, open.1), et(day, close.0, close.1));
                    (0..)
                        .map(move |k| first + k * 1800)
                        .take_while(move |&t| t < end)
                })
                .zip(ohlcv(64))
                .map(|(time, o)| OHLCV { time, ..o })
                .collect();
            let series = SubscriptionKey::new(crate::it("equity:SPY"), Timeframe::ThirtyMinute)
                .session(session);
            let (mut store, _, _) = scripted(&[("data", 1, &data_script(r#".interval("D")"#))]);
            store.set_subscriber(crate::data::Subscriber::none());
            let (mut engine, _) = engine(&thirty, &[]);
            let custom = seat(&mut engine, "data", json!({}));
            pass_on(&mut store, &series, &[(1, &engine)], Instant::now());
            let days =
                SubscriptionKey::new(crate::it("equity:SPY"), Timeframe::Daily).session(session);
            let id = store.held_request(&days).expect("a holder on 1D");
            assert!(store.hear(&loaded_on(&days, id, &daily)));
            pass_on(&mut store, &series, &[(1, &engine)], Instant::now());
            let want: Vec<f64> = thirty
                .iter()
                .map(|o| {
                    let day = jiff::Timestamp::from_second(o.time)
                        .unwrap()
                        .to_zoned_datetime(ny.clone())
                        .day();
                    let closes = o.time + 1800 == et(day, close.0, close.1);
                    let read = match (closes, day) {
                        (true, _) => day,
                        (false, 24) => 21,
                        (false, _) => 24,
                    };
                    midnight(read) as f64
                })
                .collect();
            bitwise(store.read(custom).unwrap().columns[0], &want);
        }
    }

    /// 30m extended-hours SPY bars from 04:00 New York: `bars` of them on
    /// each of November 2025's `days`.
    fn eth_thirty(days: &[(i8, i64)]) -> Vec<OHLCV> {
        days.iter()
            .flat_map(|&(day, bars)| (0..bars).map(move |k| et(day, 4, 0) + k * 1800))
            .zip(ohlcv(days.iter().map(|d| d.1 as usize).sum()))
            .map(|(time, o)| OHLCV { time, ..o })
            .collect()
    }

    /// The traditional pivot of `day`'s regular-hours bars in `bars`.
    fn regular_pivot(bars: &[OHLCV], day: i8) -> f64 {
        let rth: Vec<&OHLCV> = bars
            .iter()
            .filter(|o| (et(day, 9, 30)..et(day, 16, 0)).contains(&o.time))
            .collect();
        let h = rth
            .iter()
            .map(|o| px::to_f64(o.high))
            .fold(f64::MIN, f64::max);
        let l = rth
            .iter()
            .map(|o| px::to_f64(o.low))
            .fold(f64::MAX, f64::min);
        (h + l + px::to_f64(rth.last().unwrap().close)) / 3.0
    }

    /// Pivot Points daily-based read the symbol's daily bars through a `1D`
    /// holder: a period's levels are its prior day's daily bar's, not its
    /// regular-hours bars', the chart's first period's included, and each
    /// pass serves its lines and labels. A daily bar not closed by a chart
    /// bar's end (the 25th's, the chart ending at 14:00) is never handed: the
    /// next period draws from the 25th's regular-hours bars.
    #[test]
    fn daily_based_pivots_read_the_daily_bars_and_serve_their_drawings() {
        let midnight = |day: i8| {
            jiff::civil::date(2025, 11, day)
                .to_zoned_datetime(jiff::tz::TimeZone::UTC)
                .unwrap()
                .timestamp()
                .as_second()
        };
        let daily: Vec<OHLCV> = [
            (21, 120.0, 80.0, 90.0),
            (24, 130.0, 70.0, 110.0),
            (25, 1000.0, 1.0, 500.0),
        ]
        .into_iter()
        .zip(ohlcv(3))
        .map(|((day, h, l, c), o)| OHLCV {
            time: midnight(day),
            high: d(h),
            low: d(l),
            close: d(c),
            ..o
        })
        .collect();
        let thirty = eth_thirty(&[(24, 32), (25, 20)]);
        let series = SubscriptionKey::new(crate::it("equity:SPY"), Timeframe::ThirtyMinute)
            .session(EquitySession::Extended);
        let (engine, ids) = engine(&thirty, &[("pivot_point_levels", r#"{"anchor": "daily"}"#)]);
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        store.set_subscriber(crate::data::Subscriber::none());
        pass_on(&mut store, &series, &[(1, &engine)], Instant::now());
        let days = SubscriptionKey::new(crate::it("equity:SPY"), Timeframe::Daily)
            .session(EquitySession::Extended);
        let id = store.held_request(&days).expect("a holder on 1D");
        assert!(store.hear(&loaded_on(&days, id, &daily)));
        pass_on(&mut store, &series, &[(1, &engine)], Instant::now());
        let read = store.read(ids[0]).unwrap();
        let p = read.columns[0];
        let regular = |day: i8| {
            thirty
                .iter()
                .position(|o| o.time == et(day, 9, 30))
                .unwrap()
        };
        assert_eq!(p[regular(24)], (120.0 + 80.0 + 90.0) / 3.0);
        assert_eq!(p[regular(25)], (130.0 + 70.0 + 110.0) / 3.0);
        let drawn: Value =
            serde_json::from_str(read.drawings.as_deref().expect("drawings")).unwrap();
        let texts: Vec<&str> = drawn["labels"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|l| l["text"].as_str())
            .collect();
        assert_eq!(texts[0], "P (96.67)");
        let next = format!("P ({:.2})", regular_pivot(&thirty, 25));
        assert!(texts.contains(&next.as_str()), "{texts:?}");
        assert!(!texts.contains(&"P (500.33)"), "{texts:?}");
    }

    /// Weekly daily-based Pivot Points from a Tuesday: the first week reads
    /// the daily bars before the chart (its levels the week before's, from
    /// the first bar), and a two-day hole in the chart folds both days' daily
    /// bars into the next week's prior.
    #[test]
    fn weekly_pivots_read_the_daily_history_and_fold_a_hole() {
        let midnight = |day: i8| {
            jiff::civil::date(2025, 11, day)
                .to_zoned_datetime(jiff::tz::TimeZone::UTC)
                .unwrap()
                .timestamp()
                .as_second()
        };
        let days = [10, 11, 12, 13, 14, 17, 18, 19, 20, 21];
        let hlc = |day: i8| match day {
            19 => (500.0, 95.0, 100.0),
            _ => (
                110.0 + f64::from(day),
                90.0 - f64::from(day),
                100.0 + f64::from(day),
            ),
        };
        let daily: Vec<OHLCV> = days
            .into_iter()
            .zip(ohlcv(days.len()))
            .map(|(day, o)| {
                let (h, l, c) = hlc(day);
                OHLCV {
                    time: midnight(day),
                    high: d(h),
                    low: d(l),
                    close: d(c),
                    ..o
                }
            })
            .collect();
        let thirty = eth_thirty(&[(18, 32), (21, 32), (24, 13)]);
        let series = SubscriptionKey::new(crate::it("equity:SPY"), Timeframe::ThirtyMinute)
            .session(EquitySession::Extended);
        let (engine, ids) = engine(
            &thirty,
            &[("pivot_point_levels", r#"{"anchor": "weekly"}"#)],
        );
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        store.set_subscriber(crate::data::Subscriber::none());
        pass_on(&mut store, &series, &[(1, &engine)], Instant::now());
        let held = SubscriptionKey::new(crate::it("equity:SPY"), Timeframe::Daily)
            .session(EquitySession::Extended);
        let id = store.held_request(&held).expect("a holder on 1D");
        assert!(store.hear(&loaded_on(&held, id, &daily)));
        pass_on(&mut store, &series, &[(1, &engine)], Instant::now());
        let p = store.read(ids[0]).unwrap().columns[0].to_vec();
        let week = |from: i8, to: i8| {
            let (mut h, mut l) = (f64::MIN, f64::MAX);
            for day in days.into_iter().filter(|d| (from..=to).contains(d)) {
                h = h.max(hlc(day).0);
                l = l.min(hlc(day).1);
            }
            (h + l + hlc(to).2) / 3.0
        };
        assert_eq!(p[0], week(10, 14), "{p:?}");
        let monday = thirty.iter().position(|o| o.time == et(24, 9, 30)).unwrap();
        assert_eq!(p[monday], week(17, 21), "{p:?}");
    }

    /// On a daily and a weekly chart Pivot Points at their defaults draw the
    /// calendar month's before, off the symbol's daily bars, though a week
    /// straddles two months; the first month, begun part way in, serves none.
    #[test]
    fn default_pivots_on_daily_and_weekly_charts_are_the_month_before() {
        let utc = |date: jiff::civil::Date| {
            let at = date.to_zoned_datetime(jiff::tz::TimeZone::UTC).unwrap();
            at.timestamp().as_second()
        };
        // Weekdays from Monday 2025-08-18 through Friday 2025-11-14.
        let dates: Vec<jiff::civil::Date> = jiff::civil::date(2025, 8, 18)
            .series(jiff::Span::new().days(1))
            .take(89)
            .filter(|d| d.weekday().to_monday_zero_offset() < 5)
            .collect();
        let daily: Vec<OHLCV> = (dates.iter().zip(ohlcv(dates.len())))
            .map(|(&date, o)| OHLCV {
                time: utc(date),
                ..o
            })
            .collect();
        let weekly: Vec<OHLCV> = daily
            .chunks(5)
            .map(|week| OHLCV {
                high: week.iter().map(|o| o.high).max().unwrap(),
                low: week.iter().map(|o| o.low).min().unwrap(),
                close: week[4].close,
                ..week[0]
            })
            .collect();
        let pivot = |month: i8| {
            let days = || (dates.iter().zip(&daily)).filter(|(d, _)| d.month() == month);
            let h = days()
                .map(|(_, o)| px::to_f64(o.high))
                .fold(f64::MIN, f64::max);
            let l = days()
                .map(|(_, o)| px::to_f64(o.low))
                .fold(f64::MAX, f64::min);
            (h + l + px::to_f64(days().next_back().unwrap().1.close)) / 3.0
        };
        let days = SubscriptionKey::new(crate::it("equity:SPY"), Timeframe::Daily);
        for (tf, bars) in [(Timeframe::Daily, &daily), (Timeframe::Weekly, &weekly)] {
            let series = SubscriptionKey::new(crate::it("equity:SPY"), tf);
            let (engine, ids) = engine(bars, &[("pivot_point_levels", "{}")]);
            let mut store = Store::new(IndicatorHost::of(defs::DEFS));
            store.set_subscriber(crate::data::Subscriber::none());
            pass_on(&mut store, &series, &[(1, &engine)], Instant::now());
            if let Some(id) = store.held_request(&days) {
                assert!(store.hear(&loaded_on(&days, id, &daily)));
                pass_on(&mut store, &series, &[(1, &engine)], Instant::now());
            }
            let read = store.read(ids[0]).unwrap();
            assert_eq!(read.fault, None, "{tf}");
            for (o, p) in bars.iter().zip(read.columns[0]) {
                let date = dates[daily.iter().position(|d| d.time == o.time).unwrap()];
                let want = match date.month() {
                    8 | 9 => f64::NAN,
                    month => pivot(month - 1),
                };
                assert!(
                    p.to_bits() == want.to_bits(),
                    "{tf} {date}: {p}, not {want}"
                );
            }
            let drawn = read.drawings.as_deref().expect("drawings");
            let october = format!("P ({:.2})", pivot(10));
            assert!(drawn.contains(&october), "{tf}: {drawn}");
        }
    }

    /// Prior Day Levels over `bars` on `series`, its daily holder fed
    /// `daily` (`(day, high, low, close)` at 2025-11-`day`'s UTC midnight):
    /// its pdh, pdl and pdc columns.
    fn prior_day_levels_on(
        series: &SubscriptionKey,
        bars: &[OHLCV],
        daily: &[(i8, f64, f64, f64)],
    ) -> Vec<Vec<f64>> {
        let daily: Vec<OHLCV> = daily
            .iter()
            .zip(ohlcv(daily.len()))
            .map(|(&(day, h, l, c), o)| OHLCV {
                high: d(h),
                low: d(l),
                close: d(c),
                ..midnights(&[day], o)[0]
            })
            .collect();
        let (engine, ids) = engine(bars, &[("prior_day_levels", "{}")]);
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        store.set_subscriber(crate::data::Subscriber::none());
        pass_on(&mut store, series, &[(1, &engine)], Instant::now());
        let days =
            SubscriptionKey::new(series.symbol.clone(), Timeframe::Daily).session(series.session);
        let id = store.held_request(&days).expect("a holder on 1D");
        assert!(store.hear(&loaded_on(&days, id, &daily)));
        pass_on(&mut store, series, &[(1, &engine)], Instant::now());
        let read = store.read(ids[0]).unwrap();
        read.columns[..3].iter().map(|c| c.to_vec()).collect()
    }

    /// What the header's previous close reads for `series`' bar at `time`
    /// (`quotes::close_before` of its `trading_day`): the high, low and close
    /// of `daily`'s bar dated `quotes::day_before` it, NaN where none is.
    fn header_prior(
        series: &SubscriptionKey,
        time: i64,
        daily: &[(i8, f64, f64, f64)],
    ) -> [f64; 3] {
        let day = taji_trading::quotes::trading_day(
            &series.symbol,
            series.timeframe,
            series.session,
            time,
        )
        .expect("an intraday bar's trading day");
        let prior = taji_trading::quotes::day_before(&series.symbol, day).expect("a day before");
        daily
            .iter()
            .find(|&&(d, ..)| jiff::civil::date(2025, 11, d) == prior)
            .map_or([f64::NAN; 3], |&(_, h, l, c)| [h, l, c])
    }

    /// `cols`' pdh, pdl and pdc at bar `i`, NaN printed as `NaN`.
    fn levels_at(cols: &[Vec<f64>], i: usize) -> String {
        format!("{:?}", [cols[0][i], cols[1][i], cols[2][i]])
    }

    /// Prior-day levels are the previous trade date's daily bar on every bar
    /// of a session, as the header's previous close picks it. A future's
    /// Globex session reads neither that date's regular-hours high, low and
    /// last close nor its own daily bar, closed by its last bar, and the
    /// chart's first session the daily bar before the chart. An equity's
    /// pre-market reads them too; that daily bar missing (the 21st's), every
    /// level is NaN, never an older day's.
    #[test]
    fn prior_day_levels_are_the_previous_daily_bar_as_the_header_picks_it() {
        let opens = [et(23, 18, 0), et(24, 18, 0)];
        // 30m Globex bars from each 18:00 ET open to the 17:00 close.
        let times: Vec<i64> = opens
            .iter()
            .flat_map(|&open| (0..46).map(move |k| open + k * 1800))
            .collect();
        let globex: Vec<OHLCV> = ohlcv(times.len())
            .into_iter()
            .zip(&times)
            .map(|(o, &time)| OHLCV { time, ..o })
            .collect();
        let rth_high = globex
            .iter()
            .filter(|o| (et(24, 9, 30)..et(24, 16, 15)).contains(&o.time))
            .map(|o| px::to_f64(o.high))
            .fold(f64::MIN, f64::max);
        assert_ne!(rth_high, 130.0);
        let future = SubscriptionKey::new(crate::it("future:ESZ25"), Timeframe::ThirtyMinute);
        let future_days = [
            (21, 120.0, 80.0, 90.0),
            (24, 130.0, 70.0, 110.0),
            (25, 1000.0, 1.0, 500.0),
        ];
        let thirty = eth_thirty(&[(24, 32), (25, 32)]);
        let equity = SubscriptionKey::new(crate::it("equity:SPY"), Timeframe::ThirtyMinute)
            .session(EquitySession::Extended);
        let equity_days = [(20, 120.0, 80.0, 90.0), (24, 130.0, 70.0, 110.0)];
        for (case, series, bars, daily, second, first_reads) in [
            (
                "a future",
                &future,
                &globex,
                &future_days[..],
                opens[1],
                [120.0, 80.0, 90.0],
            ),
            (
                "an equity",
                &equity,
                &thirty,
                &equity_days[..],
                et(25, 4, 0),
                [f64::NAN; 3],
            ),
        ] {
            let cols = prior_day_levels_on(series, bars, daily);
            for (i, o) in bars.iter().enumerate() {
                let want = if o.time < second {
                    first_reads
                } else {
                    [130.0, 70.0, 110.0]
                };
                let header = header_prior(series, o.time, daily);
                assert_eq!(
                    format!("{header:?}"),
                    format!("{want:?}"),
                    "{case}: the header at {}",
                    o.time
                );
                assert_eq!(
                    levels_at(&cols, i),
                    format!("{want:?}"),
                    "{case}: bar {i} at {}",
                    o.time
                );
            }
        }
    }

    /// A frozen pane holds no daily series: daily-based Pivot Points fold
    /// their own regular-hours bars, faulting nothing, and Prior Day Levels,
    /// the vendor's daily bar alone, fault why rather than drawing empty.
    #[test]
    fn a_frozen_pane_holds_no_daily_bars_so_pivots_fold_their_own_and_prior_day_levels_fault() {
        let thirty = eth_thirty(&[(24, 32), (25, 32)]);
        let series = SubscriptionKey::new(crate::it("equity:SPY"), Timeframe::ThirtyMinute)
            .session(EquitySession::Extended);
        let days = SubscriptionKey::new(crate::it("equity:SPY"), Timeframe::Daily)
            .session(EquitySession::Extended);
        for (name, params, fault) in [
            ("pivot_point_levels", r#"{"anchor": "daily"}"#, None),
            (
                "prior_day_levels",
                "{}",
                Some("daily bars need a live chart"),
            ),
        ] {
            let (frozen, ids) = engine(&thirty, &[(name, params)]);
            let mut store = Store::new(IndicatorHost::of(defs::DEFS));
            store.set_subscriber(crate::data::Subscriber::none());
            let pane = Pane {
                id: 1,
                series: series.clone(),
                engine: &frozen,
                live: false,
            };
            store.pass(&[pane], &[], Instant::now());
            assert_eq!(store.held_request(&days), None, "{name}");
            let read = store.read(ids[0]).unwrap();
            assert_eq!(
                read.fault.as_ref().map(ToString::to_string).as_deref(),
                fault,
                "{name}"
            );
            if fault.is_none() {
                let at = thirty.iter().position(|o| o.time == et(25, 9, 30)).unwrap();
                assert_eq!(read.columns[0][at], regular_pivot(&thirty, 24));
            }
        }
    }

    /// The fire `poll_watches` makes, in-process: an alert on a pinned
    /// `macd@1` hist reads the chart binding's instance, and crosses 0 on the
    /// first event whose last hist changes sign, its `of_value` that hist;
    /// so does one whose source is the chart's OBV (`{binding, plot}`).
    #[test]
    fn a_macd_hist_alert_reads_the_charts_instance_and_fires_where_its_last_hist_changes_sign() {
        let all = ohlcv(400);
        let defaults = (defs::by_name("macd").expect("a built-in").defaults)();

        eprintln!("case: the MACD of the close");
        let spec = defaults.to_string();
        let (close, ids) = engine(&all[..200], &[("macd", spec.as_str())]);
        hist_alert_fires_on_its_sign_change(&all, close, ids[0], defaults.clone());

        eprintln!("case: the MACD of the chart's OBV");
        let (mut obv, ids) = engine(&all[..200], &[("obv", "{}")]);
        let params = reading(ids[0], "obv", defaults);
        let macd = seat(&mut obv, "macd", params.clone());
        hist_alert_fires_on_its_sign_change(&all, obv, macd, params);
    }

    /// With its Desk switched off screen, an alert on the MACD of the Desk's
    /// OBV chart binding resolves the OBV off the Desk's bindings, keeps the
    /// chart's key, and fires on the close whose hist changes sign, its
    /// series held.
    #[test]
    fn an_alert_on_a_plot_source_fires_with_its_desk_off_screen() {
        let all = ohlcv(400);
        let (mut engine, ids) = engine(&all[..200], &[("obv", "{}")]);
        let defaults = (defs::by_name("macd").expect("a built-in").defaults)();
        let params = reading(ids[0], "obv", defaults);
        let macd = seat(&mut engine, "macd", params.clone());
        let hist_at = defs::by_name("macd")
            .expect("a built-in")
            .plots
            .iter()
            .position(|p| p.name == "hist")
            .expect("a hist");
        let desk = DeskId::new();
        let body = json!({"symbol": "equity:AAPL", "when": "crosses", "price": 0,
            "of": {"indicator": {"name": "macd", "params": params, "plot": "hist"}}});
        let (mut trigger, alert) =
            crate::watches::adding(&serde_json::from_value(body).expect("a body"), 0)
                .expect("takes");
        crate::watches::chart_interval(&mut trigger, key().timeframe);
        let sets = crate::watches::Sets::new();
        crate::watches::bind(
            &mut trigger,
            &alert,
            &sets,
            true,
            0,
            &IndicatorHost::of(defs::DEFS),
            desk,
            taji_pane_layout::desk::BarSession::Extended,
            false,
        )
        .expect("binds");
        let mut watch: taji_pane_layout::Watch = crate::watches::new(trigger, alert, 0);
        let watched = crate::watches::watched(desk, std::slice::from_ref(&watch));
        let series = watched[0].series.clone();
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        store.set_subscriber(crate::data::Subscriber::none());
        store.set_watched(watched);
        store.set_bindings(HashMap::from([(desk, desk_bindings(&engine, &series))]));
        // On screen, then the Desk switched away: no pane.
        pass_on(&mut store, &series, &[(1, &engine)], Instant::now());
        let chart = store.bound[&macd].key.clone();
        assert_eq!(store.slots[&(watch.id, 0)], Ok(chart.clone()));
        store.pass(&[], &[], Instant::now());
        assert_eq!(store.slots[&(watch.id, 0)], Ok(chart), "the chart's key");
        let id = store.held_request(&series).expect("a holder");
        assert!(store.hear(&loaded_on(&series, id, &all[..200])));

        let (mut full, _) = self::engine(&all, &[]);
        seat_as(&mut full, ids[0], "obv", json!({}));
        let whole = seat(
            &mut full,
            "macd",
            reading(ids[0], "obv", (defs::by_name("macd").unwrap().defaults)()),
        );
        let mut cold = Store::new(IndicatorHost::of(defs::DEFS));
        pass_on(&mut cold, &series, &[(1, &full)], Instant::now());
        let hist = column_of(&cold, whole, hist_at);

        let zone = crate::watches::zone("America/New_York");
        let poll = |store: &mut Store, watch: &mut taji_pane_layout::Watch, spot: f64, now| {
            store.pass(&[], &[], Instant::now());
            let plots = crate::watches::slots(store, watch);
            let (why, closes) = crate::watches::replot(
                watch,
                plots,
                Some(spot),
                &IndicatorHost::of(defs::DEFS),
                DeskId::new(),
            );
            assert_eq!(why, None);
            crate::watches::trip(watch, spot, &closes, now, &zone)
        };
        assert!(
            poll(&mut store, &mut watch, 1.0, 1).is_none(),
            "the load re-seeds"
        );
        for (k, o) in all.iter().enumerate().skip(200) {
            assert!(store.hear(&updated_on(&series, id, *o, true)));
            let fired = poll(&mut store, &mut watch, px::to_f64(o.close), k as i64);
            if (hist[k] >= 0.0) == (hist[k - 1] >= 0.0) {
                assert!(fired.is_none(), "bar {k}: no sign change, yet fired");
                continue;
            }
            assert!(
                fired.is_some(),
                "bar {k}: hist {} → {} did not fire",
                hist[k - 1],
                hist[k]
            );
            assert_eq!(watch.of_value.map(f64::to_bits), Some(hist[k].to_bits()));
            return;
        }
        panic!("hist never changed sign");
    }

    /// Every indicator binding on `engine`, as the kernel lists a Desk's
    /// chart on `series`.
    fn desk_bindings(engine: &ChartEngine, series: &SubscriptionKey) -> Vec<DeskBinding> {
        engine
            .chart_objects()
            .objects
            .values()
            .filter_map(|o| o.as_any().downcast_ref::<IndicatorBinding>())
            .map(|b| DeskBinding {
                id: b.id,
                series: series.clone(),
                definition: b.definition.clone(),
                params: b.params.clone(),
            })
            .collect()
    }

    /// A study's series of a built-in and of a script equal the chart
    /// binding's rows over one span, bit for bit, and over a prefix are the
    /// whole span's prefix; a script reading an anchor is the named gap.
    #[test]
    fn heavy_a_studys_series_is_the_charts_rows() {
        let all = ohlcv(300);
        let (mut store, customs, desk) = scripted(&[("rsi_ts", 1, RSI_RS)]);
        customs.insert(Some(desk), version("avwap", 1, ANCHORED_VWAP_RS));
        let (mut engine, ids) = engine(&all, &[RSI]);
        let custom = seat(&mut engine, "rsi_ts", json!({}));
        pass(&mut store, &[(1, &engine)], Instant::now());
        let (bars, ends) = classified_on(&key(), &all);
        let lane = Lane::start();
        let of = |definition: &str, params: &Value, n: usize| {
            let (bars, ends) = (&bars[..n], &ends[..n]);
            series(
                &store.host,
                Some(desk),
                definition,
                params,
                &key(),
                bars,
                ends,
                &lane,
            )
        };
        let rsi: Value = serde_json::from_str(RSI.1).unwrap();
        for (id, definition, params) in [(ids[0], "rsi", rsi), (custom, "rsi_ts", json!({}))] {
            let whole = of(definition, &params, all.len()).expect("computes");
            let read = store.read(id).expect("a read");
            assert_eq!(whole.len(), read.columns.len(), "{definition}");
            for ((name, got), want) in whole.iter().zip(read.columns) {
                assert!(
                    got.iter()
                        .map(|v| v.to_bits())
                        .eq(want.iter().map(|v| v.to_bits())),
                    "{definition} {name}"
                );
            }
            for n in [1, 20, 150] {
                for ((_, part), (_, full)) in of(definition, &params, n).unwrap().iter().zip(&whole)
                {
                    let full = &full[..n];
                    assert!(
                        part.iter()
                            .map(|v| v.to_bits())
                            .eq(full.iter().map(|v| v.to_bits()))
                    );
                }
            }
        }
        let start = json!({"start": all[100].time * 1000});
        assert_eq!(of("avwap", &start, all.len()), Err(NOT_YET.into()));
    }

    /// `body`'s alert bound on a Desk, as the window adds it.
    fn bound_watch(body: Value) -> (taji_pane_layout::Watch, DeskId) {
        let desk = DeskId::new();
        let (mut trigger, alert) =
            crate::watches::adding(&serde_json::from_value(body).expect("a body"), 0)
                .expect("takes");
        crate::watches::chart_interval(&mut trigger, key().timeframe);
        crate::watches::bind(
            &mut trigger,
            &alert,
            &crate::watches::Sets::new(),
            true,
            0,
            &IndicatorHost::of(defs::DEFS),
            desk,
            taji_pane_layout::desk::BarSession::Extended,
            false,
        )
        .expect("binds");
        (crate::watches::new(trigger, alert, 0), desk)
    }

    /// Over the same closed bars, a replay fires on the bars the watch pass
    /// (the store's rows, `replot`, `trip`) fires on: an indicator crossing
    /// a level, and the price crossing a plot.
    #[test]
    fn a_replay_fires_on_the_bars_the_watch_pass_fires_on() {
        let all = ohlcv(300);
        let host = IndicatorHost::of(defs::DEFS);
        let rsi = json!({"indicator": {"name": "rsi", "params": {"length": 14}, "plot": "rsi"}});
        let ema = json!({"indicator": {"name": "ema", "params": {"period": 9}, "plot": "ema"}});
        for body in [
            json!({"symbol": "equity:AAPL", "when": "crosses", "price": 50, "of": rsi, "trigger": "every"}),
            json!({"symbol": "equity:AAPL", "when": "crosses_up", "price": ema, "trigger": "every"}),
        ] {
            let (mut watch, desk) = bound_watch(body);
            let watched = crate::watches::watched(desk, std::slice::from_ref(&watch));
            let mut store = Store::new(host.clone());
            store.set_watched(watched);
            let (mut engine, _) = engine(&all[..50], &[]);
            let zone = crate::watches::zone("America/New_York");
            let mut poll = |store: &mut Store, engine: &ChartEngine, k: usize| {
                pass(store, &[(1, engine)], Instant::now());
                let spot = px::to_f64(all[k].close);
                let plots = crate::watches::slots(store, &mut watch);
                let (_, closes) =
                    crate::watches::replot(&mut watch, plots, Some(spot), &host, desk);
                crate::watches::trip(&mut watch, spot, &closes, k as i64 * 60, &zone).is_some()
            };
            assert!(!poll(&mut store, &engine, 49), "the first poll seeds");
            let mut live = Vec::new();
            for (k, &o) in all.iter().enumerate().skip(50) {
                self::live(&mut store, &mut engine, o, true);
                if poll(&mut store, &engine, k) {
                    live.push(k);
                }
            }
            assert!(!live.is_empty());

            let (bars, ends) = classified_on(&key(), &all);
            let plots: Vec<_> = (crate::watches::operands(&watch).into_iter().flatten())
                .map(|plot| {
                    let cols = series(
                        &host,
                        Some(desk),
                        &plot.name,
                        &plot.params,
                        &key(),
                        &bars,
                        &ends,
                        Lane::shared(),
                    )
                    .expect("computes");
                    let (_, col) = cols
                        .into_iter()
                        .find(|(name, _)| *name == plot.plot)
                        .expect("its plot");
                    let indicator = plot.clone();
                    (taji_pane_layout::Operand::Indicator { indicator }, col)
                })
                .collect();
            let operands: Vec<_> = plots
                .iter()
                .map(|(one, col)| (one, col.as_slice()))
                .collect();
            let replayed = crate::watches::replay(&watch.trigger, &operands, &bars, &host, desk)
                .expect("replays");
            let replayed: Vec<_> = replayed.into_iter().filter(|&k| k >= 50).collect();
            assert_eq!(replayed, live);
        }
    }

    /// A replay refuses a plot drawn onto earlier bars (C4: Ichimoku's
    /// lagging span), and a drawing's condition, as not yet replayed.
    #[test]
    fn a_replay_refuses_a_plot_that_reads_later_bars() {
        let host = IndicatorHost::of(defs::DEFS);
        let chikou = json!({"indicator": {"name": "ichimoku", "params": {}, "plot": "chikou"}});
        let (watch, _) = bound_watch(
            json!({"symbol": "equity:AAPL", "when": "crosses", "price": 0, "of": chikou}),
        );
        let why =
            crate::watches::replay(&watch.trigger, &[], &[], &host, DeskId::new()).unwrap_err();
        assert!(why.starts_with("C4: "), "{why}");
        let mut trigger = watch.trigger;
        if let taji_pane_layout::Trigger::Level { condition, .. } = &mut trigger {
            *condition = taji_pane_layout::Condition::Drawing {
                when: taji_pane_layout::desk::When::Crosses,
                drawing: uuid::Uuid::nil(),
                shape: taji_pane_layout::desk::Shape::TrendLine,
            };
        }
        let why = crate::watches::replay(&trigger, &[], &[], &host, DeskId::new()).unwrap_err();
        assert!(why.ends_with("not yet"), "{why}");
    }

    /// `engine` over `all[..200]` holding `macd`, a MACD binding over
    /// `params`, and an alert on its hist crossing 0: the slot reads the
    /// binding's instance, and over `all[200..]`'s ticks and closes fires on
    /// the first event whose last hist changes sign, its `of_value` that hist.
    fn hist_alert_fires_on_its_sign_change(
        all: &[OHLCV],
        mut engine: ChartEngine,
        macd: ObjectId,
        params: Value,
    ) {
        let hist_at = defs::by_name("macd")
            .expect("a built-in")
            .plots
            .iter()
            .position(|p| p.name == "hist")
            .expect("a hist");
        let desk = DeskId::new();
        let body = json!({"symbol": "equity:AAPL", "when": "crosses", "price": 0,
            "of": {"indicator": {"name": "macd", "params": params, "plot": "hist"}}});
        let (mut trigger, alert) =
            crate::watches::adding(&serde_json::from_value(body).expect("a body"), 0)
                .expect("takes");
        crate::watches::chart_interval(&mut trigger, key().timeframe);
        let sets = crate::watches::Sets::new();
        crate::watches::bind(
            &mut trigger,
            &alert,
            &sets,
            true,
            0,
            &IndicatorHost::of(defs::DEFS),
            desk,
            taji_pane_layout::desk::BarSession::Extended,
            false,
        )
        .expect("binds");
        let mut watch: taji_pane_layout::Watch = crate::watches::new(trigger, alert, 0);
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        let watched = crate::watches::watched(desk, std::slice::from_ref(&watch));
        let bindings = desk_bindings(&engine, &watched[0].series);
        store.set_bindings(HashMap::from([(desk, bindings)]));
        store.set_watched(watched);
        let zone = crate::watches::zone("America/New_York");
        let last_hist = |store: &Store| *store.read(macd).unwrap().columns[hist_at].last().unwrap();
        // One poll as `turn` runs it after its events: the pass, then the watch.
        let poll = |store: &mut Store,
                    engine: &ChartEngine,
                    watch: &mut taji_pane_layout::Watch,
                    spot: f64,
                    now| {
            pass(store, &[(1, engine)], Instant::now());
            let plots = crate::watches::slots(store, watch);
            let (why, closes) = crate::watches::replot(
                watch,
                plots,
                Some(spot),
                &IndicatorHost::of(defs::DEFS),
                DeskId::new(),
            );
            assert_eq!(why, None);
            crate::watches::trip(watch, spot, &closes, now, &zone)
        };
        assert!(
            poll(&mut store, &engine, &mut watch, 1.0, 1).is_none(),
            "the first poll seeds"
        );
        assert_eq!(
            store.slots[&(watch.id, 0)],
            Ok(store.bound[&macd].key.clone()),
            "the chart's instance"
        );
        let mut was = last_hist(&store);
        let mut events = 0;
        for o in &all[200..] {
            let c = px::to_f64(o.close);
            for (bar, closed) in [
                (tick(o, c + 3.0), false),
                (tick(o, c - 2.0), false),
                (*o, true),
            ] {
                live(&mut store, &mut engine, bar, closed);
                events += 1;
                let fired = poll(
                    &mut store,
                    &engine,
                    &mut watch,
                    px::to_f64(bar.close),
                    events + 1,
                );
                let hist = last_hist(&store);
                if (hist >= 0.0) == (was >= 0.0) {
                    assert!(fired.is_none(), "event {events}: no sign change, yet fired");
                    was = hist;
                    continue;
                }
                assert!(
                    fired.is_some(),
                    "event {events}: hist {was} → {hist} did not fire"
                );
                assert_eq!(watch.of_value.map(f64::to_bits), Some(hist.to_bits()));
                return;
            }
        }
        panic!("hist never changed sign over {events} events");
    }

    /// An EMA long enough that a hole in its bars moves its newest value.
    const EMA_60: (&str, &str) = ("ema", r#"{"period": 60}"#);

    /// The newest EMA of `bars`, as a full compute draws it.
    fn last_ema(bars: &[OHLCV]) -> f64 {
        *batch(EMA_60, bars)[0].last().expect("a row")
    }

    /// A store over a chart of `bars` holding [`EMA_60`], and an alert on
    /// that EMA crossing `price`, seeded by a first poll.
    fn ema_alert(
        bars: &[OHLCV],
        price: f64,
    ) -> (
        Store,
        ChartEngine,
        taji_pane_layout::Watch,
        jiff::tz::TimeZone,
    ) {
        indicator_alert(bars, EMA_60, json!({"when": "crosses", "price": price}))
    }

    /// A store over a chart of `bars` holding `spec`, and an alert on its
    /// first plot under `condition`, seeded by a first poll.
    fn indicator_alert(
        bars: &[OHLCV],
        spec: (&str, &str),
        condition: serde_json::Value,
    ) -> (
        Store,
        ChartEngine,
        taji_pane_layout::Watch,
        jiff::tz::TimeZone,
    ) {
        let (engine, _) = engine(bars, &[spec]);
        let (mut watch, watched) = bound_alert("equity:AAPL", key().timeframe, spec, condition);
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        store.set_watched(watched);
        let zone = crate::watches::zone("America/New_York");
        assert!(
            ema_poll(&mut store, &engine, &mut watch, &zone, 1).is_none(),
            "the first poll seeds"
        );
        (store, engine, watch, zone)
    }

    /// An alert on `symbol`'s `spec` (its first plot) under `condition` on a
    /// `tf` chart, bound, and what a store computes for it.
    fn bound_alert(
        symbol: &str,
        tf: Timeframe,
        (name, params): (&str, &str),
        condition: serde_json::Value,
    ) -> (taji_pane_layout::Watch, Vec<Watched>) {
        let params: serde_json::Value = serde_json::from_str(params).unwrap();
        let plot = defs::by_name(name).expect("a built-in").plots[0].name;
        let desk = DeskId::new();
        let mut body = condition;
        body["symbol"] = symbol.into();
        body["of"] = json!({"indicator": {"name": name, "params": params, "plot": plot}});
        let (mut trigger, alert) =
            crate::watches::adding(&serde_json::from_value(body).expect("a body"), 0)
                .expect("takes");
        crate::watches::chart_interval(&mut trigger, tf);
        let sets = crate::watches::Sets::new();
        crate::watches::bind(
            &mut trigger,
            &alert,
            &sets,
            true,
            0,
            &IndicatorHost::of(defs::DEFS),
            desk,
            taji_pane_layout::desk::BarSession::Extended,
            false,
        )
        .expect("binds");
        let watch = crate::watches::new(trigger, alert, 0);
        let watched = crate::watches::watched(desk, std::slice::from_ref(&watch));
        (watch, watched)
    }

    /// One poll as `turn` runs it after its events: the pass, then the watch.
    fn ema_poll(
        store: &mut Store,
        engine: &ChartEngine,
        watch: &mut taji_pane_layout::Watch,
        zone: &jiff::tz::TimeZone,
        now: i64,
    ) -> Option<taji_pane_layout::Fired> {
        pass(store, &[(1, engine)], Instant::now());
        let plots = crate::watches::slots(store, watch);
        let (why, closes) = crate::watches::replot(
            watch,
            plots,
            Some(1.0),
            &IndicatorHost::of(defs::DEFS),
            DeskId::new(),
        );
        assert_eq!(why, None);
        crate::watches::trip(watch, 1.0, &closes, now, zone)
    }

    /// Live closed bars after `from` at `close` until the alert fires, at
    /// most 60: the poll it fired on, and the EMA then.
    fn drive(
        store: &mut Store,
        engine: &mut ChartEngine,
        watch: &mut taji_pane_layout::Watch,
        zone: &jiff::tz::TimeZone,
        from: &OHLCV,
        close: f64,
    ) -> Option<(i64, f64)> {
        for i in 1..=60 {
            let bar = OHLCV {
                time: from.time + i * 60,
                ..tick(from, close)
            };
            live(store, engine, bar, true);
            if ema_poll(store, engine, watch, zone, 10 + i).is_some() {
                return Some((i, last_ema(engine.bars())));
            }
        }
        None
    }

    /// Bars rewritten under an EMA alert, by a held hole mended or by its
    /// instance rebuilt on its key (evicted, then built off other bars), move
    /// the EMA's newest value across the alert's price: a cross only the
    /// repaired history made, which re-baselines the alert rather than firing
    /// it. A live cross fires after either, and with no reload.
    #[test]
    fn an_indicator_alert_rebaselines_on_rewritten_bars_and_fires_on_a_live_cross() {
        type Rewrite<'a> = &'a dyn Fn(&mut Store, &mut ChartEngine);
        let all = ohlcv(300);
        let holed: Vec<OHLCV> = all[..100].iter().chain(&all[200..]).copied().collect();
        let (holed_ema, full_ema) = (last_ema(&holed), last_ema(&all));
        assert!(
            (holed_ema - full_ema).abs() > 1e-6,
            "the hole moved nothing"
        );
        let between = (holed_ema + full_ema) / 2.0;
        let back = if full_ema > between {
            between - 50.0
        } else {
            between + 50.0
        };
        let mended: Rewrite = &|store, engine| {
            engine.merge_historical(all[100..200].to_vec());
            store.event(&key(), &Event::Reload, engine.bars(), false);
        };
        let rebuilt: Rewrite = &|store, engine| {
            store.instances.clear();
            engine.set_data(all.clone());
        };
        for (case, bars, price, rewrite, close) in [
            ("a mended hole", &holed, between, Some(mended), back),
            ("a rebuilt instance", &holed, between, Some(rebuilt), back),
            ("no reload", &all, full_ema + 1.0, None, full_ema + 60.0),
        ] {
            let (mut store, mut engine, mut watch, zone) = ema_alert(bars, price);
            if let Some(rewrite) = rewrite {
                rewrite(&mut store, &mut engine);
                assert!(
                    ema_poll(&mut store, &engine, &mut watch, &zone, 2).is_none(),
                    "{case}: the rewrite's cross fired"
                );
            }
            let fired = drive(&mut store, &mut engine, &mut watch, &zone, &all[299], close);
            assert!(fired.is_some(), "{case}: the live cross never fired");
            assert_eq!(
                last_ema(engine.bars()) > price,
                full_ema < price,
                "{case}: fired before the EMA crossed"
            );
        }
    }

    const EMA_1H: (&str, &str) = ("ema", r#"{"period": 20, "calc": "1h"}"#);

    /// A 1h EMA alert on a 5m chart reads its hours off another series: a
    /// mend of the hours re-baselines it as a mend of the chart's own does.
    #[test]
    fn a_1h_ema_alert_on_a_5m_chart_rebaselines_when_its_hours_reload() {
        let five = regular(&DAYS, (9, 30), 300);
        let hour = regular(&DAYS, (9, 30), 3600);
        let on_21st = |o: &&OHLCV| (et(21, 0, 0)..et(22, 0, 0)).contains(&o.time);
        let holed: Vec<OHLCV> = hour.iter().filter(|o| !on_21st(o)).copied().collect();
        let missing: Vec<OHLCV> = hour.iter().filter(on_21st).copied().collect();
        let ema = |bars: &[OHLCV]| {
            *stream(("ema", r#"{"period": 20}"#), &spy(Timeframe::OneHour), bars)
                .remove(0)
                .last()
                .unwrap()
        };
        let (holed_ema, full_ema) = (ema(&holed), ema(&hour));
        assert!(
            (holed_ema - full_ema).abs() > 1e-6,
            "the hole moved nothing"
        );
        let price = (holed_ema + full_ema) / 2.0;
        let mut store = Store::new(IndicatorHost::of(defs::DEFS));
        store.set_subscriber(crate::data::Subscriber::none());
        let (engine, _) = engine(&five, &[EMA_1H]);
        let (mut watch, mut watched) = bound_alert(
            "equity:SPY",
            Timeframe::FiveMinute,
            EMA_1H,
            json!({"when": "crosses", "price": price}),
        );
        // On the pane's regular-session series, which the hours' holder serves.
        for one in &mut watched {
            one.series = spy(Timeframe::FiveMinute);
        }
        store.set_watched(watched);
        spy_pass(&mut store, &engine);
        let id = load_hours(&mut store, &engine, &holed);
        let zone = crate::watches::zone("America/New_York");
        let poll = |store: &mut Store, watch: &mut taji_pane_layout::Watch, now| {
            spy_pass(store, &engine);
            let plots = crate::watches::slots(store, watch);
            let (why, closes) = crate::watches::replot(
                watch,
                plots,
                Some(1.0),
                &IndicatorHost::of(defs::DEFS),
                DeskId::new(),
            );
            assert_eq!(why, None);
            crate::watches::trip(watch, 1.0, &closes, now, &zone)
        };
        assert!(
            poll(&mut store, &mut watch, 1).is_none(),
            "the first poll seeds"
        );
        let side = |watch: &taji_pane_layout::Watch| watch.of_value.unwrap() > price;
        assert_eq!(side(&watch), holed_ema > price);
        let mend = DataMessage::HistoricalExtension {
            bars: missing,
            request_id: id,
            key: spy(Timeframe::OneHour),
        };
        assert!(store.hear(&mend));
        assert!(
            poll(&mut store, &mut watch, 2).is_none(),
            "the hours' mend fired"
        );
        assert_eq!(side(&watch), full_ema > price, "the mend moved no side");
    }

    /// A bar at `price` on every field, at `o`'s time.
    fn flat(o: &OHLCV, price: f64) -> OHLCV {
        OHLCV {
            open: d(price),
            high: d(price),
            low: d(price),
            close: d(price),
            ..*o
        }
    }

    /// A moving alert reads its plot's closes back, not a side: a mend that
    /// rewrites them (a spike the hole held) re-baselines it, and a live move
    /// after still fires.
    #[test]
    fn a_moving_alert_rebaselines_when_a_mend_rewrites_its_closes() {
        let all: Vec<OHLCV> = ohlcv(300)
            .iter()
            .enumerate()
            .map(|(i, o)| {
                flat(
                    o,
                    if (290..296).contains(&i) {
                        200.0
                    } else {
                        100.0
                    },
                )
            })
            .collect();
        let holed: Vec<OHLCV> = all[..290].iter().chain(&all[296..]).copied().collect();
        let (mut store, mut engine, mut watch, zone) = indicator_alert(
            &holed,
            ("ema", r#"{"period": 5}"#),
            json!({"when": "moving_down_pct", "value": 0.5, "bars": 3}),
        );
        engine.merge_historical(all[290..296].to_vec());
        store.event(&key(), &Event::Reload, engine.bars(), false);
        assert!(
            ema_poll(&mut store, &engine, &mut watch, &zone, 2).is_none(),
            "a mend's move fired"
        );
        let bar = OHLCV {
            time: all[299].time + 60,
            ..flat(&all[299], 50.0)
        };
        live(&mut store, &mut engine, bar, true);
        assert!(
            ema_poll(&mut store, &engine, &mut watch, &zone, 3).is_some(),
            "a live move after the mend never fired"
        );
    }

    /// When a reload's custom-script recomputes exhaust the per-message budget,
    /// the remaining script keys carry over to the next pass instead of holding
    /// the loop for N * HISTORY. One carried over for an instance no pane reads
    /// any more is dropped with it at that pass, not held pending through
    /// [`GRACE`] (the kernel would spin on it); read again, it is remade in
    /// full.
    #[test]
    fn heavy_a_reload_carries_over_script_recomputes_past_budget_and_drops_one_nobody_reads() {
        let all = ohlcv(180);
        let (mut store, _, _) = scripted(&[("rsi_a", 1, RSI_RS), ("rsi_b", 1, RSI_RS)]);
        let (mut engine, _) = engine(&all[..60], &[]);
        let a = seat(&mut engine, "rsi_a", json!({}));
        let b = seat(&mut engine, "rsi_b", json!({}));
        let t0 = Instant::now();
        pass(&mut store, &[(1, &engine)], t0);
        assert_eq!(recomputes(&store, a), 1);
        assert_eq!(recomputes(&store, b), 1);
        assert!(!store.has_pending());

        store.set_script_budget(Duration::ZERO);
        engine.set_data(all[..120].to_vec());
        store.event(&key(), &Event::Reload, engine.bars(), false);
        assert_eq!(
            recomputes(&store, a) + recomputes(&store, b),
            3,
            "only one script should recompute before carrying the rest to the next turn"
        );
        assert!(store.has_pending());

        pass(&mut store, &[(1, &engine)], t0);
        assert_eq!(recomputes(&store, a), 2);
        assert_eq!(recomputes(&store, b), 2);
        assert!(!store.has_pending());
        assert_eq!(store.read(a).unwrap().times.len(), 120);
        assert_eq!(store.read(b).unwrap().times.len(), 120);

        engine.chart_objects_mut().objects.remove(&a).unwrap();
        engine.chart_objects_mut().objects.remove(&b).unwrap();
        pass(&mut store, &[(1, &engine)], t0 + Duration::from_secs(1));
        engine.set_data(all.clone());
        store.event(&key(), &Event::Reload, engine.bars(), false);
        assert!(store.has_pending());
        pass(&mut store, &[(1, &engine)], t0 + Duration::from_secs(2));
        assert!(!store.has_pending(), "an unread key stays pending");

        seat_as(&mut engine, b, "rsi_b", json!({}));
        pass(&mut store, &[(1, &engine)], t0 + Duration::from_secs(3));
        assert_eq!(store.read(b).unwrap().times.len(), all.len());
    }

    /// Routine bar sequences that ChartEngine accepts without reloading —
    /// opening a new bar while the previous is still forming, and an
    /// in-progress tick at the last closed bar's time — must advance without
    /// triggering a full recompute, while a late correction still recomputes.
    #[test]
    fn heavy_routine_bar_sequences_advance_without_recompute() {
        let all = ohlcv(120);
        let (mut store, _, _) = scripted(&[("rsi_s", 1, RSI_RS)]);
        let (mut engine, ids) = engine(&all[..100], &[EMA]);
        let script = seat(&mut engine, "rsi_s", json!({}));
        pass(&mut store, &[(1, &engine)], Instant::now());
        assert_eq!(recomputes(&store, ids[0]), 1);
        assert_eq!(recomputes(&store, script), 1);

        // (a) A new bar while the previous bar is still forming: implicit close, no recompute.
        live(&mut store, &mut engine, tick(&all[100], 95.0), false);
        live(&mut store, &mut engine, tick(&all[101], 96.0), false);
        assert_eq!(
            recomputes(&store, ids[0]),
            1,
            "implicit close of forming bar must not recompute built-in"
        );
        assert_eq!(
            recomputes(&store, script),
            1,
            "implicit close of forming bar must not recompute script"
        );
        let held = engine.bars().to_vec();
        reads(&store, ids[0], &held, &batch(EMA, &held));
        assert_eq!(store.read(script).unwrap().times.len(), held.len());

        // Close bar 101, then send (b) an in-progress tick at the closed bar's time: dropped, no recompute.
        live(&mut store, &mut engine, all[101], true);
        let bits = |col: &[f64]| col.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
        let before_ema = bits(store.read(ids[0]).unwrap().columns[0]);
        let before_script = bits(store.read(script).unwrap().columns[0]);
        live(&mut store, &mut engine, tick(&all[101], 99.0), false);
        assert_eq!(
            recomputes(&store, ids[0]),
            1,
            "in-progress tick at closed bar time must not recompute built-in"
        );
        assert_eq!(
            recomputes(&store, script),
            1,
            "in-progress tick at closed bar time must not recompute script"
        );
        assert_eq!(bits(store.read(ids[0]).unwrap().columns[0]), before_ema);
        assert_eq!(bits(store.read(script).unwrap().columns[0]), before_script);

        // A genuine late correction (closed bar at last_closed with different price) still recomputes.
        live(&mut store, &mut engine, tick(&all[101], 105.0), true);
        assert_eq!(recomputes(&store, ids[0]), 2);
        assert_eq!(recomputes(&store, script), 2);
        let held = engine.bars().to_vec();
        reads(&store, ids[0], &held, &batch(EMA, &held));
    }

    /// A product's new row crossing an alert's level is a live move: it fires
    /// though a reload that rewrote none of the reader's rows landed between
    /// the same two polls.
    #[test]
    fn heavy_a_product_cross_fires_beside_a_reload_that_rewrote_no_row() {
        let product = toy_levels();
        let body = "out.set(a, ctx.number(self.value));";
        let (mut store, _, desk) = scripted(&[("net", 1, &reach(TOY_VALUE, body))]);
        let (_, bars) = daily(8);
        let row = |at: i64, value: f64| json!({ "ts_utc": at + 1, "value": value, "strike": "1", "levels": [] });
        let rows = Arc::new(std::sync::Mutex::new(json!([row(bars[2].time, 5.0)])));
        let held = rows.clone();
        store.set_read_products(Arc::new(move |_, _, _, _| {
            Ok(ProductAnswer {
                batches: vec![product.batch(&held.lock().unwrap()).expect("a batch")],
                ..Default::default()
            })
        }));
        let body = json!({"symbol": "equity:AAPL", "when": "crosses", "price": 0,
            "of": {"indicator": {"name": "net@1", "params": {}, "plot": "a"}}});
        let (mut trigger, alert) =
            crate::watches::adding(&serde_json::from_value(body).expect("a body"), 0)
                .expect("takes");
        crate::watches::chart_interval(&mut trigger, Timeframe::Daily);
        crate::watches::bind(
            &mut trigger,
            &alert,
            &crate::watches::Sets::new(),
            true,
            0,
            &store.host,
            desk,
            taji_pane_layout::desk::BarSession::Extended,
            false,
        )
        .expect("binds");
        let mut watch: taji_pane_layout::Watch = crate::watches::new(trigger, alert, 0);
        let watched = crate::watches::watched(desk, std::slice::from_ref(&watch));
        let series = watched[0].series.clone();
        store.set_watched(watched);
        let (mut engine, _) = engine(&bars, &[]);
        let zone = crate::watches::zone("America/New_York");
        let now = Instant::now();
        let read = |store: &Store, id| match store.watched(id, 0, "a") {
            Some(Ok((rows, _))) => rows.last().copied(),
            _ => None,
        };
        let poll =
            |store: &mut Store, engine: &ChartEngine, watch: &mut taji_pane_layout::Watch, at| {
                pass_on(store, &series, &[(1, engine)], now);
                let plots = crate::watches::slots(store, watch);
                let (why, closes) =
                    crate::watches::replot(watch, plots, Some(1.0), &store.host, DeskId::new());
                assert_eq!(why, None);
                crate::watches::trip(watch, 1.0, &closes, at, &zone)
            };
        until(
            &mut store,
            &series,
            &engine,
            now,
            "the rows never arrived",
            |s| read(s, watch.id) == Some(5.0),
        );
        assert!(
            poll(&mut store, &engine, &mut watch, 1).is_none(),
            "the first poll seeds"
        );

        // A new bar opens, so the product is read again: its new row is under 0.
        let next = OHLCV {
            time: bars[7].time + 86_400,
            ..bars[7]
        };
        rows.lock()
            .unwrap()
            .as_array_mut()
            .unwrap()
            .push(row(next.time, -5.0));
        live_on(&mut store, &mut engine, &series, next, true);
        pass_on(&mut store, &series, &[(1, &engine)], now);
        // Before the new row lands, the series reloads bars equal to those held.
        store.event(&series, &Event::Reload, engine.bars(), false);
        until(
            &mut store,
            &series,
            &engine,
            now,
            "the new row never arrived",
            |s| read(s, watch.id) == Some(-5.0),
        );
        assert!(
            poll(&mut store, &engine, &mut watch, 2).is_some(),
            "the product's cross never fired"
        );
    }

    /// `as_of` serves the newest row knowable by an end, the later of two
    /// knowable at one instant, and a null cell as NaN, never an earlier
    /// row's value; a timestamp knowable column reads as its integer seconds do.
    #[test]
    fn as_of_is_the_newest_row_knowable_by_an_end() {
        use arrow::array::{Int64Array, TimestampMillisecondArray};
        let columns = [("value".to_string(), Served::Number)];
        let batch = |knowable: ArrayRef| {
            let schema = Schema::new(vec![
                Field::new("knowable_utc", knowable.data_type().clone(), false),
                Field::new("value", DataType::Float64, true),
            ]);
            let values = Float64Array::from(vec![Some(1.0), Some(2.0), Some(3.0), None]);
            RecordBatch::try_new(Arc::new(schema), vec![knowable, Arc::new(values)]).unwrap()
        };
        let seconds = batch(Arc::new(Int64Array::from(vec![10, 20, 20, 30])));
        let millis = batch(Arc::new(TimestampMillisecondArray::from(vec![
            10_000, 20_000, 20_000, 30_000,
        ])));
        for b in [seconds, millis] {
            let rows = ProductRows::of(&[b], &columns).unwrap();
            let at = |end| rows.as_of(end).map(|row| row[0]);
            assert_eq!(at(9), None);
            assert_eq!(at(19), Some(1.0));
            assert_eq!(at(25), Some(3.0), "the later of two knowable at 20");
            assert!(at(30).unwrap().is_nan(), "a null holds nothing");
        }
    }

    /// `toy-k2.walls`, registered once: a plugin product taking `rate_pct`
    /// (a float, 4 by default), its rows a knowable instant, a time, a float
    /// and a string.
    pub(crate) fn toy_walls() -> DataProduct {
        static TOY: std::sync::OnceLock<DataProduct> = std::sync::OnceLock::new();
        *TOY.get_or_init(|| {
            let schema = Arc::new(Schema::new(vec![
                Field::new("knowable_utc", DataType::Int64, false),
                Field::new("ts_utc", DataType::Int64, false),
                Field::new("call_wall", DataType::Float64, true),
                Field::new("name", DataType::Utf8, true),
            ]));
            crate::plugin::declare_product_words(
                "toy-k2.walls",
                vec![taji_plugin::Word {
                    name: "rate_pct".into(),
                    r#type: taji_plugin::WordType::Float,
                    default: json!(4),
                    min: Some(0.into()),
                    max: Some(20.into()),
                    values: None,
                    doc: None,
                }],
            );
            DataProduct::register(
                "toy-k2.walls",
                "Toy walls.",
                &[("rate_pct".into(), "4".into())],
                schema,
            )
            .expect("registers")
        })
    }

    /// A product column's read is checked as a script's `data.product` entry
    /// is: a float word passes, a word out of bounds and a text column do not.
    /// A `trades` column read off the tape is checked against the tape's
    /// seconds, not a print's: `buy_volume` passes, `price` does not.
    #[test]
    fn a_product_column_is_checked_against_its_products_words_and_served_columns() {
        toy_walls();
        let walls = |column: &str, rate: Value| {
            product_column(&taji_pane_layout::ProductColumn {
                name: "toy-k2.walls".into(),
                column: column.into(),
                words: [("rate_pct".to_string(), rate)].into(),
                label: None,
            })
        };
        let (_, words) = walls("call_wall", json!(4.5)).expect("takes");
        assert_eq!(words, r#"{"rate_pct":4.5}"#);
        assert!(
            walls("call_wall", json!(40))
                .err()
                .is_some_and(|why| why.starts_with("word rate_pct: ")),
        );
        assert_eq!(
            walls("name", json!(4)).err().as_deref(),
            Some("toy-k2.walls: no number or bool column name")
        );

        let tape = |column: &str| {
            product_column(&taji_pane_layout::ProductColumn {
                name: "trades".into(),
                column: column.into(),
                words: [("tape".to_string(), json!("1s"))].into(),
                label: None,
            })
        };
        let (picked, words) = tape("buy_volume").expect("takes");
        assert_eq!(words, r#"{"tape":"1s"}"#);
        assert_eq!(picked.columns[picked.pick[0]].0, "buy_volume");
        assert_eq!(
            tape("price").err().as_deref(),
            Some("trades: no number or bool column price")
        );
    }

    /// An alert on a product's column reads the `Keyed::Product` instance a
    /// script's `data.product` entry of that product and words reads: one
    /// instance. Each bar judges the newest row knowable by its close,
    /// carried across bars with none: a row read before a close it is not
    /// knowable by moves nothing, and the alert fires on the first close that
    /// reaches it.
    #[test]
    fn heavy_a_product_alert_fires_on_the_first_close_its_row_is_knowable_by() {
        let product = toy_walls();
        let body = "out.set(a, ctx.number(self.wall));";
        let (mut store, _, desk) = scripted(&[(
            "walls",
            1,
            &reach(
                r#"p: Product = d.product("p", "toy-k2.walls").word("rate_pct", 4.5).done();
wall: NumberColumn = d.number(p, "call_wall");"#,
                body,
            ),
        )]);
        let (_, bars) = daily(8);
        let row = |knowable: i64, wall: f64| json!({ "knowable_utc": knowable, "ts_utc": knowable, "call_wall": wall });
        let rows = Arc::new(std::sync::Mutex::new(vec![row(bars[2].time + 1, 5.0)]));
        let held = rows.clone();
        store.set_read_products(Arc::new(move |_, _, words, from| {
            assert_eq!(words["rate_pct"], "4.5");
            let rows: Vec<Value> = (held.lock().unwrap().iter())
                .filter(|row| row["ts_utc"].as_i64() >= Some(from))
                .cloned()
                .collect();
            Ok(ProductAnswer {
                batches: vec![product.batch(&json!(rows)).expect("a batch")],
                ..Default::default()
            })
        }));
        let body = json!({"symbol": "equity:AAPL", "when": "crosses", "price": 0, "interval": "D",
            "of": {"product": {"name": "toy-k2.walls", "column": "call_wall",
                "words": {"rate_pct": 4.5}}}});
        let (mut trigger, alert) =
            crate::watches::adding(&serde_json::from_value(body).expect("a body"), 0)
                .expect("takes");
        crate::watches::bind(
            &mut trigger,
            &alert,
            &crate::watches::Sets::new(),
            true,
            0,
            &store.host,
            desk,
            taji_pane_layout::desk::BarSession::Extended,
            false,
        )
        .expect("binds");
        let mut watch: taji_pane_layout::Watch = crate::watches::new(trigger, alert, 0);
        let watched = crate::watches::watched(desk, std::slice::from_ref(&watch));
        let series = watched[0].series.clone();
        store.set_watched(watched);
        let (mut engine, _) = engine(&bars, &[]);
        let script = seat(&mut engine, "walls", json!({}));
        let zone = crate::watches::zone("America/New_York");
        let now = Instant::now();
        let read = |store: &Store, id| match store.watched(id, 0, "call_wall") {
            Some(Ok((rows, _))) => rows.last().copied(),
            _ => None,
        };
        let poll =
            |store: &mut Store, engine: &ChartEngine, watch: &mut taji_pane_layout::Watch, at| {
                pass_on(store, &series, &[(1, engine)], now);
                let plots = crate::watches::slots(store, watch);
                let (why, closes) =
                    crate::watches::replot(watch, plots, Some(1.0), &store.host, DeskId::new());
                assert_eq!(why, None);
                crate::watches::trip(watch, 1.0, &closes, at, &zone)
            };
        let held = |store: &Store| {
            (store.instances.values())
                .find_map(|i| match &i.recipe {
                    Recipe::Product(rows) => Some(rows.knowable.len()),
                    _ => None,
                })
                .unwrap_or(0)
        };
        until(
            &mut store,
            &series,
            &engine,
            now,
            "the rows never arrived",
            |s| read(s, watch.id) == Some(5.0),
        );
        let pick = store.slots[&(watch.id, 0)].clone().expect("a pick");
        assert_eq!(
            pick.sources,
            [store.bound[&script].key.sources.last().cloned().unwrap()]
        );
        let products =
            (store.instances.keys()).filter(|k| matches!(k.keyed, Keyed::Product { .. }));
        assert_eq!(
            products.count(),
            1,
            "the script and the alert share one read"
        );
        assert!(
            poll(&mut store, &engine, &mut watch, 1).is_none(),
            "the first poll seeds"
        );

        // A new bar closes; its read holds a row knowable a second after that close.
        let next = |o: &OHLCV| OHLCV {
            time: o.time + 86_400,
            ..*o
        };
        let first = next(&bars[7]);
        live_on(&mut store, &mut engine, &series, first, true);
        let end = *store.instances[&pick].ends.last().expect("an end");
        rows.lock().unwrap().push(row(end + 1, -5.0));
        until(
            &mut store,
            &series,
            &engine,
            now,
            "the row never arrived",
            |s| held(s) == 2,
        );
        assert!(
            poll(&mut store, &engine, &mut watch, 2).is_none(),
            "a row not yet knowable moves nothing"
        );
        assert_eq!(
            read(&store, watch.id),
            Some(5.0),
            "the row before is carried"
        );

        let second = next(&first);
        live_on(&mut store, &mut engine, &series, second, true);
        assert!(*store.instances[&pick].ends.last().unwrap() > end + 1);
        assert!(
            poll(&mut store, &engine, &mut watch, 3).is_some(),
            "the close that reaches the row fires"
        );
        assert_eq!(watch.of_value, Some(-5.0));
    }

    /// A product with no stream is read again every [`REREAD`] while an
    /// alert reads it: a row knowable inside the last bar reaches the alert
    /// with no bar opening.
    #[test]
    fn a_streamless_products_row_reaches_its_alert_within_one_reread() {
        let product = toy_walls();
        let (mut store, _, desk) = scripted(&[]);
        let (_, bars) = daily(8);
        let row = |knowable: i64, wall: f64| json!({ "knowable_utc": knowable, "ts_utc": knowable, "call_wall": wall });
        let rows = Arc::new(std::sync::Mutex::new(vec![row(bars[2].time + 1, 5.0)]));
        let held = rows.clone();
        store.set_read_products(Arc::new(move |_, _, _, from| {
            let rows: Vec<Value> = (held.lock().unwrap().iter())
                .filter(|row| row["ts_utc"].as_i64() >= Some(from))
                .cloned()
                .collect();
            Ok(ProductAnswer {
                batches: vec![product.batch(&json!(rows)).expect("a batch")],
                ..Default::default()
            })
        }));
        let body = json!({"symbol": "equity:AAPL", "when": "crosses", "price": 0, "interval": "D",
            "of": {"product": {"name": "toy-k2.walls", "column": "call_wall"}}});
        let (mut trigger, alert) =
            crate::watches::adding(&serde_json::from_value(body).expect("a body"), 0)
                .expect("takes");
        crate::watches::bind(
            &mut trigger,
            &alert,
            &crate::watches::Sets::new(),
            true,
            0,
            &store.host,
            desk,
            taji_pane_layout::desk::BarSession::Extended,
            false,
        )
        .expect("binds");
        let watch: taji_pane_layout::Watch = crate::watches::new(trigger, alert, 0);
        let watched = crate::watches::watched(desk, std::slice::from_ref(&watch));
        let series = watched[0].series.clone();
        store.set_watched(watched);
        let (engine, _) = engine(&bars, &[]);
        let read = |store: &Store| match store.watched(watch.id, 0, "call_wall") {
            Some(Ok((rows, _))) => rows.last().copied(),
            _ => None,
        };
        let now = Instant::now();
        until(
            &mut store,
            &series,
            &engine,
            now,
            "the rows never arrived",
            |s| read(s) == Some(5.0),
        );

        rows.lock().unwrap().push(row(bars[7].time + 1, -5.0));
        until(
            &mut store,
            &series,
            &engine,
            now + REREAD,
            "the row never reached the alert",
            |s| read(s) == Some(-5.0),
        );
    }

    /// `taji-gex.<word>`, a layer over `taji-gex.levels`, its words `lens`
    /// and `rate_pct`, its style `opacity`.
    pub(crate) fn gex_layer(word: &str, shader: Option<&str>) -> taji_indicators_host::Layer {
        taji_indicators_host::Layer {
            decl: serde_json::from_value(json!({
                "id": format!("taji-gex.{word}"), "label": "GEX levels",
                "product": "taji-gex.levels", "renderer": "taji.levels", "shader": shader,
                "style": [{"name": "opacity", "type": "float", "default": 0.8, "min": 0, "max": 1}],
            }))
            .unwrap(),
            words: serde_json::from_value(json!([
                {"name": "lens", "type": "string", "values": ["gamma", "delta"], "default": "gamma"},
                {"name": "rate_pct", "type": "float", "default": 4, "min": 0, "max": 20},
            ]))
            .unwrap(),
            model: Some("Each contract priced by Black-Scholes at 0.01 steps. Walls: the largest nets.".into()),
        }
    }

    /// The catalog with `taji-gex.walls` (its shader `ui/walls.wgsl`) and
    /// `taji-gex.flat` (none), `taji-gex` enabled while `on`.
    pub(crate) fn gex_host(on: bool) -> IndicatorHost {
        let host = IndicatorHost::of(defs::DEFS);
        let owner = taji_indicators_host::Owner {
            plugin: "taji-gex".into(),
            version: "0.1.0".into(),
            enabled: Arc::new(move || if on { Ok(()) } else { Err("off".into()) }),
        };
        host.replug(
            Vec::new(),
            vec![
                (gex_layer("walls", Some("ui/walls.wgsl")), owner.clone()),
                (gex_layer("flat", None), owner),
            ],
        );
        host
    }

    /// `definition` over `params` as `add_indicator` binds it, seated on `engine`.
    fn add_layer(
        host: &IndicatorHost,
        engine: &mut ChartEngine,
        definition: &str,
        params: Value,
    ) -> Result<ObjectId, String> {
        let source = ChartObjectSource {
            owner: ObjectOwner::Builtin,
            desk_id: DeskId::new(),
            model: None,
            turn_id: None,
        };
        let obj = taji_chart_objects::IndicatorRegistry::get_or_build(
            host,
            definition,
            params,
            ObjectId::new(),
            source,
        )
        .map_err(|e| match e {
            taji_chart_objects::RegistryError::InvalidParams { message } => message,
            other => format!("{other:?}"),
        })?;
        let id = obj.id();
        engine.chart_objects_mut().add(obj).expect("seats");
        Ok(id)
    }

    /// `id`'s `get/indicators` batch: its schema metadata and row count.
    fn layer_batch(store: &Store, id: ObjectId) -> (HashMap<String, String>, Vec<String>, usize) {
        let ipc = store.read(id).expect("listed").ipc(id, None, None);
        let batch = taji_brokerage::read::decode_ipc(&ipc).unwrap();
        let fields = (batch.schema().fields().iter())
            .map(|f| f.name().clone())
            .collect();
        (
            batch.schema().metadata().clone().into(),
            fields,
            batch.num_rows(),
        )
    }

    #[test]
    fn a_layer_serves_its_shader_and_a_read_that_follows_its_words_and_never_its_style() {
        let host = gex_host(true);
        let (mut engine, _) = engine(&ohlcv(30), &[]);
        let mut add = |definition: &str, params: Value| {
            add_layer(&host, &mut engine, definition, params).expect("binds")
        };
        let walls = add(
            "taji-gex.walls",
            json!({"lens": "delta", "style": {"opacity": 0.6}}),
        );
        let flat = add("taji-gex.flat", json!({}));
        let plain = add("taji-gex.walls", json!({}));
        let styled = add("taji-gex.walls", json!({"style": {"opacity": 0.2}}));
        let delta = add("taji-gex.walls", json!({"lens": "delta"}));
        let mut store = Store::new(host);
        pass(&mut store, &[(1, &engine)], Instant::now());
        let read = |id| layer_batch(&store, id).0["reads"].clone();
        assert_eq!(read(plain), read(styled), "a style is no word");
        assert_ne!(read(plain), read(delta), "a word is");
        live(&mut store, &mut engine, ohlcv(31)[30], true);

        let (meta, fields, rows) = layer_batch(&store, walls);
        assert_eq!((fields, rows), (vec!["start_dt".to_string()], 0));
        let reads: Value = serde_json::from_str(&meta["reads"]).unwrap();
        assert_eq!(
            reads,
            json!([{"product": "taji-gex.levels", "query": "symbols=equity:AAPL&lens=delta&rate_pct=4"}])
        );
        assert_eq!(
            (&*meta["name"], &*meta["definition"], &*meta["pane"]),
            ("GEX levels", "taji-gex.walls", "overlay")
        );
        assert_eq!(meta["shader"], "ui/walls.wgsl");
        assert!(!meta.contains_key("fault"));

        let (meta, _, rows) = layer_batch(&store, flat);
        assert_eq!(rows, 0);
        assert!(
            meta["reads"].ends_with("&lens=gamma&rate_pct=4\"}]"),
            "{}",
            meta["reads"]
        );
        assert!(!meta.contains_key("shader"));
    }

    #[test]
    fn a_layer_refuses_a_word_out_of_range_an_unknown_word_and_a_bad_style_naming_it() {
        let host = gex_host(true);
        let (mut engine, _) = engine(&ohlcv(5), &[]);
        let mut add = |params| add_layer(&host, &mut engine, "taji-gex.walls", params);
        assert_eq!(
            add(json!({"rate_pct": 30})),
            Err("rate_pct: 30 is above its max 20".into())
        );
        assert_eq!(
            add(json!({"lens": "vega"})),
            Err("lens: \"vega\" is none of gamma, delta".into())
        );
        assert_eq!(
            add(json!({"dte": 30})),
            Err("dte: no word of taji-gex.levels".into())
        );
        assert_eq!(
            add(json!({"style": {"opacity": 2}})),
            Err("style: opacity: 2 is above its max 1".into())
        );
        assert_eq!(
            add(json!({"style": {"glow": 1}})),
            Err("style: no row glow".into())
        );
    }

    #[test]
    fn the_orderflow_liquidity_layer_accepts_its_contrast_style() {
        let manifest = taji_plugin::Manifest::parse(include_str!(
            "../../../../plugins/taji-orderflow/taji-plugin.toml"
        ));
        let decl = (manifest.ui.unwrap().layers.into_iter())
            .find(|l| l.id == "taji-orderflow.liquidity")
            .expect("declared");
        let layer = taji_indicators_host::Layer {
            decl,
            words: Vec::new(),
            model: None,
        };
        let style = json!({"ramp": "slate", "scale": "sqrt", "lower_percentile": 25});
        layer.words(&json!({"style": style})).expect("accepts");
    }

    #[test]
    fn a_layer_off_a_time_chart_or_its_plugin_faults() {
        let (mut engine, _) = engine(&ohlcv(10), &[]);
        let id = add_layer(&gex_host(true), &mut engine, "taji-gex.walls", json!({})).unwrap();
        let fault = |store: &Store| {
            let meta = layer_batch(store, id).0;
            assert!(!meta.contains_key("reads"));
            serde_json::from_str::<Value>(&meta["fault"]).unwrap()["message"].clone()
        };

        let mut store = Store::new(gex_host(true));
        store.set_untimed(HashSet::from([1]));
        pass(&mut store, &[(1, &engine)], Instant::now());
        assert_eq!(fault(&store), "a plugin layer draws on time charts only");

        for host in [gex_host(false), IndicatorHost::of(defs::DEFS)] {
            let mut store = Store::new(host);
            pass(&mut store, &[(1, &engine)], Instant::now());
            assert_eq!(fault(&store), "taji-gex is not enabled");
        }
    }
}
