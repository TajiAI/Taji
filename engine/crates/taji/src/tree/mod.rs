//! The Desk's subtree: every node the chart draws under `desk/<id>`, the
//! Desk's own `meta` (its `desk.json`), `layout`, `notes`, `instructions` and
//! `documents`, and nothing a window is needed to read. `trading/<account>/…` is not in it: the trading
//! model is app-wide, a root node of the wire ([`TradingNode`]).
//!
//! One tree per Desk. Each rendered thing is a node with a string path and
//! two reads — [`Tree::describe`] for a line of prose and [`Tree::read`] for the
//! body — and the rule the tree exists to enforce is that a surface may draw
//! only what those two answer: every drawn trading line names the node it
//! projects, and a node that will not read is a defect.
//!
//! The tree is plain data. It never calls the indicator host: the series
//! `chart/indicators/<id>` describes are what the kernel's store streamed
//! ([`Tree::with_indicators`]), so a fixture reads back what a render drew
//! rather than what a re-run would produce.

use crate::wire::Code;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rust_decimal::prelude::{Decimal, FromPrimitive, RoundingStrategy, ToPrimitive};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use taji_brokerage::read::usd_string::text as usd;
use taji_brokerage::{InstrumentClass, ProviderId, Subject};
use taji_chart_objects::Bar;
use taji_chart_objects::geometry::ChartObjectState;
use taji_chart_objects::{
    Anchor, Annotation, AnnotationPrimitive, IndicatorBindingSnapshot, ObjectId,
};
use taji_indicators::drawings::{
    PROFILE_ROWS, Profile, REGRESSION_DEVIATION, Regression, VALUE_AREA, anchored_vwap, atr_box,
    regression, round_box, volume_profile,
};
use taji_indicators_host::IndicatorBinding;
use taji_indicators_host::compute::Series;
use taji_pane_layout::persist::{
    DeskLayoutRecord, DeskMeta, IndicatorRecord, LayoutRecord, PaneKindRecord, PaneRecord,
    VisibleRangeRecord,
};
use taji_pane_layout::{
    ChartStyle, Condition, Desk, Note, Operand, PaneView, SeriesRecord, Trigger, Watch,
};
use taji_trading::hub::store::Store;
use taji_trading::unescape;
use taji_types::{DeskId, LivenessState, px};

use crate::agent_dispatch::{DispatchOutcome, DispatchSeam};
use crate::desks_dir;
use crate::stock_panes;
use crate::trading::objects::{OrderLine, PlanLegLine, PlanNote, PositionLine};
use crate::watchlist::{WatchlistRow, WatchlistSection, WatchlistSymbol};
use crate::wire::{Reply, to_wire};

pub use snapshot::{SnapshotError, boot_from_snapshot, recorded_bars};
pub(crate) use trading::limit_of as trading_limit;
pub use trading::{TradingNode, query_error};

mod snapshot;
mod trading;

/// A Desk's instructions, its `DESK.md`.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Instructions {
    /// The whole `DESK.md`, `""` when there is none.
    pub text: String,
}

/// One layout of a Desk's strip.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Layout {
    /// The layout's number on the Desk.
    pub id: u32,
    /// The name the layout's tab shows.
    pub name: String,
    /// Whether it is the one on screen: exactly one layout is.
    pub active: bool,
    /// The item of the layout's chart pane, `null` with none.
    #[schemars(with = "Option<String>")]
    pub symbol: Option<Subject>,
    /// The timeframe of the layout's chart pane, `null` with none.
    pub timeframe: Option<String>,
    /// The id of every pane the layout holds, its popup's included, in tree order.
    pub panes: Vec<u32>,
}

/// A Desk's layouts in strip order.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Layouts(pub Vec<Layout>);

/// What `layouts/add` and `layouts/copy` answer: the layout opened.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct NewLayout {
    /// The new layout's number.
    pub id: u32,
    /// The path of the Desk's layouts.
    pub node: String,
}

/// A Desk's own record, its `desk.json`.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Meta {
    /// The Desk's id.
    #[schemars(with = "String")]
    pub id: DeskId,
    /// The name the user gave it, `null` until one is given.
    pub name: Option<String>,
    /// When the Desk was made, UTC seconds.
    pub created_at: i64,
    /// Its last genuine activity, UTC seconds.
    pub last_active: i64,
    /// The risk the Desk may take, dollars as a decimal string.
    pub capital_allocation: String,
    /// The registered columns drawn on its panes; absent with none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub series: Vec<SeriesRecord>,
    /// The alerts it holds, fired ones included, as the file keeps them; absent with none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub watches: Vec<Watch>,
    /// The active watchlist's rows; absent with none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub watchlist: Vec<taji_pane_layout::Listed>,
    /// The watchlist's other lists and how every list shows; absent at the defaults.
    #[serde(skip_serializing_if = "taji_pane_layout::Watchlists::is_default")]
    pub watchlists: taji_pane_layout::Watchlists,
    /// The Desk's Symbol notes, newest edit first; absent with none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub symbol_notes: Vec<taji_pane_layout::SymbolNote>,
}

impl Meta {
    fn of(meta: &DeskMeta) -> Self {
        Self {
            id: meta.id,
            name: meta.name.clone(),
            created_at: meta.created_at,
            last_active: meta.last_active.timestamp(),
            capital_allocation: capital_usd(meta.capital_allocation),
            series: meta.series.clone(),
            watches: meta.watches.clone(),
            watchlist: meta.watchlist.clone(),
            watchlists: meta.watchlists.clone(),
            symbol_notes: meta.symbol_notes.clone(),
        }
    }
}

/// What a Desk's panes are arranged as: the record's own topology, and one
/// object per pane beside it, the window whole as data.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Arrangement {
    /// The split tree, or `empty` with no panes in it.
    pub layout: DeskLayoutRecord,
    /// The pane floating over the canvas, `null` with none.
    pub popup: Option<u32>,
    /// Where this layout's popup draws, as `layout/popup {rect}` last kept it; `null` until then.
    pub popup_rect: Option<taji_chart_objects::PopupRect>,
    /// The id of the Desk's chart pane, the chart focused last (else, once that closes, the first in slot order, then a chart popup), `null` with none.
    pub chart_pane_id: Option<u32>,
    /// The active layout's pane sync.
    pub sync: taji_pane_layout::Sync,
    /// One per pane, in the record's order.
    pub panes: Vec<ArrangedPane>,
    /// The panes an agent's reply opened, in no layout until kept, in the order they opened (`layout/add_pane {provisional}`).
    pub answers: Vec<ArrangedAnswer>,
    /// The answer focused last, which the window shows; `null` with none.
    pub shown: Option<u32>,
}

/// One answer of an arrangement.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct ArrangedAnswer {
    /// Its id, which `focus_pane`, `close_pane`, `set_props` and `keep` take; kept, the pane's.
    pub pane_id: u32,
    pub kind: taji_pane_layout::PaneKindRecord,
    /// Held to its kind's schema; `null` none, and where `unread` is there.
    pub props: Value,
    /// As a pane's `unread`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unread: Option<String>,
    /// The provider it is pinned to, as a pane's `provider`; absent with none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<&'static str>,
    /// The kernel's words for what it shows; `null` where it has none, which the window draws as its kind's label.
    pub title: Option<String>,
    /// Whether a study on the Desk ranked the stored table a `taji.table` answer shows, or tested any column of the written plugin's product a `taji.table` or `taji.card` answer reads; `null` for any other, and where the tree embeds the layout (`GET /`).
    pub badge: Option<crate::badge::Badge>,
    /// The written plugin version whose product it shows (a `taji.table` or `taji.card` over the product, or a lease layer of its `[[ui.layers]]`): its `<id>@N` and the hosts it reaches, `badge` `null`; `null` for any other, and where the tree embeds the layout (`GET /`).
    pub origin: Option<crate::badge::Sourced>,
    /// As a pane's `state` says it, for a `taji.view` (`ready`, `no_data`, `not_built`) and a `taji.table` or `taji.card` over a written plugin's product (`live`, `fault`, `checking`, `waiting`, `stale`; `ready` for a disabled plugin's); `unread` where `unread` is there; `null` for any other, and where the tree embeds the layout (`GET /`).
    pub state: Option<crate::recipe::State>,
    /// As a pane's `sentence`: a view's, or the fault's, the wait's or the `unread` words; `null` while `live` and as `state` is.
    pub sentence: Option<String>,
    /// The agent thread that asked, where the wire knew it (`x-taji-chat`).
    pub chat: Option<String>,
    /// When it opened, UTC seconds.
    pub at_utc: i64,
    /// When it was last focused, UTC seconds; it ends a day after.
    pub last_focus_utc: i64,
    pub lease: Option<ArrangedLease>,
}

/// The layers an answer draws on one chart while it is shown.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct ArrangedLease {
    /// The chart pane's id; it may since have closed.
    pub chart: u32,
    /// The item its layers read, `kind:key`: the window draws them only while
    /// the chart shows it; `null`, whatever the chart shows. Either way each
    /// `read`'s query is prefixed with the chart's symbol as `symbols=`.
    pub symbol: Option<String>,
    pub layers: Vec<LeasedLayer>,
}

/// One leased layer and what its window reads.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct LeasedLayer {
    /// A `GET /read/plugins` row's `layers[]` id.
    pub definition: String,
    /// Its product words and `style`, as `add_indicator` takes them.
    pub params: Value,
    /// The product read it draws, its query lacking `symbols=`, which the window prefixes with the chart's symbol (a lease naming another symbol draws nothing there); `null` for a layer no enabled plugin declares, and where the tree embeds the layout (`GET /`).
    pub read: Option<LayerRead>,
}

/// A product read.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct LayerRead {
    /// Its word, `<plugin>.<name>`.
    pub product: String,
    /// Its words as a query string.
    pub query: String,
}

/// One pane of an arrangement: the store's own record of it.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct ArrangedPane {
    #[serde(flatten)]
    pub record: PaneRecord,
    /// Why this Taji cannot read the `props` stored for the pane, which are then absent here and kept as stored until `layout/set_props` replaces them whole; absent where it can.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unread: Option<String>,
    /// The `GET` routes the pane draws, as its plugin's `[[ui.panes]]` names them, `[]` for a core pane or a kind no plugin declares; absent where the tree embeds the layout (`GET /`), which holds no plugin.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reads: Option<Vec<String>>,
    /// The link group the pane is in, on any kind (`layout/set_link`); absent in none. A non-chart pane follows its group's first chart in tree order, the popup last.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<taji_pane_layout::Link>,
    /// The provider the pane is pinned to (`chart/<pane>/set_provider`), by its wire word, linked still or not: each of the pane's reads that takes a pin and names no provider asks it; absent with none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<&'static str>,
    /// The tool the pane was built from, as a recipe's `from` named it; absent for none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// The kernel's words for what a stock pane shows (its product's description, its study's lead, its table's title); `null` for any other kind, where it has none, and where the tree embeds the layout (`GET /`).
    pub title: Option<String>,
    /// Whether a study on the Desk ranked the stored table a `taji.table` pane shows, tested the indicator a `taji.card` shows, or tested any column of the written plugin's product a `taji.table` or `taji.card` reads; `null` for any other, and where the tree embeds the layout (`GET /`).
    pub badge: Option<crate::badge::Badge>,
    /// The written plugin version whose product it shows (a `taji.table` or `taji.card` over the product, or a chart layer of its `[[ui.layers]]`, the first in definition order): its `<id>@N` and the hosts it reaches, `badge` `null`; `null` for any other, and where the tree embeds the layout (`GET /`).
    pub origin: Option<crate::badge::Sourced>,
    /// Whether its data is linked, as the Desk's own recipe's `GET /read/desk/<id>/recipe` item for it judges (`ready`, `no_data`, `not_built`), a `taji.view`, the popup too, on its parts, `not_built` where nobody holds what one reads; for a `taji.table` or `taji.card` over a written plugin's product, `checking` while a write of it checks (its sentence naming the version checked, `mine@4: checking`), `waiting` while its `[sign_in]` is unlinked, `stale` where its version seated no longer loads, `fault` where its health reads `fault`, or where that version threw since its seat on a read of the pane's product and words (`symbols` among them) and no such read was served after, `no_data` and `not_built` as judged (a disabled plugin's pane among them, never `fault`), else `live`; `unread` for any pane, the popup too, where `unread` is there; `null` for a pane no item judges (the popup, or any pane where that recipe does not check) and where the tree embeds the layout (`GET /`).
    pub state: Option<crate::recipe::State>,
    /// That item's sentence, `Needs order book on equities: link Schwab`; a written plugin's pane's the fault's or the wait's words (`mine@3 threw at main.py:12: ZeroDivisionError: division by zero`), `null` while `live`; an `unread` pane's, that it is kept as it was saved; `null` as `state` is.
    pub sentence: Option<String>,
    /// The providers, by id, unlinked or linked with their data off, that would serve the needs the sentence names unserved; absent when none would, and where `state` is not `no_data`.
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub would: Vec<String>,
}

/// Whether the next `chart/undo` and `chart/redo` would act.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Undoable {
    /// By the same arbitration over the same last-interacted pane.
    pub undo: bool,
    /// By the same arbitration, for `chart/redo`.
    pub redo: bool,
}

/// One file under a Desk's `documents/`.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct DocumentRow {
    /// The file's name, which `documents/<name>` reads it by.
    pub name: String,
    /// Its size.
    pub bytes: u64,
    /// When it was last modified, UTC seconds.
    pub modified_at: i64,
}

/// A Desk at a glance, capped: what `desk/<id>` answers.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct DeskSummary {
    /// The Desk's id.
    #[schemars(with = "String")]
    pub id: DeskId,
    /// The name the user gave it, `null` until one is given.
    pub name: Option<String>,
    /// The Desk's directory, `null` with none (`TAJI_STATELESS=1`, a snapshot).
    pub path: Option<String>,
    /// When the Desk was made, UTC seconds; `null` without its record.
    pub created_at: Option<i64>,
    /// Its last genuine activity, UTC seconds; `null` without its record.
    pub last_active: Option<i64>,
    /// Whether it is the active Desk.
    pub active: bool,
    /// The risk the Desk may take, dollars as a decimal string.
    pub capital_allocation: String,
    /// The device's data ceiling (`link/data/budget`), dollars as a decimal string, "0" with none.
    pub data_budget: String,
    pub data_spend: DataSpend,
    /// The first 12 KiB of `DESK.md`.
    pub instructions: String,
    /// Whether `instructions` was cut.
    pub truncated: bool,
    /// The first 100 documents.
    pub documents: Vec<DocumentRow>,
    /// The last 20 notes.
    pub notes: Vec<Note>,
    pub layout: LayoutSummary,
    /// The keys this build's plugins add to a Desk, each its plugin's own answer.
    #[serde(flatten)]
    pub fields: BTreeMap<String, Value>,
}

/// What the device's data pulls have cost.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct DataSpend {
    /// The pull log's sum, what a 402 counts, the buys under way included; dollars as a decimal string.
    pub spent_usd: String,
}

/// A Desk's layout in brief.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct LayoutSummary {
    /// How many panes it holds.
    pub panes: usize,
    /// The items its panes are bound to, each once, sorted.
    #[schemars(with = "Vec<String>")]
    pub symbols: BTreeSet<Subject>,
}

/// A Desk's documents by name, every file under its `documents/` including ones added by hand.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Documents(pub Vec<DocumentRow>);

/// One document of a Desk, read whole.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Document {
    /// The file's name.
    pub name: String,
    /// Its size.
    pub bytes: u64,
    /// When it was last modified, UTC seconds.
    pub modified_at: i64,
    /// The file's text.
    pub body: String,
}

/// An alert a Desk holds, as the Alerts list reads it: what it fires on, its options, its state and what the last poll saw.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct WatchRow {
    /// The watch's id, a UUID.
    pub id: String,
    /// The path of the watch, `desk/<id>/watches/<watch>`.
    pub node: String,
    /// The item watched, `null` on an instant.
    pub symbol: Option<String>,
    /// The condition's word, `null` on an instant.
    pub when: Option<taji_pane_layout::When>,
    /// A drawing condition's annotation id.
    pub drawing: Option<String>,
    /// A drawing condition's kind, as its extend flags now make it.
    pub shape: Option<taji_pane_layout::desk::Shape>,
    /// The session its spot, a drawing's or an indicator's bars read in, `null` on an instant.
    pub session: Option<taji_pane_layout::desk::BarSession>,
    /// A drawing or indicator condition's level at the open of the bar now this poll; `null` while `waiting` or `refused` says why, and on a price.
    pub level: Option<taji_pane_layout::desk::Level>,
    /// An indicator condition's source.
    pub of: Option<taji_pane_layout::Operand>,
    /// The source's value this poll, the spot for `price`.
    pub of_value: Option<f64>,
    /// A price condition's price (a channel's lower), or an indicator condition's bound.
    pub price: Option<taji_pane_layout::Operand>,
    /// A channel's other price or bound.
    pub upper: Option<taji_pane_layout::Operand>,
    /// A move's size in price units, or percent for a `_pct` word.
    pub value: Option<f64>,
    /// How many closed bars back a move counts.
    pub bars: Option<u32>,
    /// The interval word a move is counted in bars of.
    pub interval: Option<String>,
    /// The second condition, `[]` with none.
    pub and: Vec<taji_pane_layout::Condition>,
    /// When an instant fires.
    pub fire: Option<taji_brokerage::alerts::AlertFire>,
    /// The session calendar an instant fires on.
    pub calendar: Option<taji_brokerage::calendar::SessionCalendar>,
    /// How often it fires.
    pub trigger: taji_pane_layout::Repeat,
    /// When it expires, UTC seconds; `null` is open-ended.
    pub expires_utc: Option<i64>,
    /// What a fire says; its default is built from the condition.
    pub message: String,
    /// The alert's own name, `null` with none.
    pub name: Option<String>,
    /// Who hears a fire.
    pub notify: taji_pane_layout::Notify,
    /// The display timezone `notify.schedule`'s hours are read in.
    pub schedule_tz: String,
    /// Only an `active` watch is polled.
    pub state: taji_pane_layout::State,
    /// The first instant an active instant lands on, UTC seconds; `null` on a level or a stopped watch.
    pub next_utc: Option<i64>,
    /// When it was added, UTC seconds.
    pub added_utc: i64,
    /// Every fire, oldest first.
    pub fires: Vec<taji_pane_layout::Fired>,
    /// The last fire, `null` with none.
    pub fired: Option<taji_pane_layout::Fired>,
    /// The newest price the feed answered.
    pub spot: Option<f64>,
    /// The provider word streaming the symbol, `null` while none does.
    pub source: Option<String>,
    /// Why no provider streams it, `null` while one does.
    pub refused: Option<String>,
    /// Why a move cannot be judged yet, `null` while it can.
    pub waiting: Option<String>,
}

/// A Desk's alerts, in the order they were added.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Watches(pub Vec<WatchRow>);

/// A registered column drawn on a pane as an indicator.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct SeriesBinding {
    /// The binding's id, a UUID.
    pub id: String,
    /// The indicator node it reads its values at, so `get/indicators` carries it like any other binding.
    pub node: String,
    /// The pane it is drawn on.
    pub pane_id: u32,
    /// `series:<name>`.
    pub dataset: String,
    /// The column drawn.
    pub column: String,
    /// The dataset version the last bind resolved, which moves when the name is registered again.
    pub dataset_id: String,
}

/// A Desk's bound registered columns.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct SeriesBindings(pub Vec<SeriesBinding>);

/// What `series/add` answers: the binding made.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct NewSeriesBinding {
    /// The new binding's id, a UUID.
    pub id: String,
    /// The indicator node it reads its values at.
    pub node: String,
    /// How many of the pane's bars the series has a value at.
    pub aligned: usize,
}

/// What was written on a Desk, oldest first.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Notes<'a>(pub &'a [Note]);

/// What `notes/add` answers: the Desk's notes, counted.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct NewNote {
    /// How many notes the Desk holds now.
    pub count: usize,
    /// The path of the Desk's notes.
    pub node: String,
}

/// What an item is and trades by, as `instrument` carries it.
#[derive(serde::Serialize, schemars::JsonSchema)]
#[serde(untagged)]
pub enum InstrumentSpec {
    Unclassed(Unclassed),
    Classed(Box<Classed>),
}

/// An item with no class (a registered series): its spelling alone.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Unclassed {
    /// The item, `kind:key`.
    pub item: String,
    /// Always `null`.
    pub class: (),
}

/// An item of a class.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Classed {
    /// The item, `kind:key`.
    pub item: String,
    /// The class word: `equity`, `option`, `future`, `future_option`, `crypto`, `forex` or `index`.
    pub class: String,
    /// How a price is written: `32nds` for a rates future quoted in them, else `decimal`.
    pub price_format: String,
    /// The instrument an order on the item names, `null` for one that takes none (an index, a forex pair, a spread)
    /// and a continuous future, whose chart view states its own: there, absent while the kernel reads it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trades_as: Option<Option<taji_brokerage::Instrument>>,
    /// Why a chart view's continuous future or future option trades as none, beside `trades_as` `null`; absent
    /// otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trades_as_why: Option<String>,
    /// The contract a chart view's continuous future draws where no provider serves the roll's bars; absent
    /// otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub charted: Option<taji_brokerage::Instrument>,
    /// What the contract trades by: the facts known, no others.
    pub facts: taji_brokerage::facts::Facts,
    /// An option's underlying as an item, absent on any other.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub underlying: Option<String>,
    /// A spread's legs, absent on any other.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub legs: Option<Vec<SpreadLeg>>,
}

/// One leg of a spread item.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct SpreadLeg {
    /// `buy` or `sell`.
    pub side: String,
    /// How many units of the leg make one unit of the spread; at least 1.
    pub ratio: u32,
    /// The leg's contract, its instrument's id.
    pub contract: String,
}

/// A chart pane's view: what it draws and how, as the verbs and the window's picks left it.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct ChartView {
    /// The pane's item, `null` with none.
    #[schemars(with = "Option<String>")]
    pub symbol: Option<Subject>,
    /// What the symbol is and trades by, `null` with no symbol.
    pub instrument: Option<InstrumentSpec>,
    /// The bar timeframe, `null` with none.
    pub timeframe: Option<String>,
    /// `null` until a verb sets one, and again after a symbol or timeframe change.
    pub visible_range: Option<VisibleRange>,
    /// The bars in the visible range, else in the loaded extent.
    pub bar_count: usize,
    /// Whether the kernel is still reading history for the pane: its first load, an older read in flight, or a history floor not yet met. `false` once nothing more arrives without a new verb or scroll: after a refused first load (`error` says why), and on a Desk not active, whose panes the kernel reads nothing for until `POST /verb/desk/<id>/switch` makes it active.
    pub loading: bool,
    /// Why the pane's first load was refused, in the hub's words; `null` while it loads, once it has loaded, and on a Desk not active.
    pub error: Option<String>,
    /// The low and high over the same bars, `null` with none.
    pub price_range: Option<PriceRange>,
    /// How the price axis maps price to height: `linear`, `log`, `percent`, or `indexed` (the first visible bar's close is 100).
    pub scale: taji_pane_layout::Scale,
    /// How the bars are drawn: `candles`, `bars`, `hollow_candles`, `volume_candles`, `line`, `line_markers`, `step_line`, `area`, `hlc_area`, `baseline`, `columns`, `high_low`, `heikin`, `renko`, `line_break`, `kagi`, `point_figure` or `range`.
    pub style: ChartStyle,
    /// The renko, range, Kagi reversal and point & figure box picked, `null` for the computed one.
    #[serde(rename = "box")]
    pub box_pick: Option<f64>,
    /// The box those styles draw with, a tick multiple; `null` off them or with no bars.
    #[schemars(with = "Option<Decimal>")]
    pub box_size: Option<String>,
    pub box_method: Option<BoxMethod>,
    /// The items drawn in percent over the pane's, at most 3.
    #[schemars(with = "Vec<String>")]
    pub compare: Vec<Subject>,
    /// The volume profile on.
    pub profile: bool,
    /// A spread pane's legs drawn in dollars beside its net.
    pub legs: bool,
    /// The chart's stack top to bottom; `[]` the window's default.
    pub panes: Vec<taji_pane_layout::ViewPane>,
    /// The price axis drawn top to bottom.
    pub invert: bool,
    /// ADJ: the serving provider's cash-dividend adjustment.
    pub adjust_dividends: bool,
    /// The hours an intraday stock's or future's bars cover; `null` on any other pane and on a frozen window.
    pub session: Option<taji_brokerage::EquitySession>,
    /// A frozen window's load, `null` on a live pane.
    pub window: Option<FrozenSpan>,
    /// Price units per bar width while the price is locked to the bars, `null` unlocked.
    pub ratio: Option<f64>,
    pub axis: taji_pane_layout::Axis,
    /// The pane's appearance settings: colours per style, the status line, the scales and lines drawn.
    pub settings: taji_pane_layout::ChartSettings,
    /// The pane's chart-syncing group, `null` in none.
    pub link: Option<taji_pane_layout::Link>,
    /// The provider the pane's bars are pinned to, `null` the hub's ranking.
    pub pin: Option<&'static str>,
}

/// A span of bar times, UTC seconds.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct VisibleRange {
    /// The first visible bar's time, UTC seconds.
    pub start_utc: i64,
    /// The last visible bar's time, UTC seconds.
    pub end_utc: i64,
}

/// The low and high of a span of bars.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct PriceRange {
    /// The lowest low over the bars.
    pub low: Decimal,
    /// The highest high over the bars.
    pub high: Decimal,
}

/// How a boxed style's box was sized.
#[derive(serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BoxMethod {
    /// The box picked.
    Traditional,
    /// The Percentage LTP of the last close.
    Percent,
    /// Wilder's ATR(14) of the pane's own bars.
    Atr,
}

/// What a frozen window's one store load reads, clipped to the held series: UTC seconds, `[from, to)`.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct FrozenSpan {
    /// The first second read, inclusive.
    pub from: i64,
    /// The second the read stops before.
    pub to: i64,
}

/// A pane's volume profile over a range of its bars.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct RangeProfile {
    /// The first bar's time in the range, UTC seconds; `null` over none.
    pub from: Option<i64>,
    /// The last bar's time in the range, UTC seconds; `null` over none.
    pub to: Option<i64>,
    /// `null` with no bars or no volume.
    pub profile: Option<VolumeProfile>,
}

/// A volume profile: row `k` spans `low + k·row_height` to `low + (k+1)·row_height`.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct VolumeProfile {
    /// The price at row 0's bottom, `null` where it is not finite.
    #[schemars(with = "Option<Decimal>")]
    pub low: Option<String>,
    /// Each row's height in price, `null` where it is not finite.
    #[schemars(with = "Option<Decimal>")]
    pub row_height: Option<String>,
    /// Each row's volume from bars that closed at or above their open.
    pub up: Vec<f64>,
    /// Each row's volume from bars that closed below their open.
    pub down: Vec<f64>,
    /// The busiest row.
    pub poc: usize,
    /// The busiest row's middle.
    #[schemars(with = "Option<Decimal>")]
    pub poc_price: Option<String>,
    /// The value area's first and last rows.
    pub value_area: [usize; 2],
    /// The value area's low edge.
    #[schemars(with = "Option<Decimal>")]
    pub val: Option<String>,
    /// The value area's high edge.
    #[schemars(with = "Option<Decimal>")]
    pub vah: Option<String>,
}

impl VolumeProfile {
    fn of(p: &Profile) -> Self {
        Self {
            low: price(p.low),
            row_height: price(p.row_height),
            up: p.up.clone(),
            down: p.down.clone(),
            poc: p.poc,
            poc_price: price(p.poc_price),
            value_area: p.value_area,
            val: price(p.val),
            vah: price(p.vah),
        }
    }
}

/// The drawings the kernel computes off a pane's bars.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct ComputedDrawings {
    pub drawings: Vec<ComputedDrawing>,
}

/// One computed drawing over its span of the pane's bars.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct ComputedDrawing {
    /// The drawing's id, `null` for an unsaved one.
    pub id: Option<String>,
    /// The first bar time of the span, UTC seconds; `null` with every figure when the latest anchor precedes
    /// the bars.
    pub from: Option<i64>,
    /// The last bar time of the span, UTC seconds.
    pub to: Option<i64>,
    #[serde(flatten)]
    pub figures: DrawingFigures,
}

/// A computed drawing's tool and its figures.
#[derive(serde::Serialize, schemars::JsonSchema)]
#[serde(tag = "tool", rename_all = "snake_case")]
pub enum DrawingFigures {
    /// The Linear Regression Channel: each line `[price at from, price at to]`; all `null` under 2 bars.
    RegressionTrend {
        /// The closes' least-squares line.
        #[schemars(with = "Option<[Option<Decimal>; 2]>")]
        base: Option<[Option<String>; 2]>,
        /// The base plus 2 standard errors.
        #[schemars(with = "Option<[Option<Decimal>; 2]>")]
        upper: Option<[Option<String>; 2]>,
        /// The base less 2 standard errors.
        #[schemars(with = "Option<[Option<Decimal>; 2]>")]
        lower: Option<[Option<String>; 2]>,
        /// 0 on a flat series.
        pearson_r: Option<f64>,
    },
    /// The volume-weighted mean of hlc3 from the anchor.
    AnchoredVwap {
        /// Each bar's time, UTC seconds.
        t: Option<Vec<i64>>,
        /// Each bar's VWAP, `null` until volume trades.
        #[schemars(with = "Option<Vec<Option<Decimal>>>")]
        v: Option<Vec<Option<String>>>,
    },
    /// The volume profile over the bars between the two anchors.
    FixedRangeVolumeProfile { profile: Option<VolumeProfile> },
    /// The volume profile from the anchor to the last bar.
    AnchoredVolumeProfile { profile: Option<VolumeProfile> },
}

/// One indicator bound to a chart pane, never its values: those are `get/indicators`'.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Binding {
    /// The binding's object id, a UUID.
    pub id: String,
    /// The node it reads at.
    pub node: String,
    pub definition: BoundDefinition,
    /// The series it draws, by name.
    pub series: Vec<String>,
}

/// A chart pane's bindings in bind order.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Bindings(pub Vec<Binding>);

/// What a binding computes and where it draws.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct BoundDefinition {
    /// The definition, `name@version`.
    pub id: String,
    /// The binding's parameters, as its catalog row's `schema` takes them.
    pub params: Value,
    /// The legend's short name, or a bound registered column's dataset.
    pub source: String,
    /// `overlay` or `subplot`.
    pub pane: String,
}

/// One binding read on its own node: the row and what it was computed from.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct BoundIndicator {
    #[serde(flatten)]
    pub binding: Binding,
    pub provenance: BindingProvenance,
}

/// What a binding's values were computed from.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct BindingProvenance {
    /// sha256 over the pane's bars, each row's little-endian `i64` time then five `f64` (o, h, l, c, v).
    pub bars_sha: String,
    /// The definition, `name@version`.
    pub definition: String,
    /// The binding's parameters, as `definition.params`.
    pub params: Value,
}

/// A Desk's risk allocation, still an `f64` field, as a decimal string.
fn capital_usd(dollars: f64) -> String {
    usd(taji_types::px::from_f64(dollars).unwrap_or_default())
}

/// The name a bound registered column draws under: `<name>.<column>`, the
/// dataset without its `series:` prefix.
pub(crate) fn series_name(record: &SeriesRecord) -> String {
    let name = record
        .dataset
        .strip_prefix(taji_trading::hub::store::CUSTOM)
        .unwrap_or(&record.dataset);
    format!("{name}.{}", record.column)
}

/// Lowercase-hex render of a digest.
pub fn hex64(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Where a subscription's bars came from, as `/ws/market`'s `status` frame
/// reads it. Not derived from the bars: only the data pipeline knows.
#[derive(Debug, Clone, PartialEq)]
pub struct Provenance {
    pub source: Option<Source>,
    /// The last refusal the pipeline reported for this subscription; its
    /// reason is the string the pane shows.
    pub error: Option<taji_brokerage::ReadError>,
    pub liveness: LivenessState,
    /// How late a `Delayed` feed's bars arrive, in seconds; `None` otherwise.
    pub delay_s: Option<i64>,
    /// The wall instant the last `AtomicLoad` or `BarUpdate` arrived. Staleness
    /// is the reader's subtraction, not a classification made here.
    pub last_tick_utc: Option<i64>,
    /// Which session the loaded bars cover, its wire word, from
    /// what the load DID, not from a filter it was asked for. `None` until a
    /// load stamps it.
    pub session: Option<&'static str>,
    /// Whether the prices are corporate-action adjusted. `None` where the
    /// source does not say.
    pub adjusted: Option<bool>,
    /// The spans `[from, to)` the series misses inside its history, which it
    /// fills itself.
    pub gaps: Vec<(i64, i64)>,
    /// Which provider answers each stretch of a composed history.
    pub segments: Vec<taji_brokerage::Segment>,
    /// Where older history ends: `"none"` once a read before the first row
    /// found nothing, `"refused"` once one was refused; `None` while it may go on.
    pub older: Option<&'static str>,
    /// The hub's words for a refused older read.
    pub older_error: Option<String>,
    /// Whether a daily equity's forming day carries no vendor day bar.
    pub partial: bool,
    /// The close of the trading day before the newest bar's, intraday.
    pub prev_close: Option<rust_decimal::Decimal>,
    /// Each provider that answered the subscription, history or live, in
    /// the order each first did.
    pub spent: Vec<ProviderId>,
}

impl Default for Provenance {
    fn default() -> Self {
        Self {
            source: None,
            error: None,
            liveness: LivenessState::Historical,
            delay_s: None,
            last_tick_utc: None,
            session: None,
            adjusted: None,
            gaps: Vec::new(),
            segments: Vec::new(),
            older: None,
            older_error: None,
            partial: false,
            prev_close: None,
            spent: Vec::new(),
        }
    }
}

impl Provenance {
    /// What `msg` says of its subscription's bars, heard at `now`; whether the
    /// record changed. `/ws/market`'s one writer.
    pub fn note(&mut self, msg: &crate::data::DataMessage, now: i64) -> bool {
        use crate::data::{BarSource, DataMessage};
        let was = self.clone();
        let mut spend = |provider: ProviderId| {
            if !self.spent.contains(&provider) {
                self.spent.push(provider);
            }
        };
        match msg {
            DataMessage::AtomicLoad {
                source: BarSource::Provider(provider),
                ..
            }
            | DataMessage::DeepHistory {
                source: BarSource::Provider(provider),
                ..
            }
            | DataMessage::BarUpdate { provider, .. } => spend(*provider),
            DataMessage::Segments { segments, .. } => {
                segments.iter().for_each(|segment| spend(segment.provider));
            }
            _ => {}
        }
        match msg {
            DataMessage::AtomicLoad { source, key, .. } => {
                self.source = Some(match source {
                    BarSource::Provider(provider) => Source::Provider(*provider),
                    BarSource::Store => Source::Store,
                });
                self.error = None;
                self.last_tick_utc = Some(now);
                // The history, the seed and the fold each read the key's
                // session.
                self.session = Some(key.session.wire());
                // A hub read is `split,spin-off`; a store read carries no
                // adjustment word to this path.
                self.adjusted = matches!(source, BarSource::Provider(_)).then_some(true);
                (self.older, self.older_error) = (None, None);
            }
            DataMessage::DeepHistory {
                bars,
                exhausted,
                refused,
                ..
            } => {
                if let Some(why) = refused {
                    (self.older, self.older_error) = (Some("refused"), Some(why.clone()));
                } else if *exhausted {
                    (self.older, self.older_error) = (Some("none"), None);
                } else if !bars.is_empty() {
                    (self.older, self.older_error) = (None, None);
                }
            }
            DataMessage::BarUpdate { provider, .. } => {
                self.source = Some(Source::Provider(*provider));
                self.last_tick_utc = Some(now);
            }
            DataMessage::LivenessUpdate { state, delay_s, .. } => {
                self.liveness = *state;
                self.delay_s = *delay_s;
            }
            DataMessage::Gaps { gaps, .. } => self.gaps.clone_from(gaps),
            DataMessage::Segments { segments, .. } => self.segments.clone_from(segments),
            DataMessage::Partial { partial, .. } => self.partial = *partial,
            DataMessage::PrevClose { prev_close, .. } => self.prev_close = *prev_close,
            DataMessage::Error { error, .. } => {
                self.source = Some(Source::Failed);
                self.error = Some(error.clone());
            }
            _ => {}
        }
        *self != was
    }
}

/// Which pipeline filled the series. `Failed` is a load that refused — the
/// bars on the pane, if any, are whatever it held before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Provider(ProviderId),
    Store,
    Failed,
}

impl Source {
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Provider(provider) => provider.wire(),
            Self::Store => "store",
            Self::Failed => "failed",
        }
    }
}

/// The wire's word for a liveness state: serde's snake_case rendering, which
/// is the one table the chip and `/ws/market`'s `status` both read.
#[must_use]
pub fn liveness_word(state: LivenessState) -> String {
    serde_json::to_value(state)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_else(|| "historical".to_string())
}

/// A chart's binding and its series handle.
pub type Drawn = (IndicatorRecord, Arc<Vec<Series>>);

/// One chart pane's nodes: what it is bound to, the bars it holds, the
/// indicator values it computed, and the annotations drawn on its symbol.
pub struct ChartNode {
    pub pane: PaneRecord,
    /// The pane's bars in the drawing's f64: a kernel build
    /// ([`Tree::from_desk_with`]) shares them while the engine's `bars_rev`
    /// holds, and converts the tail alone while its `history_rev` does
    /// ([`BarHandles`]); [`Tree::from_desk`] copies them.
    pub bars: Arc<[Bar]>,
    /// The engine's `history_rev` when [`Self::bars`] were read off it: equal
    /// at the same count, every bar time is the same
    /// ([`crate::series::stepped`] keys on it). `None` on a tree not read off
    /// an engine.
    pub history_rev: Option<u64>,
    /// Each bound indicator and the series the app computed for it over
    /// [`Self::bars`]. Empty series read as a node with no values — never as a
    /// recompute. The series are the store's handle, shared until it writes a row.
    pub indicators: Vec<Drawn>,
    pub annotations: Vec<Annotation>,
}

/// Which of a Desk's panes are charts, and nothing of them: what a `chart`
/// path routes through and a chart verb's answer names, read off a live Desk
/// ([`Tree::index_of`]) without building its tree, or off a built one
/// ([`Tree::index`]). The one routing rule both answer by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChartIndex {
    pub desk_id: DeskId,
    /// Pane-id ordered.
    pub pane_ids: Vec<u32>,
}

impl ChartIndex {
    #[must_use]
    pub fn new(desk_id: DeskId, mut pane_ids: Vec<u32>) -> Self {
        pane_ids.sort_unstable();
        Self { desk_id, pane_ids }
    }

    /// The full path of `pane_id`'s `node`: `desk/<id>/chart/<pane_id>/<node>`.
    #[must_use]
    pub fn chart_path(&self, pane_id: u32, node: &str) -> String {
        format!("desk/{}/chart/{pane_id}/{node}", self.desk_id)
    }

    /// The pane `path` names, when it names a chart node exactly — the verb
    /// path and the read path are the same path, so this is what a chart verb
    /// resolves its pane through.
    #[must_use]
    pub fn chart_pane(&self, path: &str) -> Option<u32> {
        let (pane_id, rest) = self.chart_route(tail(self.desk_id, path)?)?;
        rest.is_empty().then_some(pane_id)
    }

    /// Why `path` is no node when it is a `chart` path naming none of this
    /// Desk's several panes: the paths that are. `None` for any other path.
    #[must_use]
    pub fn unnamed_chart(&self, path: &str) -> Option<String> {
        let tail = tail(self.desk_id, path)?;
        let rest = tail.strip_prefix("chart")?;
        if self.pane_ids.len() < 2
            || !(rest.is_empty() || rest.starts_with('/'))
            || self.chart_route(tail).is_some()
        {
            return None;
        }
        let names: Vec<String> = self
            .pane_ids
            .iter()
            .map(|id| format!("chart/{id}"))
            .collect();
        Some(format!(
            "this Desk has {} panes; name one: {}",
            self.pane_ids.len(),
            names.join(", ")
        ))
    }

    /// The pane a `chart/…` tail names, and the node under it.
    fn chart_route<'a>(&self, tail: &'a str) -> Option<(u32, &'a str)> {
        let rest = tail.strip_prefix("chart")?;
        let rest = match rest {
            "" => "",
            _ => rest.strip_prefix('/')?,
        };
        if let [only] = self.pane_ids.as_slice() {
            // Its own pane named anyway is the same chart, as a verb's node takes it.
            let rest = match rest.split_once('/').unwrap_or((rest, "")) {
                (id, tail) if id.parse::<u32>().ok() == Some(*only) => tail,
                _ => rest,
            };
            return Some((*only, rest));
        }
        let (id, rest) = rest.split_once('/').unwrap_or((rest, ""));
        let pane_id: u32 = id.parse().ok()?;
        self.pane_ids.contains(&pane_id).then_some((pane_id, rest))
    }
}

impl ChartNode {
    /// The pane's whole visible span — the range a verb set, else the loaded bar
    /// extent.
    fn range(&self) -> Option<(i64, i64)> {
        if let Some(r) = self.pane.visible_range {
            return Some((r.start_utc, r.end_utc));
        }
        Some((self.bars.first()?.time, self.bars.last()?.time))
    }

    fn visible(&self) -> &[Bar] {
        match self.range() {
            Some((from, to)) => slice(&self.bars, Some(from), Some(to)),
            None => &self.bars,
        }
    }

    /// A caption's ticker, as a chart's header shows it.
    fn symbol(&self) -> String {
        self.pane
            .symbol
            .as_ref()
            .map_or_else(|| "—".to_string(), Subject::key)
    }

    fn timeframe(&self) -> String {
        self.pane
            .timeframe
            .map_or_else(|| "—".to_string(), |tf| tf.to_string())
    }

    /// `RKLB · 5m · 09:30–15:55 ET · 2 indicators`.
    fn caption(&self) -> String {
        format!(
            "{} · {} · {} · {} indicators",
            self.symbol(),
            self.timeframe(),
            et_span(self.range()),
            self.indicators.len(),
        )
    }

    fn indicator(&self, id: &str) -> Option<(usize, &Drawn)> {
        self.indicators
            .iter()
            .enumerate()
            .find(|(_, (record, _))| record.id.0.to_string() == id)
    }
}

/// The most of `DESK.md` the `desk/<id>` summary carries.
const SUMMARY_INSTRUCTIONS: usize = 12 * 1024;
const SUMMARY_DOCUMENTS: usize = 100;
const SUMMARY_NOTES: usize = 20;

/// What one [`Tree`] holds and what its build copied, [`Tree::cost`]'s answer.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TreeCost {
    pub bars: usize,
    /// The bars this build converted off the engines; the rest it shared or
    /// copied unconverted off a held handle.
    pub bars_copied: usize,
    pub indicator_points: usize,
    /// The indicator points this build made rather than shared.
    pub indicator_points_copied: usize,
    pub charts: usize,
}

impl std::fmt::Display for TreeCost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "bars={} copied={} points={} points_copied={} charts={}",
            self.bars,
            self.bars_copied,
            self.indicator_points,
            self.indicator_points_copied,
            self.charts
        )
    }
}

/// Each chart pane's bars as a tree last converted them, by Desk and pane,
/// with the engine's `bars_rev` and `history_rev` they were converted at: a
/// build reuses the `Arc` while `bars_rev` holds, and while `history_rev`
/// holds copies all but the held last bar and converts from it on
/// ([`Tree::from_desk_with`]).
#[derive(Default)]
pub struct BarHandles(HashMap<(DeskId, u32), Converted>);

/// A pane's bars as converted, and the engine's `(bars_rev, history_rev)` at
/// the time.
type Converted = (u64, u64, Arc<[Bar]>);

impl BarHandles {
    /// The panes held.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Drops every pane of `desk`: the Desk is gone.
    pub fn forget(&mut self, desk: DeskId) {
        self.0.retain(|(held, _), _| *held != desk);
    }
}

/// One Desk's whole tree.
pub struct Tree {
    desk_id: DeskId,
    /// The Desk's `desk.json`; `None` on a hand-assembled tree.
    meta: Option<DeskMeta>,
    /// The Desk's layout as `layout.json` holds it, and what boots the Desk
    /// back.
    record: LayoutRecord,
    /// What was written on the Desk, oldest first — `notes.jsonl`.
    notes: Vec<Note>,
    /// The Desk's directory, which `instructions` and `documents` are read
    /// from per request; `None` on a hand-assembled tree, which answers
    /// neither.
    path: Option<PathBuf>,
    /// Chart panes, pane-id ordered. One pane answers the short `chart/…`
    /// paths; several answer `chart/<pane_id>/…`.
    charts: Vec<ChartNode>,
    /// The bars this build converted off the engines rather than shared or
    /// copied unconverted off a held handle.
    bars_copied: usize,
    /// The trading lines drawn on each symbol, as `chart/objects` rows. The
    /// geometry stays in the objects — what is here is the id, the kind and the
    /// `trading/<account>/…` node each one projects.
    trading_objects: HashMap<String, Vec<Value>>,
    /// Each bound registered column and the dataset version it resolved to.
    /// Seated by [`Self::with_series`], which also draws them on their panes.
    series: Vec<(SeriesRecord, String)>,
    /// The price levels the Desk is watching, as it holds them.
    watches: Vec<Watch>,
    /// What the feed knows of each `meta.watchlist` symbol, seated by
    /// [`Self::with_watchlist`].
    quotes: HashMap<Subject, crate::watchlist::Quote>,
    /// What each continuous chart pane trades as, by pane id, else why it
    /// trades as nothing; a pane not held is still being read. Seated by
    /// [`Self::with_trades_as`].
    trades_as: HashMap<u32, Result<taji_brokerage::Instrument, String>>,
    /// The contract each continuous chart pane draws, where it draws one
    /// ([`Self::with_charted`]).
    charted: HashMap<u32, taji_brokerage::Instrument>,
    /// The chart panes the kernel is still reading history for
    /// ([`Self::with_loading`]).
    loading: HashSet<u32>,
    /// Why each chart pane's first load was refused, where it was
    /// ([`Self::with_refused`]).
    refused: HashMap<u32, String>,
    /// The display timezone the watches' schedules are read in, seated by
    /// [`Self::with_zone`].
    zone: String,
    /// The dataset cache the Desk's spend is summed over, and the state dir
    /// whose data budget the summary alone reads; seated by [`Self::with_data`].
    store: Option<Store>,
    budget_under: Option<PathBuf>,
    /// `(undo, redo)`: whether the Desk's next `chart/undo` and `chart/redo`
    /// act, seated by [`Self::with_undo`]; both false off the active Desk.
    undo: (bool, bool),
    /// Each streamed custom binding's short name and pane word, by id, as the
    /// store's look has them ([`Self::with_indicators`]), or as a loaded
    /// snapshot pinned them.
    looks: HashMap<ObjectId, (String, String)>,
    /// The native definition each live binding bound, by id.
    defs: HashMap<ObjectId, &'static taji_indicators::defs::Def>,
    /// The indicator points this build made rather than took as a handle.
    points_copied: usize,
    /// Every study run since boot ([`Self::with_studies`]).
    studies: crate::study::runs::Runs,
}

impl Tree {
    #[must_use]
    pub fn new(desk_id: DeskId) -> Self {
        Self {
            desk_id,
            meta: None,
            record: desks_dir::empty_layout(),
            notes: Vec::new(),
            path: None,
            charts: Vec::new(),
            bars_copied: 0,
            trading_objects: HashMap::new(),
            series: Vec::new(),
            watches: Vec::new(),
            quotes: HashMap::new(),
            trades_as: HashMap::new(),
            charted: HashMap::new(),
            loading: HashSet::new(),
            refused: HashMap::new(),
            // The kernel's default display timezone, until [`Self::with_zone`].
            zone: "America/New_York".into(),
            store: None,
            budget_under: None,
            undo: (false, false),
            looks: HashMap::new(),
            defs: HashMap::new(),
            points_copied: 0,
            studies: crate::study::runs::Runs::default(),
        }
    }

    #[must_use]
    pub fn with_undo(mut self, undo: (bool, bool)) -> Self {
        self.undo = undo;
        self
    }

    /// The dataset cache, and the state dir holding the device's data budget.
    #[must_use]
    pub fn with_data(mut self, store: Store, state: Option<PathBuf>) -> Self {
        self.store = Some(store);
        self.budget_under = state;
        self
    }

    #[must_use]
    pub fn with_meta(mut self, meta: DeskMeta) -> Self {
        self.meta = Some(meta);
        self
    }

    /// The notes on a tree assembled by hand; a [`Self::from_desk`] tree
    /// carries the Desk's own.
    #[must_use]
    pub fn with_notes(mut self, notes: &[Note]) -> Self {
        self.notes = notes.to_vec();
        self
    }

    /// The watches on a tree assembled by hand; a [`Self::from_desk`] tree
    /// carries the Desk's own.
    #[cfg(test)]
    #[must_use]
    pub fn with_watches(mut self, watches: &[Watch]) -> Self {
        self.watches = watches.to_vec();
        self
    }

    /// The studies run since boot; a Desk's stored ones are read off its path.
    #[must_use]
    pub fn with_studies(mut self, studies: crate::study::runs::Runs) -> Self {
        self.studies = studies;
        self
    }

    /// The Desk's directory, when it has one.
    #[must_use]
    pub fn with_path(mut self, path: Option<PathBuf>) -> Self {
        self.path = path;
        self
    }

    /// The app's trading lines, so `chart/objects` lists what is actually on
    /// the pane. Every symbol's set is taken; a chart reads its own.
    #[must_use]
    pub fn with_trading_objects(mut self, objects: &HashMap<String, ChartObjectState>) -> Self {
        self.trading_objects = objects
            .iter()
            .map(|(symbol, state)| (symbol.clone(), object_rows(state)))
            .collect();
        self
    }

    /// The display timezone (`ui/display_tz`) a watch's schedule is read in.
    #[must_use]
    pub fn with_zone(mut self, zone: &str) -> Self {
        self.zone = zone.to_string();
        self
    }

    /// What the feed knows of each listed symbol; one it has not seen reads
    /// every figure `null`.
    #[must_use]
    pub fn with_watchlist(
        mut self,
        of: impl Fn(&Subject) -> Option<crate::watchlist::Quote>,
    ) -> Self {
        let symbols = self.meta.iter().flat_map(|meta| meta.watchlist.iter());
        self.quotes = symbols
            .filter_map(|row| match row {
                taji_pane_layout::Listed::Item(item) => Some((item.clone(), of(item)?)),
                taji_pane_layout::Listed::Section(_) => None,
            })
            .collect();
        self
    }

    /// What each chart pane trades as, as the kernel last read it.
    #[must_use]
    pub fn with_trades_as(
        mut self,
        of: impl Fn(u32) -> Option<Result<taji_brokerage::Instrument, String>>,
    ) -> Self {
        let panes = self.charts.iter().map(|chart| chart.pane.pane_id);
        self.trades_as = panes.filter_map(|id| Some((id, of(id)?))).collect();
        self
    }

    /// The contract each chart pane draws in place of its continuous: one no
    /// provider serves bars of.
    #[must_use]
    pub fn with_charted(mut self, of: impl Fn(u32) -> Option<taji_brokerage::Instrument>) -> Self {
        let panes = self.charts.iter().map(|chart| chart.pane.pane_id);
        self.charted = panes.filter_map(|id| Some((id, of(id)?))).collect();
        self
    }

    /// The chart panes the kernel is still reading history for.
    #[must_use]
    pub fn with_loading(mut self, loading: impl Fn(u32) -> bool) -> Self {
        let panes = self.charts.iter().map(|chart| chart.pane.pane_id);
        self.loading = panes.filter(|&id| loading(id)).collect();
        self
    }

    /// Why each chart pane's first load was refused, where it was.
    #[must_use]
    pub fn with_refused(mut self, of: impl Fn(u32) -> Option<String>) -> Self {
        let panes = self.charts.iter().map(|chart| chart.pane.pane_id);
        self.refused = panes.filter_map(|id| Some((id, of(id)?))).collect();
        self
    }

    /// What this tree holds and what its build copied: the bars (and how many
    /// of them it converted) and indicator points across its chart panes (and
    /// how many it made rather than shared), and the chart panes.
    #[must_use]
    pub fn cost(&self) -> TreeCost {
        TreeCost {
            bars: self.charts.iter().map(|chart| chart.bars.len()).sum(),
            bars_copied: self.bars_copied,
            indicator_points: self
                .charts
                .iter()
                .flat_map(|chart| &chart.indicators)
                .flat_map(|(_, series)| series.iter())
                .map(|series| series.points.len())
                .sum(),
            indicator_points_copied: self.points_copied,
            charts: self.charts.len(),
        }
    }

    /// Each binding the kernel streams reads its series off `store`, which
    /// the pane no longer computes, and a custom one its name and pane.
    #[must_use]
    pub fn with_indicators(mut self, store: &crate::indicators::Store) -> Self {
        let built = store.points_built();
        for chart in &mut self.charts {
            for (record, series) in &mut chart.indicators {
                if let Some(streamed) = store.series(record.id) {
                    *series = streamed;
                }
                // A registered column's look names no definition; it reads
                // its dataset off its params.
                if let Some(read) = store.read(record.id)
                    && !read.look.definition.is_empty()
                {
                    let look = (read.look.name.clone(), read.look.pane.to_string());
                    self.looks.insert(record.id, look);
                }
            }
        }
        self.points_copied += store.points_built() - built;
        self
    }

    /// The Desk's bound registered columns: each row becomes an
    /// [`IndicatorRecord`] on its pane, stepped over that pane's bars, so it
    /// reads back through the indicator node with no shape of its own. A row
    /// naming a pane this Desk no longer has draws nothing and still lists at
    /// `series`.
    #[must_use]
    pub fn with_series(mut self, bound: &[(SeriesRecord, crate::series::Bound)]) -> Self {
        for (record, resolved) in bound {
            self.series
                .push((record.clone(), resolved.dataset_id.clone()));
            let Some(chart) = self
                .charts
                .iter_mut()
                .find(|c| c.pane.pane_id == record.pane_id)
            else {
                continue;
            };
            let (series, drawn) = crate::series::stepped(
                &series_name(record),
                resolved,
                &chart.bars,
                chart.history_rev,
            );
            self.points_copied += drawn;
            chart.indicators.push((
                IndicatorRecord {
                    id: record.id,
                    snapshot: IndicatorBindingSnapshot {
                        definition: format!("series:{}", record.dataset),
                        params: json!({
                            "dataset": record.dataset,
                            "column": record.column,
                        }),
                    },
                    z_index: 0,
                    visible: true,
                    locked: false,
                },
                series,
            ));
        }
        self
    }

    /// The tree a live Desk reads as — the same nodes, assembled from the
    /// pane records the persistence layer captures, each pane's loaded bar
    /// buffer and the annotations on its symbol. An indicator's series is
    /// empty until [`Self::with_indicators`]. Every pane's bars are a fresh
    /// copy; the kernel builds through [`Self::from_desk_with`].
    #[must_use]
    pub fn from_desk(desk: &Desk) -> Self {
        Self::from_desk_with(desk, &mut BarHandles::default())
    }

    /// [`Self::from_desk`], converting a pane's bars only when its engine's
    /// `bars_rev` moved since `handles` last held them, only from the held
    /// last bar on while its `history_rev` held, and dropping from `handles`
    /// the panes this Desk no longer has.
    #[must_use]
    pub fn from_desk_with(desk: &Desk, handles: &mut BarHandles) -> Self {
        let (meta, mut record) = taji_pane_layout::persist::capture(desk);
        // The live viewport, which `capture` records only for a frozen
        // pane — `chart/view` is the range the trader is looking at, and a
        // snapshot boots back to it. The load's own fit is no range: the
        // window opens on its default frame.
        let views = taji_pane_layout::capture_pane_view_snapshots(desk);
        let grid = desk.layout.as_grid();
        let mut bars_copied = 0;
        let mut held = Vec::new();
        let mut defs = HashMap::new();
        for pane in &mut record.panes {
            if let Some(view) = views.iter().find(|v| v.pane_id == pane.pane_id) {
                let fit = grid
                    .and_then(|g| g.chart_pane(pane.pane_id))
                    .is_some_and(|cp| cp.engine_ref().auto_anchored_to_latest());
                pane.visible_range =
                    view.visible_range
                        .filter(|_| !fit)
                        .map(|r| VisibleRangeRecord {
                            start_utc: r.start_utc,
                            end_utc: r.end_utc,
                        });
            }
        }
        let charts = record
            .panes
            .iter()
            .filter(|pane| pane.kind == PaneKindRecord::Chart)
            .cloned()
            .map(|pane| {
                let chart_pane = grid.and_then(|g| g.chart_pane(pane.pane_id));
                if let Some(cp) = chart_pane {
                    let engine = cp.engine_ref();
                    defs.extend(
                        (engine.chart_objects().objects.values())
                            .filter_map(|o| o.as_any().downcast_ref::<IndicatorBinding>())
                            .filter_map(|b| Some((b.id, b.def?))),
                    );
                }
                let history_rev = chart_pane.map(|cp| cp.engine_ref().history_rev());
                let bars = chart_pane.map_or_else(Arc::default, |cp| {
                    let engine = cp.engine_ref();
                    let key = (desk.id, pane.pane_id);
                    held.push(key);
                    let revs = (engine.bars_rev(), engine.history_rev());
                    // The tree's bars are the drawing's f64.
                    let convert = |b: &taji_types::OHLCV| Bar {
                        time: b.time,
                        open: px::to_f64(b.open),
                        high: px::to_f64(b.high),
                        low: px::to_f64(b.low),
                        close: px::to_f64(b.close),
                        volume: px::to_f64(b.volume),
                    };
                    let bars: Arc<[Bar]> = match handles.0.get(&key) {
                        Some((rev, _, bars)) if *rev == revs.0 => return Arc::clone(bars),
                        // Every bar before the held last one holds: copy them,
                        // convert from it on (a forming tick's one, a close's two).
                        Some((_, history, kept))
                            if *history == revs.1
                                && !kept.is_empty()
                                && kept.len() <= engine.bars().len() =>
                        {
                            let prefix = kept.len() - 1;
                            let tail = &engine.bars()[prefix..];
                            let mut bars = Vec::with_capacity(engine.bars().len());
                            bars.extend_from_slice(&kept[..prefix]);
                            bars.extend(tail.iter().map(convert));
                            bars_copied += tail.len();
                            Arc::from(bars)
                        }
                        _ => {
                            // A `Vec` first: an `Arc<[Bar]>` filled straight off
                            // the iterator costs a third more a bar in a debug
                            // build.
                            let bars: Vec<Bar> = engine.bars().iter().map(convert).collect();
                            bars_copied += bars.len();
                            Arc::from(bars)
                        }
                    };
                    handles.0.insert(key, (revs.0, revs.1, Arc::clone(&bars)));
                    bars
                });
                let annotations = pane
                    .symbol
                    .as_ref()
                    .and_then(|s| record.annotations.get(&s.to_string()))
                    .cloned()
                    .unwrap_or_default();
                let indicators = pane
                    .indicators
                    .iter()
                    .map(|record| (record.clone(), Arc::default()))
                    .collect();
                ChartNode {
                    pane,
                    bars,
                    history_rev,
                    indicators,
                    annotations,
                }
            })
            .collect();
        handles
            .0
            .retain(|key, _| key.0 != desk.id || held.contains(key));
        Self {
            desk_id: desk.id,
            meta: Some(meta),
            record,
            notes: desk.notes.clone(),
            path: None,
            charts,
            bars_copied,
            trading_objects: HashMap::new(),
            series: Vec::new(),
            watches: desk.watches.clone(),
            quotes: HashMap::new(),
            trades_as: HashMap::new(),
            charted: HashMap::new(),
            loading: HashSet::new(),
            refused: HashMap::new(),
            // The kernel's default display timezone, until [`Self::with_zone`].
            zone: "America/New_York".into(),
            store: None,
            budget_under: None,
            undo: (false, false),
            looks: HashMap::new(),
            defs,
            points_copied: 0,
            studies: crate::study::runs::Runs::default(),
        }
    }

    /// This tree's [`ChartIndex`], off its built charts.
    #[must_use]
    pub fn index(&self) -> ChartIndex {
        ChartIndex::new(
            self.desk_id,
            self.charts.iter().map(|c| c.pane.pane_id).collect(),
        )
    }

    /// A live Desk's [`ChartIndex`], with no tree built. The chart panes are
    /// the ones [`Self::from_desk`] builds `charts` from: `capture_panes`
    /// records a `PaneRecord` per pane and only a [`taji_chart::ChartPane`]
    /// takes `PaneKindRecord::Chart`.
    #[must_use]
    pub fn index_of(desk: &Desk) -> ChartIndex {
        let pane_ids = desk.layout.as_grid().map_or_else(Vec::new, |grid| {
            grid.panes_iter()
                .filter(|(_, pane)| {
                    pane.as_any()
                        .downcast_ref::<taji_chart::ChartPane>()
                        .is_some()
                })
                .map(|(pane_id, _)| pane_id)
                .collect()
        });
        ChartIndex::new(desk.id, pane_ids)
    }

    /// [`ChartIndex::chart_path`] off this tree.
    #[must_use]
    pub fn chart_path(&self, pane_id: u32, node: &str) -> String {
        self.index().chart_path(pane_id, node)
    }

    /// [`Self::chart_path`]'s rule over a live Desk rather than a built
    /// tree — what the app broadcasts a chart change under, before any tree is
    /// assembled.
    #[must_use]
    pub fn chart_path_in(desk: &Desk, pane_id: u32, node: &str) -> String {
        Self::index_of(desk).chart_path(pane_id, node)
    }

    /// [`ChartIndex::chart_pane`] off this tree.
    #[must_use]
    pub fn chart_pane(&self, path: &str) -> Option<u32> {
        self.index().chart_pane(path)
    }

    /// [`ChartIndex::unnamed_chart`] off this tree.
    #[must_use]
    pub fn unnamed_chart(&self, path: &str) -> Option<String> {
        self.index().unnamed_chart(path)
    }

    /// One line about the node at `path`, or `None` for a path this tree has no
    /// node at.
    #[must_use]
    pub fn describe(&self, path: &str) -> Option<String> {
        let tail = self.tail(path)?;
        if tail.is_empty() {
            return Some(
                self.charts
                    .first()
                    .map_or_else(|| "no chart".to_string(), ChartNode::caption),
            );
        }
        match tail {
            "meta" => {
                let meta = self.meta.as_ref()?;
                return Some(format!(
                    "{} · last active {}",
                    meta.name.as_deref().unwrap_or("untitled"),
                    stamp(Some(meta.last_active.timestamp())),
                ));
            }
            "layout" => {
                let DeskLayoutRecord::Tree(tree) = &self.record.layout else {
                    return Some("empty".to_string());
                };
                return Some(format!(
                    "tree · {} panes · chart pane {}",
                    tree.panes().len(),
                    self.record
                        .chart_pane_id
                        .map_or_else(|| "—".to_string(), |id| id.to_string()),
                ));
            }
            "notes" => return Some(format!("{} notes", self.notes.len())),
            "series" => {
                return Some(format!("{} bound series", self.series.len()));
            }
            "watchlist" => {
                let symbols = self.watchlist().iter();
                let symbols =
                    symbols.filter(|row| matches!(row, taji_pane_layout::Listed::Item(_)));
                return Some(format!("{} symbols", symbols.count()));
            }
            "layouts" => return Some(format!("{} layouts", self.record.layouts.len())),
            "symbol_notes" => return Some(format!("{} symbol notes", self.symbol_notes().len())),
            "watches" => {
                let fired = self.watches.iter().filter(|w| !w.fires.is_empty()).count();
                return Some(format!("{} watches, {fired} fired", self.watches.len()));
            }
            "instructions" => {
                let text = desks_dir::read_instructions(self.path.as_deref()?);
                return Some(format!("{} bytes", text.len()));
            }
            "documents" => {
                let documents = desks_dir::documents(self.path.as_deref()?);
                return Some(format!("{} documents", documents.len()));
            }
            "studies" => {
                let studies = self.studies.list(self.desk_id, self.path.as_deref()).0;
                let running = (studies.iter())
                    .filter(|s| s.state == crate::study::runs::RunState::Running)
                    .count();
                return Some(format!("{} studies, {running} running", studies.len()));
            }
            "tables" => {
                let tables = crate::study::runs::tables(self.path.as_deref()?).0;
                return Some(format!("{} tables", tables.len()));
            }
            _ => {}
        }
        if let Some(id) = tail.strip_prefix("watches/") {
            let watch = self.watch(id)?;
            let what = match &watch.trigger {
                Trigger::Instant { calendar, .. } => format!(
                    "{} on {}",
                    watch.message(),
                    json!(calendar).as_str().unwrap_or_default()
                ),
                Trigger::Level { .. } => watch.message(),
            };
            let state = json!(watch.state);
            return Some(match watch.fires.last() {
                Some(fired) => format!(
                    "{what} · {} · fired {}{}",
                    state.as_str().unwrap_or_default(),
                    stamp(Some(fired.at_utc)),
                    fired
                        .price
                        .map_or_else(String::new, |p| format!(" at {p:.2}")),
                ),
                None => format!("{what} · {}", state.as_str().unwrap_or_default()),
            });
        }
        if let Some(name) = tail.strip_prefix("documents/") {
            let (bytes, _, _) = desks_dir::document(self.path.as_deref()?, &unescape(name), None)?;
            return Some(format!("{bytes} bytes"));
        }
        let (chart, node) = self.chart_route(tail)?;
        let (node, query) = split_query(node);
        Some(match node {
            "" => chart.caption(),
            "view" => {
                let visible = chart.visible();
                let prices = price_range(visible).map_or_else(
                    || "no prices".to_string(),
                    |(low, high)| format!("{low:.2}–{high:.2}"),
                );
                format!(
                    "{} · {} · {} · {} bars · {prices}",
                    chart.symbol(),
                    chart.timeframe(),
                    et_span(chart.range()),
                    visible.len(),
                )
            }
            "indicators" => format!("{} indicators", chart.indicators.len()),
            "drawings/values" => format!(
                "{} drawings computed",
                chart
                    .annotations
                    .iter()
                    .filter(|a| computed_tool(a).is_some())
                    .count()
            ),
            "profile" => {
                let (from, to) = range_query(query);
                format!("profile over {} bars", slice(&chart.bars, from, to).len())
            }
            "objects" => match self.lines(chart).len() {
                0 => format!("{} annotations", chart.annotations.len()),
                lines => format!(
                    "{} annotations · {lines} trading lines",
                    chart.annotations.len()
                ),
            },
            _ => {
                if let Some(id) = node.strip_prefix("indicators/") {
                    let (slot, (record, series)) = chart.indicator(id)?;
                    let (name, pane) = self.short_and_pane(record);
                    let points = series.first().map_or(0, |s| valid(s).count());
                    let last = series
                        .first()
                        .and_then(|s| valid(s).last())
                        .map_or_else(|| "—".to_string(), |(_, v)| format!("{v:.2}"));
                    format!(
                        "{}  {}{} · {pane} · {points} pts · last {last}",
                        letter(slot),
                        name,
                        params_word(&record.snapshot.params),
                    )
                } else {
                    let id = node.strip_prefix("objects/")?;
                    let annotation = chart
                        .annotations
                        .iter()
                        .find(|a| a.id.0.to_string() == id)?;
                    match &annotation.label {
                        Some(label) => format!("{} · {label}", primitive_kind(annotation)),
                        None => primitive_kind(annotation),
                    }
                }
            }
        })
    }

    /// The body of the node at `path`, or `None` for a path this tree has no
    /// node at. `notes` takes a range, `notes?from=<utc>&to=<utc>`, either
    /// bound optional, plus `author=`, which is what bounds a month of a
    /// seat's telemetry to the day being read.
    #[must_use]
    pub fn read(&self, path: &str) -> Option<Value> {
        self.read_serving(path, &|_| None).map(|(body, _)| body)
    }

    /// [`Self::read`] and each Desk custom or written plugin version whose
    /// figure the body serves: a table's `yours` column, a run's table's, a
    /// watchlist `tool` column over one, and a watchlist `product` column
    /// over a product `written` names.
    #[must_use]
    pub fn read_serving(
        &self,
        path: &str,
        written: crate::wire::data::WrittenOf<'_>,
    ) -> Option<(Value, Vec<crate::wire::Served>)> {
        let tail = self.tail(path)?;
        let dir = self.path.as_deref();
        if tail == "tables" {
            let mut tables = crate::study::runs::tables(dir?);
            let yours = crate::table::badged(&mut tables.0, dir?, self.desk_id);
            return Some((to_wire(tables), yours));
        }
        if let Some(id) = tail.strip_prefix("tables/") {
            let id = uuid::Uuid::parse_str(id).ok()?;
            let mut table = self.studies.read_table(self.desk_id, dir?, id)?;
            let yours = crate::table::badged(std::slice::from_mut(&mut table), dir?, self.desk_id);
            return Some((to_wire(table), yours));
        }
        if let Some(id) = tail.strip_prefix("playbooks/runs/") {
            let id = uuid::Uuid::parse_str(id).ok()?.to_string();
            let (run, yours) = crate::playbooks::read_back(&self.studies, self.desk_id, dir?, &id)?;
            return Some((to_wire(run), yours));
        }
        if tail == "watchlist" {
            let lists = self.meta.as_ref().map(|meta| meta.watchlists.clone());
            let (rows, yours) = self.watchlist_rows(written);
            let node = crate::watchlist::node(&lists.unwrap_or_default(), self.watchlist(), rows);
            return Some((node, yours));
        }
        Some((self.read_node(path, tail)?, Vec::new()))
    }

    /// Why the table at `path` failed, where nothing of it is stored.
    #[must_use]
    pub fn failed_table(&self, path: &str) -> Option<String> {
        let id = self.tail(path)?.strip_prefix("tables/")?;
        self.studies.table_run(self.desk_id, id)?.reason
    }

    /// [`Self::read`] of every node that serves no Desk custom's figure.
    fn read_node(&self, path: &str, tail: &str) -> Option<Value> {
        if tail.is_empty() {
            let mut root = json!({
                "desk": self.desk_id.to_string(),
                "meta": self.read_meta().unwrap_or(Value::Null),
                "layout": to_wire(self.arrangement()),
                "notes": self.read_notes(),
            });
            match self.charts.len() {
                1 => {
                    root["chart"] = self.read_chart(&self.charts[0], "")?;
                }
                _ => {
                    let mut panes = serde_json::Map::new();
                    for chart in &self.charts {
                        panes.insert(chart.pane.pane_id.to_string(), self.read_chart(chart, "")?);
                    }
                    root["charts"] = Value::Object(panes);
                }
            }
            return Some(root);
        }
        match tail {
            "meta" => return self.read_meta(),
            "layout" => return Some(to_wire(self.arrangement())),
            "notes" => return Some(self.read_notes()),
            "series" => return Some(crate::wire::to_wire(self.series_bindings())),
            "watches" => return Some(to_wire(self.watch_rows())),
            "layouts" => return Some(self.read_layouts()),
            "symbol_notes" => return Some(crate::symbol_notes::node(self.symbol_notes(), None)),
            "instructions" => {
                let text = desks_dir::read_instructions(self.path.as_deref()?);
                return Some(crate::wire::to_wire(Instructions { text }));
            }
            "documents" => return Some(to_wire(Documents(document_rows(self.path.as_deref()?)))),
            "undo" => {
                return Some(to_wire(Undoable {
                    undo: self.undo.0,
                    redo: self.undo.1,
                }));
            }
            _ => {}
        }
        if let Some(query) = tail.strip_prefix("notes?") {
            return self.read_notes_bounded(query);
        }
        if let Some(query) = tail.strip_prefix("symbol_notes?") {
            // Spelled as `add` stores it, so `equity:spy` reads `equity:SPY`'s notes.
            let symbols = word(query, "symbols")
                .map(|raw| taji_brokerage::parse_symbols(&unescape(raw)))
                .transpose()
                .ok()?
                .map(|items| items.iter().map(Subject::to_string).collect::<Vec<_>>());
            return Some(crate::symbol_notes::node(
                self.symbol_notes(),
                symbols.as_deref(),
            ));
        }
        if let Some(id) = tail.strip_prefix("watches/") {
            return Some(to_wire(self.watch_row(self.watch(id)?)));
        }
        if let Some(id) = tail.strip_prefix("layouts/") {
            let id = self.layout_slot(id)?.id;
            let layouts = self.read_layouts();
            return layouts
                .as_array()?
                .iter()
                .find(|row| row["id"] == id)
                .cloned();
        }
        if let Some(id) = tail.strip_prefix("drawings/") {
            return self.read_drawing(id);
        }
        if tail.starts_with("documents/") {
            return self.document(path)?.ok().map(to_wire);
        }
        let (chart, node) = self.chart_route(tail)?;
        self.read_chart(chart, node)
    }

    #[must_use]
    pub fn desk_id(&self) -> DeskId {
        self.desk_id
    }

    fn layout_slot(&self, id: &str) -> Option<&taji_pane_layout::persist::LayoutSlot> {
        let id: u32 = id.parse().ok()?;
        self.record.layouts.iter().find(|slot| slot.id == id)
    }

    /// The annotation `id` on any symbol of the Desk, with its symbol.
    fn drawing(&self, id: &str) -> Option<(&String, &Annotation)> {
        self.record.annotations.iter().find_map(|(symbol, drawn)| {
            drawn
                .iter()
                .find(|a| a.id.0.to_string() == id)
                .map(|a| (symbol, a))
        })
    }

    /// `drawings/<oid>`: the annotation, its symbol, and the layouts whose
    /// panes show that symbol.
    fn read_drawing(&self, id: &str) -> Option<Value> {
        let (symbol, annotation) = self.drawing(id)?;
        let layouts: Vec<u32> = self
            .record
            .layouts
            .iter()
            .filter(|slot| {
                let panes = slot
                    .shelved
                    .as_ref()
                    .map_or(&self.record.panes, |shelf| &shelf.panes);
                panes.iter().any(|pane| {
                    pane.symbol
                        .as_ref()
                        .is_some_and(|s| s.to_string() == *symbol)
                })
            })
            .map(|slot| slot.id)
            .collect();
        Some(to_wire(DrawingRead {
            symbol: symbol.clone(),
            annotation: DrawnAnnotation(annotation.clone()),
            layouts,
        }))
    }

    /// `desk/<id>` as the list points at it: the Desk's identity, the head of
    /// its instructions, its documents and last notes, and what its panes
    /// show — capped, so one read of it is always small. `None` for any path
    /// but the Desk's own.
    #[must_use]
    pub fn summary(&self, path: &str, active: bool) -> Option<DeskSummary> {
        if !self.tail(path)?.is_empty() {
            return None;
        }
        let mut instructions = self
            .path
            .as_deref()
            .map(desks_dir::read_instructions)
            .unwrap_or_default();
        let mut cut = instructions.len().min(SUMMARY_INSTRUCTIONS);
        while !instructions.is_char_boundary(cut) {
            cut -= 1;
        }
        let truncated = cut < instructions.len();
        instructions.truncate(cut);
        let mut documents = self.path.as_deref().map(document_rows).unwrap_or_default();
        documents.truncate(SUMMARY_DOCUMENTS);
        let notes = &self.notes[self.notes.len().saturating_sub(SUMMARY_NOTES)..];
        let meta = self.meta.as_ref();
        let spend = self
            .store
            .as_ref()
            .map(|store| store.spend())
            .unwrap_or_default();
        Some(DeskSummary {
            id: self.desk_id,
            name: meta.and_then(|m| m.name.clone()),
            path: self.path.as_ref().map(|p| p.display().to_string()),
            created_at: meta.map(|m| m.created_at),
            last_active: meta.map(|m| m.last_active.timestamp()),
            active,
            capital_allocation: capital_usd(meta.map_or(0.0, |m| m.capital_allocation)),
            data_budget: usd((self.budget_under.as_deref())
                .map(crate::data::budget::ceiling)
                .unwrap_or_default()),
            data_spend: DataSpend {
                spent_usd: usd(spend),
            },
            instructions,
            truncated,
            documents,
            notes: notes.to_vec(),
            layout: LayoutSummary {
                panes: self.record.panes.len(),
                symbols: (self.record.panes.iter())
                    .filter_map(|pane| pane.symbol.clone())
                    .collect(),
            },
            fields: BTreeMap::new(),
        })
    }

    /// Each bound registered column: what it draws, where, and which dataset
    /// version answered at the last bind.
    fn series_bindings(&self) -> SeriesBindings {
        SeriesBindings(
            self.series
                .iter()
                .map(|(record, dataset_id)| SeriesBinding {
                    id: record.id.0.to_string(),
                    node: self.chart_path(record.pane_id, &format!("indicators/{}", record.id.0)),
                    pane_id: record.pane_id,
                    dataset: record.dataset.clone(),
                    column: record.column.clone(),
                    dataset_id: dataset_id.clone(),
                })
                .collect(),
        )
    }

    fn symbol_notes(&self) -> &[taji_pane_layout::SymbolNote] {
        self.meta
            .as_ref()
            .map_or(&[], |meta| meta.symbol_notes.as_slice())
    }

    fn watchlist(&self) -> &[taji_pane_layout::Listed] {
        self.meta
            .as_ref()
            .map_or(&[], |meta| meta.watchlist.as_slice())
    }

    /// The active list's rows: a section by its name, a symbol with its
    /// instrument, [`crate::watchlist::figures`] and each added column's cell
    /// ([`crate::reach`]); and each Desk custom or written plugin version a
    /// `tool` column serves ([`crate::table::Table::served`]), and the
    /// version `written` names a `product` column's product served by.
    fn watchlist_rows(
        &self,
        written: crate::wire::data::WrittenOf<'_>,
    ) -> (Vec<WatchlistRow>, Vec<crate::wire::Served>) {
        use taji_pane_layout::{ProductColumn, ToolColumn, WatchColumn};
        enum Added<'a> {
            Product(&'a ProductColumn),
            Tool(&'a ToolColumn, Option<Arc<crate::table::Table>>),
        }
        let reach = self.studies.reach();
        let columns = (self.meta.as_ref()).map_or(&[][..], |meta| &meta.watchlists.columns);
        let added: Vec<Added> = (columns.iter())
            .filter_map(|column| match column {
                WatchColumn::Figure(_) => None,
                WatchColumn::Product { product } => Some(Added::Product(product)),
                WatchColumn::Tool { tool } => {
                    let dir = self.path.as_deref();
                    let table = dir.and_then(|dir| reach.table(self.desk_id, dir, &tool.table));
                    Some(Added::Tool(tool, table))
                }
            })
            .collect();
        let yours = (added.iter())
            .filter_map(|column| match column {
                Added::Tool(tool, Some(table)) => table.served(&tool.column, self.desk_id),
                Added::Product(product) => {
                    let (name, hosts, added) = written(&product.name)?;
                    let reach = crate::badge::reach(&name, &hosts, &added);
                    Some(crate::wire::Served::Written { name, reach })
                }
                Added::Tool(_, None) => None,
            })
            .collect();
        let rows = self
            .watchlist()
            .iter()
            .map(|row| {
                let item = match row {
                    taji_pane_layout::Listed::Section(section) => {
                        return WatchlistRow::Section(WatchlistSection {
                            symbol: row.to_string(),
                            section: section.clone(),
                        });
                    }
                    taji_pane_layout::Listed::Item(item) => item,
                };
                let quote = self.quotes.get(item).cloned().unwrap_or_default();
                let instrument = instrument_spec(item);
                WatchlistRow::Symbol(Box::new(WatchlistSymbol {
                    symbol: item.to_string(),
                    class: match &instrument {
                        InstrumentSpec::Classed(classed) => Some(classed.class.clone()),
                        InstrumentSpec::Unclassed(_) => None,
                    },
                    instrument,
                    figures: crate::watchlist::figures(&quote),
                    added: (added.iter())
                        .map(|column| match column {
                            Added::Product(product) => reach.product(product, item),
                            Added::Tool(tool, table) => (table.as_deref()).and_then(|table| {
                                crate::reach::cell(table, &tool.column, &item.to_string())
                            }),
                        })
                        .collect(),
                    added_refused: (added.iter())
                        .map(|column| match column {
                            Added::Product(product) => reach.refused(product, item),
                            Added::Tool(..) => None,
                        })
                        .collect(),
                }))
            })
            .collect();
        (rows, yours)
    }

    fn watch(&self, id: &str) -> Option<&Watch> {
        self.watches.iter().find(|w| w.id.to_string() == id)
    }

    fn watch_rows(&self) -> Watches {
        Watches(self.watches.iter().map(|w| self.watch_row(w)).collect())
    }

    fn watch_row(&self, watch: &Watch) -> WatchRow {
        // A level's, a move's or an instant's members, null where it has none.
        let mut row = WatchRow {
            id: watch.id.to_string(),
            node: format!("desk/{}/watches/{}", self.desk_id, watch.id),
            symbol: None,
            when: None,
            drawing: None,
            shape: None,
            session: None,
            level: watch.level,
            of: None,
            of_value: watch.of_value,
            price: None,
            upper: None,
            value: None,
            bars: None,
            interval: None,
            and: Vec::new(),
            fire: None,
            calendar: None,
            trigger: watch.alert.repeat,
            expires_utc: watch.alert.expires_utc,
            message: watch.message(),
            name: watch.alert.name.clone(),
            notify: watch.alert.notify.clone(),
            schedule_tz: self.zone.clone(),
            state: watch.state,
            next_utc: crate::watches::next_utc(watch),
            added_utc: watch.added_utc,
            fires: watch.fires.clone(),
            fired: watch.fires.last().cloned(),
            spot: watch.spot,
            source: watch.source.clone(),
            refused: watch.refused.clone(),
            waiting: watch.waiting.clone(),
        };
        match &watch.trigger {
            Trigger::Level {
                symbol,
                condition,
                interval,
                and,
                session,
            } => {
                row.symbol = Some(symbol.to_string());
                row.interval = interval.clone();
                row.and = and.clone();
                row.session = Some(*session);
                match condition {
                    Condition::Indicator {
                        when,
                        of,
                        price,
                        upper,
                        value,
                        bars,
                    } => {
                        row.when = Some(*when);
                        row.of = Some(of.clone());
                        row.price = price.clone();
                        row.upper = upper.clone();
                        row.value = *value;
                        row.bars = *bars;
                    }
                    Condition::Price { when, price, upper } => {
                        row.when = Some(*when);
                        row.price = Some(Operand::Value(*price));
                        row.upper = upper.map(Operand::Value);
                    }
                    Condition::Move { when, value, bars } => {
                        row.when = Some(*when);
                        row.value = Some(*value);
                        row.bars = Some(*bars);
                    }
                    Condition::Drawing {
                        when,
                        drawing,
                        shape,
                    } => {
                        row.when = Some(*when);
                        row.drawing = Some(drawing.to_string());
                        row.shape = Some(*shape);
                    }
                }
            }
            Trigger::Instant { fire, calendar } => {
                row.fire = Some(*fire);
                row.calendar = Some(*calendar);
            }
        }
        row
    }

    /// `desk/<id>/documents/<name>`: `{name, bytes, modified_at, body}`, or
    /// the file's bytes when they are not text. `None` when there is no such
    /// file, or no directory to hold one.
    #[must_use]
    pub fn document(&self, path: &str) -> Option<Result<Document, std::string::FromUtf8Error>> {
        let name = unescape(self.tail(path)?.strip_prefix("documents/")?);
        let (bytes, modified_at, body) = desks_dir::document(self.path.as_deref()?, &name, None)?;
        Some(String::from_utf8(body?).map(|body| Document {
            name,
            bytes,
            modified_at,
            body,
        }))
    }

    /// The Desk's `desk.json`, or `None` on a tree assembled by hand.
    /// `desk.json`, its dollar figure a decimal string as the summary's is.
    fn read_meta(&self) -> Option<Value> {
        Some(to_wire(Meta::of(self.meta.as_ref()?)))
    }

    /// What the Desk's panes are arranged as, a pane's `reads`, a title, an
    /// origin and a lease layer's read unset.
    fn arrangement(&self) -> Arrangement {
        let pin = |pane: u32| {
            let view = self.record.pane_views.get(&pane)?;
            view.provider.map(taji_brokerage::ProviderId::wire)
        };
        let read = |kind: &PaneKindRecord, props: &Value| match stock_panes::unread(kind, props) {
            Some(why) => (Value::Null, Some(why)),
            None => (props.clone(), None),
        };
        Arrangement {
            layout: self.record.layout.clone(),
            popup: self.record.popup,
            popup_rect: self.record.popup_rect,
            chart_pane_id: self.record.chart_pane_id,
            sync: self.record.sync,
            panes: (self.record.panes.iter())
                .map(|pane| (pane, read(&pane.kind, &pane.props)))
                .map(|(pane, (props, unread))| ArrangedPane {
                    record: PaneRecord {
                        props,
                        ..pane.clone()
                    },
                    unread,
                    reads: None,
                    link: (self.record.pane_views.get(&pane.pane_id)).and_then(|view| view.link),
                    provider: pin(pane.pane_id),
                    from: (self.record.pane_views.get(&pane.pane_id))
                        .and_then(|view| view.from.clone()),
                    title: None,
                    badge: None,
                    origin: None,
                    state: None,
                    sentence: None,
                    would: Vec::new(),
                })
                .collect(),
            answers: (self.record.answers.iter())
                .map(|answer| (answer, read(&answer.kind, &answer.props)))
                .map(|(answer, (props, unread))| ArrangedAnswer {
                    pane_id: answer.pane_id,
                    kind: answer.kind.clone(),
                    props,
                    unread,
                    provider: pin(answer.pane_id),
                    title: None,
                    badge: None,
                    origin: None,
                    state: None,
                    sentence: None,
                    chat: answer.chat.clone(),
                    at_utc: answer.at_utc,
                    last_focus_utc: answer.last_focus_utc,
                    lease: answer.lease.as_ref().map(|lease| ArrangedLease {
                        chart: lease.chart,
                        symbol: lease.symbol.clone(),
                        layers: (lease.layers.iter())
                            .map(|layer| LeasedLayer {
                                definition: layer.definition.clone(),
                                params: layer.params.clone(),
                                read: None,
                            })
                            .collect(),
                    }),
                })
                .collect(),
            shown: taji_pane_layout::answers::shown(&self.record.answers),
        }
    }

    /// The Desk's directory, `None` with none.
    #[must_use]
    pub fn dir(&self) -> Option<&std::path::Path> {
        self.path.as_deref()
    }

    /// What the Desk's stored studies and tables say, as its runs hold it.
    #[must_use]
    pub fn shelf(&self) -> Arc<crate::study::shelf::Shelf> {
        (self.path.as_deref())
            .map(|dir| self.studies.shelf(dir))
            .unwrap_or_default()
    }

    /// `layout` at `path` as a client reads it: [`Self::arrangement`], `None`
    /// for any other path.
    #[must_use]
    pub fn layout_at(&self, path: &str) -> Option<Arrangement> {
        (self.tail(path)? == "layout").then(|| self.arrangement())
    }

    /// The Desk's layouts in strip order, each with its chart pane's symbol and timeframe.
    fn read_layouts(&self) -> Value {
        crate::wire::to_wire(Layouts(
            self.record
                .layouts
                .iter()
                .map(|slot| {
                    let (panes, chart, held) = match &slot.shelved {
                        Some(shelf) => (&shelf.panes, shelf.chart_pane_id, shelf.pane_ids()),
                        None => {
                            let mut held = match &self.record.layout {
                                DeskLayoutRecord::Tree(tree) => tree.panes(),
                                DeskLayoutRecord::Empty => Vec::new(),
                            };
                            held.extend(self.record.popup);
                            (&self.record.panes, self.record.chart_pane_id, held)
                        }
                    };
                    let pane = panes
                        .iter()
                        .find(|pane| Some(pane.pane_id) == chart)
                        .or_else(|| panes.iter().find(|pane| pane.symbol.is_some()));
                    Layout {
                        id: slot.id,
                        name: slot.name.clone(),
                        active: slot.shelved.is_none(),
                        symbol: pane.and_then(|pane| pane.symbol.clone()),
                        timeframe: pane
                            .and_then(|pane| pane.timeframe)
                            .map(|tf| tf.to_string()),
                        panes: held,
                    }
                })
                .collect(),
        ))
    }

    /// What was written on the Desk, oldest first.
    fn read_notes(&self) -> Value {
        crate::wire::to_wire(Notes(&self.notes))
    }

    /// `notes?from=&to=&author=`: the same notes narrowed, each word optional.
    /// `author` is an exact match, so `seat:breakout` is one seat's
    /// telemetry and nothing else's. `None` for a bound that is not an instant.
    fn read_notes_bounded(&self, query: &str) -> Option<Value> {
        let rows = in_range(&self.read_notes(), query, "at_utc")?;
        let Some(author) = word(query, "author").map(unescape) else {
            return Some(rows);
        };
        Some(Value::Array(
            rows.as_array()?
                .iter()
                .filter(|row| row["author"] == json!(author))
                .cloned()
                .collect(),
        ))
    }

    /// The whole tree, which is `read("desk/<id>")`, plus what no node
    /// carries whole: every indicator's drawn series under `values`, so a
    /// loaded recording reads back what was drawn.
    #[must_use]
    pub fn snapshot(&self) -> Value {
        let mut tree = self
            .read(&format!("desk/{}", self.desk_id))
            .unwrap_or(Value::Null);
        if let Some(root) = tree.as_object_mut() {
            root.insert("values".to_string(), self.pinned_values());
        }
        tree
    }

    /// `{<pane id>: {<indicator id>: [{name, points: [[t, v]…]}]}}`.
    fn pinned_values(&self) -> Value {
        crate::wire::to_wire(PinnedValues(self))
    }

    /// [`Self::snapshot`] as `GET /` carries it, written off the tree
    /// ([`SnapshotBody::write`]): its `values`, most of `GET /`'s bytes, are
    /// never a [`Value`].
    #[must_use]
    pub fn snapshot_body(&self) -> SnapshotBody<'_> {
        SnapshotBody {
            node: self
                .read(&format!("desk/{}", self.desk_id))
                .unwrap_or(Value::Null),
            tree: self,
        }
    }

    fn read_chart(&self, chart: &ChartNode, node: &str) -> Option<Value> {
        let (node, query) = split_query(node);
        Some(match node {
            "" => json!({
                "view": self.read_chart(chart, "view")?,
                "indicators": self.read_chart(chart, "indicators")?,
                "objects": self.read_chart(chart, "objects")?,
            }),
            // Every binding, never its values — those are `get/indicators`'.
            "indicators" => crate::wire::to_wire(Bindings(
                chart
                    .indicators
                    .iter()
                    .map(|(record, series)| self.indicator_row(chart, record, series))
                    .collect(),
            )),
            "view" => crate::wire::to_wire(self.chart_view(chart)),
            "drawings/values" => self.drawings_values(chart, query)?,
            "profile" => {
                let (from, to) = range_query(query);
                let rows = slice(&chart.bars, from, to);
                crate::wire::to_wire(RangeProfile {
                    from: rows.first().map(|b| b.time),
                    to: rows.last().map(|b| b.time),
                    profile: Columns::of(rows)
                        .profile(chart_tick(chart))
                        .map(|p| VolumeProfile::of(&p)),
                })
            }
            // What each object projects: an annotation IS its own node; a
            // trading line names the order, leg, position or plan it draws.
            "objects" => Value::Array(
                chart
                    .annotations
                    .iter()
                    .map(|a| {
                        json!({
                            "id": a.id.0.to_string(),
                            "kind": primitive_kind(a),
                            "node": self.chart_path(
                                chart.pane.pane_id,
                                &format!("objects/{}", a.id.0),
                            ),
                        })
                    })
                    .chain(self.lines(chart).iter().cloned())
                    .collect(),
            ),
            _ => {
                if let Some(id) = node.strip_prefix("indicators/") {
                    let (_, (record, series)) = chart.indicator(id)?;
                    crate::wire::to_wire(BoundIndicator {
                        binding: self.indicator_row(chart, record, series),
                        provenance: BindingProvenance {
                            bars_sha: bars_sha(&chart.bars),
                            definition: record.snapshot.definition.clone(),
                            params: record.snapshot.params.clone(),
                        },
                    })
                } else {
                    let id = node.strip_prefix("objects/")?;
                    let annotation = chart
                        .annotations
                        .iter()
                        .find(|a| a.id.0.to_string() == id)?;
                    serde_json::to_value(annotation).ok()?
                }
            }
        })
    }

    /// One binding as the `indicators` list carries it: what it is and the
    /// series it draws, by name. A row is also the node it reads at, so it
    /// names itself — the same `id` + `node` pair every object row carries.
    fn indicator_row(
        &self,
        chart: &ChartNode,
        record: &IndicatorRecord,
        series: &[Series],
    ) -> Binding {
        let (source, pane) = self.source_and_pane(record);
        Binding {
            id: record.id.0.to_string(),
            node: self.chart_path(chart.pane.pane_id, &format!("indicators/{}", record.id.0)),
            definition: BoundDefinition {
                id: record.snapshot.definition.clone(),
                params: record.snapshot.params.clone(),
                source,
                pane,
            },
            series: series.iter().map(|s| s.name.clone()).collect(),
        }
    }

    /// The trading lines drawn on `chart`'s item, as `chart/objects` rows:
    /// orders name its key.
    fn lines(&self, chart: &ChartNode) -> &[Value] {
        chart
            .pane
            .symbol
            .as_ref()
            .and_then(|item| self.trading_objects.get(&item.key()))
            .map_or(&[], Vec::as_slice)
    }

    fn tail<'a>(&self, path: &'a str) -> Option<&'a str> {
        tail(self.desk_id, path)
    }

    /// The chart a `chart/…` tail names, and the node under it.
    fn chart_route<'a>(&self, tail: &'a str) -> Option<(&ChartNode, &'a str)> {
        let (pane_id, rest) = self.index().chart_route(tail)?;
        let chart = self.charts.iter().find(|c| c.pane.pane_id == pane_id)?;
        Some((chart, rest))
    }
}

/// `path` under `desk/<desk_id>`: `""` for the Desk itself, `None` for any
/// path not under it.
fn tail(desk_id: DeskId, path: &str) -> Option<&str> {
    let root = format!("desk/{desk_id}");
    let rest = path.strip_prefix(root.as_str())?;
    match rest {
        "" => Some(""),
        _ => rest.strip_prefix('/'),
    }
}

// ── what the trading projection draws ───────────────────────────────────

/// The node one applied chart command changed, under its pane's chart node.
///
/// # Panics
/// An object seam with neither a minted nor a targeted id: an apply either
/// creates the id it returns or names the one it moved.
#[must_use]
pub fn changed_tail(target: Option<ObjectId>, outcome: &DispatchOutcome) -> String {
    let id = || {
        outcome
            .object_id
            .or(target)
            .expect("invariant: an object seam mints an id or targets one")
            .0
    };
    match outcome.seam {
        DispatchSeam::Annotations => format!("objects/{}", id()),
        DispatchSeam::PaneObjects => format!("indicators/{}", id()),
        DispatchSeam::Nav => "view".to_string(),
    }
}

/// Every object in `objects` that names a node, and the kind it draws as.
/// The render-local ones — the crosshair preview, the ⊕ ghost, the venue echo —
/// name none and are not here.
fn named(objects: &ChartObjectState) -> Vec<(ObjectId, &'static str, String)> {
    let mut rows: Vec<(ObjectId, &'static str, String)> = objects
        .objects
        .values()
        .filter_map(|object| {
            let any = object.as_any();
            if let Some(line) = any.downcast_ref::<OrderLine>() {
                return Some((line.id, "order", line.node.clone()?));
            }
            if let Some(leg) = any.downcast_ref::<PlanLegLine>() {
                return Some((leg.id, "plan_leg", leg.node.clone()?));
            }
            if let Some(line) = any.downcast_ref::<PositionLine>() {
                return Some((line.id, "position", line.node.clone()));
            }
            let note = any.downcast_ref::<PlanNote>()?;
            Some((note.id, "plan_note", note.node.clone()))
        })
        .collect();
    // `ChartObjectState` is a HashMap, so a written snapshot would list its
    // lines in a different order every run without this.
    rows.sort_by(|a, b| (&a.2, a.0.0).cmp(&(&b.2, b.0.0)));
    rows
}

/// The lines of one symbol as `chart/objects` rows. An object names its node in
/// the model's own words (`trading/<account>/…`), which is the root's path.
fn object_rows(objects: &ChartObjectState) -> Vec<Value> {
    named(objects)
        .into_iter()
        .map(|(id, kind, node)| {
            json!({
                "id": id.0.to_string(),
                "kind": kind,
                "node": node,
            })
        })
        .collect()
}

// ── the leaves ──────────────────────────────────────────────────────────

/// What `item` is and trades by ([`taji_trading::instrument::of_item`]):
/// the item itself, an option's underlying's too; `trades_as` the instrument
/// an order on it names, `null` for one that takes none (an index, a forex
/// pair, a spread) and a continuous future, whose chart view states its own.
pub(crate) fn instrument_spec(item: &Subject) -> InstrumentSpec {
    let Some(spec) = taji_trading::instrument::of_item(item) else {
        return InstrumentSpec::Unclassed(Unclassed {
            item: item.to_string(),
            class: (),
        });
    };
    InstrumentSpec::Classed(Box::new(Classed {
        item: item.to_string(),
        class: spec.class.wire().to_string(),
        price_format: if spec.thirty_seconds {
            "32nds"
        } else {
            "decimal"
        }
        .to_string(),
        trades_as: Some(match item {
            Subject::Instrument(instrument) if spec.orderable => Some(instrument.clone()),
            _ => None,
        }),
        trades_as_why: None,
        charted: None,
        facts: spec.facts,
        underlying: item.underlying().map(|underlying| underlying.to_string()),
        legs: match item {
            Subject::Spread(legs) => Some(
                legs.iter()
                    .map(|leg| SpreadLeg {
                        side: if leg.side == taji_brokerage::intent::Side::Buy {
                            "buy"
                        } else {
                            "sell"
                        }
                        .to_string(),
                        ratio: leg.ratio,
                        contract: leg.instrument.id(),
                    })
                    .collect(),
            ),
            _ => None,
        },
    }))
}

/// The provenance sha of a bar range: sha256 over each row's canonical
/// `(t,o,h,l,c,v)` bytes — the little-endian `i64` time then five little-endian
/// `f64`, in order, with nothing between rows.
fn bars_sha(bars: &[Bar]) -> String {
    let mut hasher = Sha256::new();
    for bar in bars {
        hasher.update(bar.time.to_le_bytes());
        for value in [bar.open, bar.high, bar.low, bar.close, bar.volume] {
            hasher.update(value.to_le_bytes());
        }
    }
    hex64(&hasher.finalize())
}

/// The closed range `[from, to]` of an ascending bar slice.
fn slice(bars: &[Bar], from: Option<i64>, to: Option<i64>) -> &[Bar] {
    let lo = from.map_or(0, |f| bars.partition_point(|b| b.time < f));
    let hi = to.map_or(bars.len(), |t| bars.partition_point(|b| b.time <= t));
    &bars[lo..hi.max(lo)]
}

/// The drawing tools whose values the kernel computes, with the points each takes.
const COMPUTED_TOOLS: [(&str, usize); 4] = [
    ("regression_trend", 2),
    ("anchored_vwap", 1),
    ("fixed_range_volume_profile", 2),
    ("anchored_volume_profile", 1),
];

fn computed_tool(annotation: &Annotation) -> Option<&'static str> {
    let AnnotationPrimitive::Drawing(drawing) = &annotation.primitive else {
        return None;
    };
    COMPUTED_TOOLS
        .iter()
        .find(|(name, _)| *name == drawing.tool.name())
        .map(|(name, _)| *name)
}

fn anchor_times(annotation: &Annotation) -> Vec<f64> {
    let AnnotationPrimitive::Drawing(drawing) = &annotation.primitive else {
        return Vec::new();
    };
    drawing
        .points
        .iter()
        .filter_map(|a| match a {
            Anchor::TimePrice { time, .. } | Anchor::TimeOnly { time } => Some(*time),
            _ => None,
        })
        .collect()
}

/// The pane's bars as the columns the indicator math takes.
struct Columns {
    open: Vec<f64>,
    high: Vec<f64>,
    low: Vec<f64>,
    close: Vec<f64>,
    volume: Vec<f64>,
}

impl Columns {
    fn of(bars: &[Bar]) -> Self {
        let col = |f: fn(&Bar) -> f64| bars.iter().map(f).collect();
        Self {
            open: col(|b| b.open),
            high: col(|b| b.high),
            low: col(|b| b.low),
            close: col(|b| b.close),
            volume: col(|b| b.volume),
        }
    }

    fn profile(&self, tick: Option<Decimal>) -> Option<Profile> {
        volume_profile(
            &self.open,
            &self.high,
            &self.low,
            &self.close,
            &self.volume,
            PROFILE_ROWS,
            tick.and_then(|t| t.to_f64()),
            VALUE_AREA,
        )
    }
}

/// The chart symbol's tick at the pane's last close, as the one mintick per symbol; `None` with no
/// symbol, no bars or no ticks.
fn chart_tick(chart: &ChartNode) -> Option<Decimal> {
    let spec = taji_trading::instrument::of_item(chart.pane.symbol.as_ref()?)?;
    spec.tick_at(Decimal::from_f64(chart.bars.last()?.close)?)
}

/// The bars a drawing spans, as indexes: from the last bar at or before the earliest anchor (the first bar if
/// that precedes it) to the last at or before the latest, or to the last bar for a one-point tool. `None` when
/// the latest anchor precedes every bar.
fn bar_span(bars: &[Bar], times: &[f64]) -> Option<(usize, usize)> {
    let lo = times.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = times.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let upto = |t: f64| bars.partition_point(|b| b.time as f64 <= t);
    let from = upto(lo).saturating_sub(1);
    let to = match times.len() {
        1 => bars.len().checked_sub(1)?,
        _ => upto(hi).checked_sub(1)?,
    };
    (from <= to).then_some((from, to))
}

/// One computed drawing: its span's bar times and its figures; `None` for a tool the kernel does not compute or
/// the wrong number of anchors.
fn drawing_row(
    chart: &ChartNode,
    id: Option<String>,
    tool: &str,
    times: &[f64],
) -> Option<ComputedDrawing> {
    let (_, points) = COMPUTED_TOOLS.iter().find(|(name, _)| *name == tool)?;
    if times.len() != *points {
        return None;
    }
    let span = bar_span(&chart.bars, times).map(|(from, to)| &chart.bars[from..=to]);
    let cols = span.map(Columns::of);
    let profile = || {
        cols.as_ref()?
            .profile(chart_tick(chart))
            .map(|p| VolumeProfile::of(&p))
    };
    let figures = match tool {
        "regression_trend" => {
            let fit = cols
                .as_ref()
                .and_then(|c| regression(&c.close, REGRESSION_DEVIATION));
            let ends = |ends: fn(&Regression) -> [f64; 2]| fit.as_ref().map(|r| ends(r).map(price));
            DrawingFigures::RegressionTrend {
                base: ends(|r| r.base),
                upper: ends(|r| r.upper),
                lower: ends(|r| r.lower),
                pearson_r: fit.as_ref().map(|r| r.pearson_r),
            }
        }
        "anchored_vwap" => DrawingFigures::AnchoredVwap {
            t: span.map(|s| s.iter().map(|b| b.time).collect()),
            v: cols.as_ref().map(|c| {
                anchored_vwap(&c.high, &c.low, &c.close, &c.volume)
                    .into_iter()
                    .map(|v| v.and_then(price))
                    .collect()
            }),
        },
        "fixed_range_volume_profile" => {
            DrawingFigures::FixedRangeVolumeProfile { profile: profile() }
        }
        _ => DrawingFigures::AnchoredVolumeProfile { profile: profile() },
    };
    Some(ComputedDrawing {
        id,
        from: span.and_then(|s| s.first()).map(|b| b.time),
        to: span.and_then(|s| s.last()).map(|b| b.time),
        figures,
    })
}

/// `view.box_size` and `box_method` for a boxed style: the pick, else the Percentage LTP (not on `range`), else
/// the ATR of the pane's own bars; the size a multiple of the tick. `None` off the boxed styles and with no bars.
fn brick_box(chart: &ChartNode, picks: &PaneView) -> Option<(String, BoxMethod)> {
    let boxed = matches!(
        picks.style,
        ChartStyle::Renko | ChartStyle::Kagi | ChartStyle::PointFigure | ChartStyle::Range
    );
    let last = chart.bars.last()?;
    if !boxed {
        return None;
    }
    let tick = chart_tick(chart);
    let tick_f = tick.and_then(|t| t.to_f64());
    let percent = picks
        .settings
        .box_percent
        .filter(|_| picks.style != ChartStyle::Range);
    let (size, method) = match (picks.box_size.filter(|b| *b > 0.0), percent) {
        (Some(pick), _) => (pick, BoxMethod::Traditional),
        (None, Some(p)) if last.close > 0.0 => (
            round_box(last.close * p / 100.0, tick_f),
            BoxMethod::Percent,
        ),
        _ => {
            let c = Columns::of(&chart.bars);
            (atr_box(&c.high, &c.low, &c.close, tick_f), BoxMethod::Atr)
        }
    };
    let size = Decimal::from_f64(size).filter(|d| !d.is_zero())?;
    let size = match tick.filter(|t| !t.is_zero()) {
        Some(t) => {
            (size / t)
                .round_dp_with_strategy(0, RoundingStrategy::MidpointAwayFromZero)
                .max(Decimal::ONE)
                * t
        }
        None => size,
    };
    Some((size.normalize().to_string(), method))
}

impl Tree {
    /// `chart/view`: the pane's view off its record, picks and loaded bars.
    fn chart_view(&self, chart: &ChartNode) -> ChartView {
        let visible = chart.visible();
        let picks = self
            .record
            .pane_views
            .get(&chart.pane.pane_id)
            .cloned()
            .unwrap_or_default();
        let brick_box = brick_box(chart, &picks);
        let (box_size, box_method) = brick_box.unzip();
        ChartView {
            symbol: chart.pane.symbol.clone(),
            instrument: chart.pane.symbol.as_ref().map(|item| {
                let mut spec = instrument_spec(item);
                if let InstrumentSpec::Classed(classed) = &mut spec {
                    let mut refused = |why: &str| {
                        classed.trades_as_why = Some(why.to_string());
                        classed.trades_as = Some(None);
                    };
                    if let Subject::Continuous { .. } = item {
                        // A continuous pane's contract is the kernel's
                        // read: absent while it is in flight.
                        match self.trades_as.get(&chart.pane.pane_id) {
                            None => classed.trades_as = None,
                            Some(Ok(instrument)) => {
                                classed.trades_as = Some(Some(instrument.clone()))
                            }
                            Some(Err(why)) => refused(why),
                        }
                        classed.charted = self.charted.get(&chart.pane.pane_id).cloned();
                    } else if item.class() == Some(InstrumentClass::FutureOption) {
                        // A future option is ordered from its chain's
                        // ticket, never the chart.
                        refused("a future option is ordered from its chain, not the chart");
                    }
                }
                spec
            }),
            timeframe: chart.pane.timeframe.map(|tf| tf.to_string()),
            visible_range: chart.pane.visible_range.map(|r| VisibleRange {
                start_utc: r.start_utc,
                end_utc: r.end_utc,
            }),
            bar_count: visible.len(),
            loading: self.loading.contains(&chart.pane.pane_id),
            error: self.refused.get(&chart.pane.pane_id).cloned(),
            price_range: price_range(visible).map(|(low, high)| PriceRange { low, high }),
            box_pick: picks.box_size,
            box_size,
            box_method,
            // An intraday stock's or future's alone, as `get/bars` takes `session` on none else.
            session: chart
                .pane
                .symbol
                .as_ref()
                .zip(chart.pane.timeframe)
                .filter(|(symbol, tf)| {
                    chart.pane.window.is_none() && crate::data::chart_named(symbol, *tf)
                })
                .map(|(symbol, tf)| {
                    crate::data::SubscriptionKey::for_pane(symbol, tf, Some(&picks)).session
                }),
            // A frozen pane's rows are one store load, not a stream: the span
            // that load reads, clipped to the held series as the store's read
            // clips it, so one `get` over it reads the same rows into the same bars.
            window: chart
                .pane
                .window
                .zip(chart.pane.timeframe)
                .map(|(window, tf)| {
                    let (from, to) = crate::frozen::load_span(window, tf);
                    let held = self
                        .store
                        .as_ref()
                        .zip(chart.pane.symbol.as_ref())
                        .and_then(|(store, symbol)| crate::frozen::extent(store, symbol, tf));
                    let (from, to) =
                        held.map_or((from, to), |(first, last)| (from.max(first), to.min(last)));
                    FrozenSpan { from, to }
                }),
            pin: picks.provider.map(ProviderId::wire),
            scale: picks.scale,
            style: picks.style,
            compare: picks.compare,
            profile: picks.profile,
            legs: picks.legs,
            panes: picks.panes,
            invert: picks.invert,
            adjust_dividends: picks.adjust_dividends,
            ratio: picks.ratio,
            axis: picks.axis,
            settings: picks.settings,
            link: picks.link,
        }
    }

    /// `chart/drawings/values`: every computed drawing, one by `id` (its `anchors` overridden), or an unsaved one
    /// by `tool` and `anchors`. `None` is a malformed query.
    fn drawings_values(&self, chart: &ChartNode, query: &str) -> Option<Value> {
        let anchors = match word(query, "anchors") {
            Some(list) => Some(
                list.split(',')
                    .map(|t| t.parse::<f64>().ok().filter(|t| t.is_finite()))
                    .collect::<Option<Vec<f64>>>()?,
            ),
            None => None,
        };
        if word(query, "id").is_some() && word(query, "tool").is_some() {
            return None;
        }
        let drawings = if let Some(id) = word(query, "id") {
            let annotation = chart
                .annotations
                .iter()
                .find(|a| a.id.0.to_string() == id)?;
            let times = anchors.unwrap_or_else(|| anchor_times(annotation));
            vec![drawing_row(
                chart,
                Some(id.to_string()),
                computed_tool(annotation)?,
                &times,
            )?]
        } else if let Some(tool) = word(query, "tool") {
            vec![drawing_row(chart, None, tool, &anchors?)?]
        } else if anchors.is_some() {
            return None;
        } else {
            chart
                .annotations
                .iter()
                .filter_map(|a| {
                    drawing_row(
                        chart,
                        Some(a.id.0.to_string()),
                        computed_tool(a)?,
                        &anchor_times(a),
                    )
                })
                .collect()
        };
        Some(crate::wire::to_wire(ComputedDrawings { drawings }))
    }
}

/// The low and high of a bar span, or `None` when there are no bars to have
/// one.
fn price_range(bars: &[Bar]) -> Option<(Decimal, Decimal)> {
    let low = bars.iter().map(|b| b.low).fold(f64::INFINITY, f64::min);
    let high = bars
        .iter()
        .map(|b| b.high)
        .fold(f64::NEG_INFINITY, f64::max);
    Some((px::from_f64(low)?, px::from_f64(high)?))
}

/// A computed price as the shortest text its `f64` round-trips; `None` for NaN and the infinities.
fn price(v: f64) -> Option<String> {
    v.is_finite().then(|| v.to_string())
}

/// One annotation on the Desk, on any symbol.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct DrawingRead {
    /// The symbol it is drawn on.
    pub symbol: String,
    pub annotation: DrawnAnnotation,
    /// The ids of the layouts whose panes show `symbol`: the one to open to see it.
    pub layouts: Vec<u32>,
}

/// An annotation with every anchor's `price` a decimal string, `null` where it is not finite
/// ([`price_strings`]); `chart/objects/<oid>` prints the number.
pub struct DrawnAnnotation(Annotation);

impl serde::Serialize for DrawnAnnotation {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut annotation = serde_json::to_value(&self.0).map_err(serde::ser::Error::custom)?;
        price_strings(&mut annotation);
        annotation.serialize(serializer)
    }
}

impl schemars::JsonSchema for DrawnAnnotation {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "DrawnAnnotation".into()
    }

    /// [`Annotation`]'s schema with its own anchors inlined, so `price` can be respelled
    /// here without moving the `Anchor` the chart verbs take.
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let mut own = schemars::generate::SchemaSettings::draft2020_12()
            .with(|settings| settings.inline_subschemas = true)
            .into_generator();
        let mut schema = own.subschema_for::<Annotation>().to_value();
        priced_as_text(&mut schema);
        schema
            .try_into()
            .expect("an annotation's schema is an object")
    }
}

/// Every `price` property of `schema` respelled as [`price`]'s text.
fn priced_as_text(schema: &mut Value) {
    match schema {
        Value::Object(map) => {
            if let Some(Value::Object(properties)) = map.get_mut("properties")
                && let Some(spelled) = properties.get_mut("price")
            {
                *spelled = json!({
                    "type": ["string", "null"],
                    "description": "The price as a decimal string, `null` where it is not finite.",
                });
            }
            map.values_mut().for_each(priced_as_text);
        }
        Value::Array(rows) => rows.iter_mut().for_each(priced_as_text),
        _ => {}
    }
}

/// Every `price` number in `value`, as [`price`]'s text.
fn price_strings(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (key, inner) in map {
                match (key.as_str(), inner.as_f64()) {
                    ("price", Some(number)) => *inner = json!(price(number)),
                    _ => price_strings(inner),
                }
            }
        }
        Value::Array(rows) => rows.iter_mut().for_each(price_strings),
        _ => {}
    }
}

/// One value of an object [`write_object`] writes: a [`Value`], or bytes a
/// writer appends.
pub enum Piece<'a> {
    Ref(&'a Value),
    Owned(Value),
    Write(Writer<'a>),
}

/// What a [`Piece::Write`] runs.
pub type Writer<'a> = Box<dyn FnOnce(&mut Vec<u8>) + 'a>;

/// `{"key":value,…}` into `out`, as `serde_json` writes the object these
/// pieces would make: a `Value`'s object is a `BTreeMap`, so the same keys in
/// the same order.
pub fn write_object(out: &mut Vec<u8>, pieces: std::collections::BTreeMap<&str, Piece<'_>>) {
    out.push(b'{');
    for (n, (key, piece)) in pieces.into_iter().enumerate() {
        if n > 0 {
            out.push(b',');
        }
        serde_json::to_writer(&mut *out, key).expect("a key prints");
        out.push(b':');
        match piece {
            Piece::Ref(value) => serde_json::to_writer(&mut *out, value),
            Piece::Owned(value) => serde_json::to_writer(&mut *out, &value),
            Piece::Write(write) => {
                write(out);
                Ok(())
            }
        }
        .expect("a value prints");
    }
    out.push(b'}');
}

/// [`Tree::snapshot_body`]: the Desk's node and its `values`.
pub struct SnapshotBody<'t> {
    node: Value,
    tree: &'t Tree,
}

impl SnapshotBody<'_> {
    /// The bytes of the [`Tree::snapshot`], appended to `out`.
    pub fn write(self, out: &mut Vec<u8>) {
        let Value::Object(node) = &self.node else {
            serde_json::to_writer(out, &self.node).expect("a node prints");
            return;
        };
        let mut pieces: std::collections::BTreeMap<&str, Piece<'_>> = node
            .iter()
            .map(|(key, value)| (key.as_str(), Piece::Ref(value)))
            .collect();
        let tree = self.tree;
        pieces.insert(
            "values",
            Piece::Write(Box::new(|out| tree.write_values(out))),
        );
        write_object(out, pieces);
    }
}

thread_local! {
    /// Each binding's drawn series as [`Tree::write_values`] last wrote them,
    /// by the handle written off: a repeat read with no row write copies its
    /// bytes. The `Weak` holds the handle's allocation, so its address is
    /// never another handle's while compared.
    static WRITTEN: std::cell::RefCell<Vec<Written>> = std::cell::RefCell::default();
}

/// A handle [`WRITTEN`] holds and the bytes written off it.
type Written = (std::sync::Weak<Vec<Series>>, std::rc::Rc<[u8]>);

impl Tree {
    /// [`Self::pinned_values`]' bytes into `out`, each binding's off
    /// [`WRITTEN`] while its handle holds.
    fn write_values(&self, out: &mut Vec<u8>) {
        // Keyed as the `Value` was: a later pane or binding of one id wins.
        let panes: std::collections::BTreeMap<
            String,
            std::collections::BTreeMap<String, &Arc<Vec<Series>>>,
        > = self
            .charts
            .iter()
            .map(|chart| {
                let bound = chart
                    .indicators
                    .iter()
                    .map(|(record, drawn)| (record.id.0.to_string(), drawn))
                    .collect();
                (chart.pane.pane_id.to_string(), bound)
            })
            .collect();
        WRITTEN.with_borrow_mut(|written| {
            written.retain(|(handle, _)| handle.strong_count() > 0);
            let pieces = panes
                .iter()
                .map(|(pane, bound)| {
                    let bound = bound
                        .iter()
                        .map(|(id, drawn)| {
                            let bytes = written
                                .iter()
                                .find(|(handle, _)| {
                                    std::sync::Weak::ptr_eq(handle, &Arc::downgrade(drawn))
                                })
                                .map(|(_, bytes)| bytes.clone())
                                .unwrap_or_else(|| {
                                    let bytes: std::rc::Rc<[u8]> =
                                        serde_json::to_vec(&DrawnSeries(drawn))
                                            .expect("drawn series print")
                                            .into();
                                    written.push((Arc::downgrade(drawn), bytes.clone()));
                                    bytes
                                });
                            (
                                id.as_str(),
                                Piece::Write(Box::new(move |out: &mut Vec<u8>| {
                                    out.extend_from_slice(&bytes)
                                })),
                            )
                        })
                        .collect();
                    (
                        pane.as_str(),
                        Piece::Write(Box::new(move |out: &mut Vec<u8>| write_object(out, bound))),
                    )
                })
                .collect();
            write_object(out, pieces);
        });
    }
}

/// [`Tree::pinned_values`] off each pane's drawn series.
struct PinnedValues<'t>(&'t Tree);

impl serde::Serialize for PinnedValues<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        // Keyed as a `Value`'s object: a later pane or binding of one id wins.
        let panes: std::collections::BTreeMap<
            String,
            std::collections::BTreeMap<String, DrawnSeries<'_>>,
        > = self
            .0
            .charts
            .iter()
            .map(|chart| {
                let bound = chart
                    .indicators
                    .iter()
                    .map(|(record, drawn)| (record.id.0.to_string(), DrawnSeries(drawn)))
                    .collect();
                (chart.pane.pane_id.to_string(), bound)
            })
            .collect();
        panes.serialize(serializer)
    }
}

/// What [`Tree::write_values`] writes, which no derive can read off the
/// hand-written `Serialize` above.
impl schemars::JsonSchema for PinnedValues<'_> {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "PinnedValues".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "description": "Every indicator's drawn series by pane id, then binding id; a point is `[t, value]`, `t` UTC seconds, a warm-up or `na` sample left out.",
            "type": "object",
            "additionalProperties": {
                "type": "object",
                "additionalProperties": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "name": { "type": "string" },
                            "points": {
                                "type": "array",
                                "items": {
                                    "type": "array",
                                    "prefixItems": [{ "type": "integer" }, { "type": "number" }],
                                    "items": false,
                                    "minItems": 2
                                }
                            }
                        },
                        "required": ["name", "points"],
                        "additionalProperties": false
                    }
                }
            }
        })
    }
}

/// One binding's drawn series: `[{name, points: [[t, v]…]}]`.
struct DrawnSeries<'a>(&'a [Series]);

impl serde::Serialize for DrawnSeries<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        struct Line<'a>(&'a Series);
        impl serde::Serialize for Line<'_> {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                use serde::ser::SerializeMap;
                let mut line = serializer.serialize_map(Some(2))?;
                line.serialize_entry("name", &self.0.name)?;
                line.serialize_entry("points", &Points(self.0))?;
                line.end()
            }
        }
        struct Points<'a>(&'a Series);
        impl serde::Serialize for Points<'_> {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.collect_seq(valid(self.0))
            }
        }
        serializer.collect_seq(self.0.iter().map(Line))
    }
}

/// The series' drawn samples — a warm-up or `na` point is not one.
fn valid(series: &Series) -> impl Iterator<Item = (i64, f64)> {
    series
        .points
        .iter()
        .filter(|p| p.valid && p.value.is_finite())
        .map(|p| (p.time, p.value))
}

/// `from` / `to` out of a range query string; [`query_refusal`] has refused a bad one.
fn range_query(query: &str) -> (Option<i64>, Option<i64>) {
    (bound(query, "from").flatten(), bound(query, "to").flatten())
}

/// 400 `bad_ask` for a `/read/` node's query that no node can answer: a `from` or
/// `to` that is neither UTC seconds nor an RFC 3339 instant, `from` after `to`
/// (a span is inclusive), `symbol_notes?symbol=` (the word is `symbols`) or
/// `symbol_notes?symbols=` naming a bare item (`equity:AAPL`), or a
/// trading node's bad `orders`/`trades`/`analytics` words ([`query_error`]).
#[must_use]
pub fn query_refusal(node: &str) -> Option<Reply> {
    let (path, query) = split_query(node);
    let bad = |reason: String| Some(Reply::refusal(Code::BadAsk, reason));
    let mut ends = [None; 2];
    for (end, key) in ends.iter_mut().zip(["from", "to"]) {
        match bound(query, key) {
            Some(at) => *end = at,
            None => return bad(format!("{key} is UTC seconds or an RFC 3339 instant")),
        }
    }
    if let [Some(from), Some(to)] = ends
        && from > to
    {
        return bad(format!("from {from} is after to {to}"));
    }
    if path.ends_with("symbol_notes") && word(query, "symbol").is_some() {
        return bad("symbol_notes takes symbols; not symbol".to_string());
    }
    if path.ends_with("symbol_notes")
        && let Some(raw) = word(query, "symbols")
        && let Err(why) = taji_brokerage::parse_symbols(&unescape(raw))
    {
        return bad(why);
    }
    path.starts_with("trading/")
        .then(|| query_error(path, query))
        .flatten()
        .and_then(|why| bad(why.to_string()))
}

pub(crate) fn split_query(node: &str) -> (&str, &str) {
    node.split_once('?').unwrap_or((node, ""))
}

/// One `key=value` off a query string, an empty value being an absent one —
/// the convention `wire::data`'s own `Words` reads its fields by.
pub(crate) fn word<'a>(query: &'a str, key: &str) -> Option<&'a str> {
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v)
        .filter(|v| !v.is_empty())
}

/// One end of a `?from=&to=` bound: UTC seconds or RFC 3339. `Some(None)` is an
/// absent end, unbounded; `None` is a word that is neither, which reads as no
/// node rather than as a wider answer than was asked for.
pub(crate) fn bound(query: &str, key: &str) -> Option<Option<i64>> {
    let Some(raw) = word(query, key) else {
        return Some(None);
    };
    let raw = unescape(raw);
    raw.parse::<i64>()
        .ok()
        .or_else(|| {
            raw.parse::<jiff::Timestamp>()
                .ok()
                .map(jiff::Timestamp::as_second)
        })
        .map(Some)
}

/// The rows of `rows` whose instant `field` (UTC seconds) is inside the query's
/// bound, both ends inclusive. A row with none — a venue-held order, which no
/// event of ours dates — is inside no bound, so an unbounded read is the only
/// one that carries it.
pub(crate) fn in_range(rows: &Value, query: &str, field: &str) -> Option<Value> {
    let (from, to) = (bound(query, "from")?, bound(query, "to")?);
    if from.is_none() && to.is_none() {
        return Some(rows.clone());
    }
    Some(Value::Array(
        rows.as_array()?
            .iter()
            .filter(|row| {
                row[field].as_i64().is_some_and(|at| {
                    from.is_none_or(|from| at >= from) && to.is_none_or(|to| at <= to)
                })
            })
            .cloned()
            .collect(),
    ))
}

/// `documents`' rows: `{name, bytes, modified_at}` per file.
fn document_rows(path: &Path) -> Vec<DocumentRow> {
    desks_dir::documents(path)
        .into_iter()
        .map(|(name, bytes, modified_at)| DocumentRow {
            name,
            bytes,
            modified_at,
        })
        .collect()
}

impl Tree {
    /// An indicator's source and the pane it draws in (`overlay` or `subplot`).
    fn source_and_pane(&self, record: &IndicatorRecord) -> (String, String) {
        match record.snapshot.params["dataset"].as_str() {
            // A bound registered column has no `Def`: the dataset IS the source,
            // and it draws over the price.
            Some(dataset) => (dataset.to_string(), "overlay".to_string()),
            None => self.short_and_pane(record),
        }
    }

    /// The bound `Def`'s short name and pane word, else a custom definition's
    /// as the store streamed it, else `custom` on `overlay`.
    fn short_and_pane(&self, record: &IndicatorRecord) -> (String, String) {
        match self.defs.get(&record.id) {
            Some(def) => (
                def.short.to_string(),
                crate::indicators::pane_word(def.pane).to_string(),
            ),
            None => self
                .looks
                .get(&record.id)
                .cloned()
                .unwrap_or_else(|| ("custom".to_string(), "overlay".to_string())),
        }
    }
}

/// `(20)` — an indicator's parameters as the legend writes them.
pub(crate) fn params_word(params: &Value) -> String {
    let Some(map) = params.as_object() else {
        return String::new();
    };
    let values: Vec<String> = map.values().map(ToString::to_string).collect();
    match values.is_empty() {
        true => String::new(),
        false => format!("({})", values.join(", ")),
    }
}

/// The legend slot: `A`, `B`, … then the ordinal past the alphabet.
fn letter(slot: usize) -> String {
    match u8::try_from(slot) {
        Ok(n) if slot < 26 => char::from(b'A' + n).to_string(),
        _ => (slot + 1).to_string(),
    }
}

/// The primitive an annotation draws, as the wire names it (`horizontal`).
fn primitive_kind(annotation: &Annotation) -> String {
    serde_json::to_value(&annotation.primitive)
        .ok()
        .and_then(|v| v.get("kind").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_else(|| "annotation".to_string())
}

/// The span a trader reads, in exchange time: `09:30–15:55 ET` within one
/// session, `2026-04-15–2026-09-08 ET` once it crosses a day.
fn et_span(range: Option<(i64, i64)>) -> String {
    let Some((from, to)) = range else {
        return "no bars".to_string();
    };
    let (Some(from), Some(to)) = (et(from), et(to)) else {
        return "??–?? ET".to_string();
    };
    let form = match from.date() == to.date() {
        true => "%H:%M",
        false => "%Y-%m-%d",
    };
    format!("{}–{} ET", from.strftime(form), to.strftime(form))
}

fn et(utc: i64) -> Option<jiff::ZonedDateTime> {
    jiff::Timestamp::from_second(utc)
        .ok()?
        .in_tz("America/New_York")
        .ok()
}

/// A bar's time as the UTC stamp a `describe` line carries.
fn stamp(utc: Option<i64>) -> String {
    utc.and_then(|t| chrono::DateTime::from_timestamp(t, 0))
        .map_or_else(
            || "—".to_string(),
            |t| t.format("%Y-%m-%dT%H:%MZ").to_string(),
        )
}

#[cfg(test)]
pub(crate) mod tests;
