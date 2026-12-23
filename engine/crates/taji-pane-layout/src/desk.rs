//! The product `Desk` (defined in `docs/reference/glossary.md`) and `Desks`, the list
//! of which one is active at a time.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use thiserror::Error;

use crate::error::PaneLayoutError;
use crate::pane_layout::PaneLayout;
use crate::persist::PaneKindRecord;
use crate::tree::{Position, Preset, Tree};
use taji_brokerage::alerts::AlertFire;
use taji_brokerage::calendar::SessionCalendar;
use taji_chart::{DirtyReasons, PaneId, Rect};
use taji_types::{DeskId, Row};

// ─── Errors ─────────────────────────────────────────────────────────────────

/// Errors returned by [`Desks`] mutation methods. Production callers
/// surface user-facing toasts; tests assert variant.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum DesksError {
    /// `DeskId` lookup failed. Pane DnD across desks references by
    /// id; if the destination workspace was removed mid-drag, this surfaces.
    #[error("desk {0} not found")]
    NotFound(DeskId),

    /// Forwarded from the [`PaneLayout`] mutation surface.
    #[error("pane-layout mutation failed: {0}")]
    PaneLayout(#[from] PaneLayoutError),
}

pub type DesksResult<T> = std::result::Result<T, DesksError>;

// ─── DeskLayout — the Empty | Grid state model ───────────

/// A desk's layout: no panes at all ([`Empty`](Self::Empty)), or a
/// [`PaneLayout`] holding at least one, in its tree or as its popup
/// ([`Grid`](Self::Grid)). A `Desk` verb that closes the last pane leaves
/// `Empty`.
///
/// Not `Clone`/`Debug`, as [`PaneLayout`] is not.
#[allow(clippy::large_enum_variant)]
pub enum DeskLayout {
    Empty,
    Grid(PaneLayout),
}

impl DeskLayout {
    /// Borrow the live [`PaneLayout`], or `None` when [`Self::Empty`].
    #[must_use]
    pub fn as_grid(&self) -> Option<&PaneLayout> {
        match self {
            Self::Grid(g) => Some(g),
            Self::Empty => None,
        }
    }

    /// Mutably borrow the live [`PaneLayout`], or `None` when [`Self::Empty`].
    #[must_use]
    pub fn as_grid_mut(&mut self) -> Option<&mut PaneLayout> {
        match self {
            Self::Grid(g) => Some(g),
            Self::Empty => None,
        }
    }

    /// `true` iff this desk carries no panes yet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        matches!(self, Self::Empty)
    }
}

// ─── Desk — the product noun ───────────────────────────────────────────

/// A desk: the unit of work. See `docs/reference/glossary.md`.
///
/// [`PaneLayout`] is one *property* of the desk, not the whole thing.
/// Reorganizing the layout (a split, a resize, a move) does NOT create a new
/// desk.
///
/// `last_active_at` is set at construction by [`Desk::new`] and NOT updated on
/// focus change; see the field rustdoc.
///
/// `Debug` is NOT derived because [`PaneLayout`] does not implement `Debug`.
/// Adding it here would require a manual `Debug` impl that elides `layout`,
/// or a parallel `PaneLayout: Debug` change.
pub struct Desk {
    pub id: DeskId,

    /// User-editable name; `None` until set.
    pub name: Option<String>,

    /// The desk's pane layout: `Empty` or `Grid(`[`PaneLayout`]`)`; see [`DeskLayout`].
    pub layout: DeskLayout,

    /// Wall-clock timestamp of last genuine activity within this desk.
    ///
    /// **What counts as activity (bumps the field):**
    /// - Desk creation (set by [`Desk::new`] at construction).
    ///
    /// **What does NOT count as activity (must not bump):**
    /// - Focus changes: `set_active`, neighbor auto-promotion on active-desk
    ///   removal. Focus is view state, not conversational progress. The
    ///   desk list sorts on activity, not clicking, so
    ///   [`Desks::set_active`] and [`Desks::remove`] do not bump it.
    ///
    /// `chrono::DateTime<Utc>`, **NOT**
    /// `std::time::Instant`. `Instant` is monotonic and unserializable;
    /// persistence requires wall-clock. The agent runtime already uses
    /// `DateTime<Utc>` for desk timestamps.
    pub last_active_at: DateTime<Utc>,

    /// The desk's chart pane, the chart focused last: `None` while the layout
    /// holds no chart. A stale id (left over from a prior desk) freezes the
    /// chart, so every `Desk` layout verb
    /// re-designates it to the focused pane when that is a chart, else, once
    /// it names no live chart, to the first chart in slot order (else a chart
    /// popup). Do NOT assume it stays at the install-time value.
    pub primary_chart_pane_id: Option<PaneId>,

    /// What the active layout's chart panes follow of one another. **NOT activity** —
    /// changing it MUST NOT bump [`Self::last_active_at`].
    pub sync: Sync,

    /// Each pane's own view picks, by pane id; absent = the default. A
    /// non-chart pane holds one only while in a link group, `link` its one
    /// set field.
    /// **NOT activity** (same rule as [`Self::sync`]).
    pub pane_views: std::collections::BTreeMap<PaneId, PaneView>,

    /// Per-(desk, item) annotation storage; each
    /// [`taji_chart_objects::AnnotationSet`] owns its own `ChartObjectState`
    /// (objects + spatial index + undo log). Empty by default; populated as the
    /// user/agent draws annotations on an item's charts. The
    /// `taji-pane-layout → taji-chart-objects` edge (acyclic; the substrate is
    /// a leaf) exists to name `AnnotationSet` here.
    pub annotations:
        std::collections::HashMap<taji_brokerage::Subject, taji_chart_objects::AnnotationSet>,

    /// Agent pane provenance: `pane_id → the
    /// TurnId whose tool call minted it`. Recorded at the agent mint sites
    /// (the `chart.set_layout` GROW path + `chart.add_pane` dispatch arms);
    /// absent = user-created. `chart.remove_pane` refuses non-agent panes — a
    /// user pane is NEVER closed by agent machinery.
    ///
    /// **NOT activity** — recording provenance MUST NOT bump
    /// [`Self::last_active_at`] (same rule as [`Self::sync`]).
    /// Ephemeral in v1 — no persistence, same posture as
    /// [`Self::annotations`].
    pub agent_pane_provenance: std::collections::HashMap<PaneId, taji_chart_objects::TurnId>,

    /// What an external agent wrote on this Desk — the context an MCP client
    /// carries across a relaunch, since its own conversation is its client's
    /// and never reaches this store. Append-only; read at `desk/<id>/notes`.
    ///
    /// **NOT activity** — appending a note MUST NOT bump
    /// [`Self::last_active_at`] (same rule as [`Self::sync`]).
    pub notes: Vec<Note>,

    /// When the Desk was minted, UTC seconds.
    pub created_at: i64,

    /// What the Desk may put at risk. Written and read by later blocks; `0`
    /// until then.
    pub capital_allocation: f64,

    /// Registered `series:<name>` columns drawn on this Desk's panes. The rows
    /// alone are persisted; what each one resolved to is the app's, rebound at
    /// boot and whenever the name gains a version.
    pub series: Vec<SeriesRecord>,

    /// The Desk's alerts. Each fire is a note.
    pub watches: Vec<Watch>,

    /// The active list's rows: symbols, unique, and `###`
    /// section rows, in the list's order.
    pub watchlist: Vec<Listed>,

    /// The active list's name, the other lists, and how every list shows.
    pub watchlists: Watchlists,

    /// Symbol notes, newest edit first.
    pub symbol_notes: Vec<SymbolNote>,

    /// Where the active layout's popup draws, the window's px; `None` until
    /// it is placed. **NOT activity** (same rule as [`Self::sync`]).
    pub popup_rect: Option<taji_chart_objects::PopupRect>,

    /// The Desk's named layouts in strip order; the one not shelved is
    /// [`Self::layout`]. Empty only between [`Self::shelve`] and the next
    /// [`Self::open_layout`] or [`Desk::unshelve`].
    pub layouts: Vec<crate::persist::LayoutSlot>,

    /// The answers floating over the desk, in the order they opened; in no
    /// layout, so no pick, copy or shelve carries one.
    pub answers: Vec<crate::answers::Answer>,
}

/// One watchlist row, its own key: an item, or a `###<name>`
/// section row. Held as `{"symbol": "<item>"}` or `{"symbol": "###<name>"}`.
#[derive(
    Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(try_from = "ListedRow", into = "ListedRow")]
#[schemars(with = "ListedRow")]
pub enum Listed {
    Item(taji_brokerage::Subject),
    Section(String),
}

/// The prefix that marks a section row.
pub const SECTION: &str = "###";

impl std::fmt::Display for Listed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Item(item) => write!(f, "{item}"),
            Self::Section(name) => write!(f, "{SECTION}{name}"),
        }
    }
}

/// A watchlist row as `desk.json` holds it.
#[derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListedRow {
    /// The item, `kind:key`, or `###<name>` for a section row.
    symbol: String,
}

impl TryFrom<ListedRow> for Listed {
    type Error = String;

    fn try_from(row: ListedRow) -> Result<Self, String> {
        match row.symbol.strip_prefix(SECTION) {
            Some(name) => Ok(Self::Section(name.to_string())),
            None => row.symbol.parse().map(Self::Item),
        }
    }
}

impl From<Listed> for ListedRow {
    fn from(row: Listed) -> Self {
        Self {
            symbol: row.to_string(),
        }
    }
}

/// A Symbol note; `symbol: None` is a "Non-symbol
/// related note".
#[derive(
    Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
pub struct SymbolNote {
    /// The note's id, a UUID.
    pub id: String,
    /// The item the note is on, `null` on a note on no symbol.
    pub symbol: Option<String>,
    /// The note verbatim.
    pub text: String,
    /// When it was made, UTC seconds.
    pub created_utc: i64,
    /// When it was last edited, UTC seconds.
    pub edited_utc: i64,
}

/// What the watchlist keeps beside the active list's rows. Every field
/// defaults to the standard set, so a `desk.json` written before it reads as it
/// was.
#[derive(
    Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(default, deny_unknown_fields)]
pub struct Watchlists {
    /// The active list's; `None` reads `Watchlist`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The other lists, in the order made.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shelved: Vec<ShelvedList>,
    /// The figures each row shows after its symbol, in the standard order,
    /// then the added columns in the order added.
    pub columns: Vec<WatchColumn>,
    /// Whether each row shows the item's logo.
    pub logo: bool,
    pub show: SymbolDisplay,
    /// The Desk's flag per item, across every list; the flagged lists are
    /// read off it.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    #[schemars(with = "std::collections::BTreeMap<String, Flag>")]
    pub flags: std::collections::BTreeMap<taji_brokerage::Subject, Flag>,
}

impl Default for Watchlists {
    fn default() -> Self {
        Self {
            name: None,
            shelved: Vec::new(),
            columns: [
                WatchFigure::Last,
                WatchFigure::Change,
                WatchFigure::ChangePct,
                WatchFigure::Ext,
            ]
            .map(WatchColumn::Figure)
            .into(),
            logo: true,
            show: SymbolDisplay::Symbol,
            flags: std::collections::BTreeMap::new(),
        }
    }
}

impl Watchlists {
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// A list not shown: its name and rows.
#[derive(
    Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(deny_unknown_fields)]
pub struct ShelvedList {
    /// The list's name.
    pub name: String,
    pub rows: Vec<Listed>,
}

/// A watchlist column after the symbol: a figure, else a column added off a
/// product or a stored table, read on the row's symbol.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
#[serde(untagged)]
pub enum WatchColumn {
    Figure(WatchFigure),
    Product { product: ProductColumn },
    Tool { tool: ToolColumn },
}

/// By shape, so a refusal names what is wrong (`unknown variant `bid``)
/// where an untagged read says only that nothing matched.
impl<'de> serde::Deserialize<'de> for WatchColumn {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "snake_case")]
        enum Added {
            Product(ProductColumn),
            Tool(ToolColumn),
        }
        let value = serde_json::Value::deserialize(deserializer)?;
        match value {
            serde_json::Value::String(_) => serde_json::from_value(value).map(Self::Figure),
            _ => serde_json::from_value(value).map(|added| match added {
                Added::Product(product) => Self::Product { product },
                Added::Tool(tool) => Self::Tool { tool },
            }),
        }
        .map_err(serde::de::Error::custom)
    }
}

/// The most columns a watchlist adds beside its figures: each product column
/// is a read per listed symbol a minute.
pub const ADDED_MAX: usize = 6;

impl WatchColumn {
    /// The figures in their standard order, then the added columns in the
    /// order given, each once.
    ///
    /// # Errors
    /// More than [`ADDED_MAX`] added columns, in a sentence.
    pub fn ordered(columns: Vec<Self>) -> Result<Vec<Self>, String> {
        let (figures, added): (Vec<Self>, Vec<Self>) = columns
            .into_iter()
            .partition(|column| matches!(column, Self::Figure(_)));
        let mut figures: Vec<WatchFigure> = figures
            .into_iter()
            .filter_map(|column| match column {
                Self::Figure(figure) => Some(figure),
                _ => None,
            })
            .collect();
        figures.sort();
        figures.dedup();
        let mut out: Vec<Self> = figures.into_iter().map(Self::Figure).collect();
        let at = out.len();
        for column in added {
            if !out[at..].contains(&column) {
                out.push(column);
            }
        }
        if out.len() - at > ADDED_MAX {
            return Err(format!("at most {ADDED_MAX} added columns"));
        }
        Ok(out)
    }
}

/// A watchlist figure after the symbol, declared in the standard order.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum WatchFigure {
    Last,
    Change,
    ChangePct,
    Volume,
    /// The extended-hours change, percent.
    Ext,
}

/// The seven flag colours, in menu order.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Flag {
    Red,
    Blue,
    Green,
    Orange,
    Purple,
    Cyan,
    Pink,
}

/// What a row's first column reads: the ticker or the instrument's name.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum SymbolDisplay {
    Symbol,
    Name,
}

/// One registered column bound to a pane, as `desk.json` holds it: what to
/// draw and where. The dataset is named, never pinned by id — a re-registration
/// of the same name is the row's new version.
#[derive(
    Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
pub struct SeriesRecord {
    /// The binding's id, a UUID.
    #[schemars(with = "String")]
    pub id: taji_chart_objects::ObjectId,
    /// The pane the column is drawn in.
    pub pane_id: u32,
    /// `series:<name>`.
    pub dataset: String,
    /// The dataset's column drawn.
    pub column: String,
}

/// One alert the Desk holds: a level or an instant, its options, its state
/// and every fire. Each fire is also a desk note.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(from = "WatchRecord")]
pub struct Watch {
    /// The watch's id, a UUID.
    #[schemars(with = "String")]
    pub id: uuid::Uuid,
    #[serde(flatten)]
    pub trigger: Trigger,
    #[serde(flatten)]
    pub alert: Alert,
    /// When the alert was made, UTC seconds.
    pub added_utc: i64,
    pub state: State,
    pub fires: Vec<Fired>,
    /// A table value's condition as last judged; persisted, so a restart
    /// neither refires nor misses. `None` on any other.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<ToolJudged>,
    /// Each condition's side at the last poll (the first, then `and`'s):
    /// `spot >= price` for a level, inside the channel for a channel. Not
    /// persisted: a relaunch re-seeds it at the first poll rather than firing
    /// off a side no run of this process observed.
    #[serde(skip)]
    pub last_side: [Option<bool>; 2],
    /// The newest price the feed answered; what the next poll trips on.
    #[serde(skip)]
    pub spot: Option<f64>,
    /// The provider word streaming this symbol, `None` while none does.
    #[serde(skip)]
    pub source: Option<String>,
    /// Why no provider streams it, in the wire's words; `None` while one does.
    #[serde(skip)]
    pub refused: Option<String>,
    /// Why a move cannot be judged yet (its bars short or behind), `None`
    /// while it can or there is no move.
    #[serde(skip)]
    pub waiting: Option<String>,
    /// A drawing condition's level at the bar now, the last poll's.
    #[serde(skip)]
    pub level: Option<Level>,
    /// The drawing's anchors as the last poll read them, hashed: a change
    /// is a drag, which re-seeds the side rather than firing.
    #[serde(skip)]
    pub drawn: Option<u64>,
    /// Since when the drawing has been missing (a delete an undo may yet
    /// bring back).
    #[serde(skip)]
    pub missing_since: Option<i64>,
    /// An indicator condition's source value at the last poll: its plot's,
    /// or the spot for a price source.
    #[serde(skip)]
    pub of_value: Option<f64>,
    /// How many times its indicator operands' series had reloaded at the
    /// last poll: a change is history re-read (a mend, a reach, a load),
    /// which re-seeds the side rather than firing.
    #[serde(skip)]
    pub reloads: Option<u64>,
    /// This poll saw a reload: it re-baselines and fires nothing, a move's
    /// closes too, which read history back rather than a side.
    #[serde(skip)]
    pub rebased: bool,
}

/// A [`Watch`] as `desk.json` holds it, rows written before alerts included.
#[derive(serde::Deserialize, schemars::JsonSchema)]
struct WatchRecord {
    #[schemars(with = "String")]
    id: uuid::Uuid,
    #[serde(flatten)]
    trigger: Trigger,
    #[serde(flatten)]
    alert: Alert,
    added_utc: i64,
    state: Option<State>,
    #[serde(default)]
    fires: Vec<Fired>,
    /// An older row's single fire, from before `fires` held every one.
    fired: Option<Fired>,
    #[serde(default)]
    tool: Option<ToolJudged>,
}

/// A tool column condition's last judgement: the table's compute it read
/// and whether the condition held on it.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
pub struct ToolJudged {
    /// The stored table's `computed_utc` judged, UTC seconds.
    pub computed_utc: i64,
    /// Whether the condition held on it.
    pub held: bool,
}

impl From<WatchRecord> for Watch {
    fn from(row: WatchRecord) -> Self {
        let state = row.state.unwrap_or(if row.fired.is_some() {
            State::Triggered
        } else {
            State::Active
        });
        Self {
            id: row.id,
            trigger: row.trigger,
            alert: row.alert,
            added_utc: row.added_utc,
            state,
            fires: row.fired.into_iter().chain(row.fires).collect(),
            tool: row.tool,
            last_side: [None; 2],
            spot: None,
            source: None,
            refused: None,
            waiting: None,
            level: None,
            drawn: None,
            missing_since: None,
            of_value: None,
            reloads: None,
            rebased: false,
        }
    }
}

impl Watch {
    /// The message a fire carries: the alert's own, else the
    /// default, `<SYM> Crossing 778.10`, a move's `<SYM>, 1D Moving Up 1% in
    /// 1 bar`; an `and`'s conditions joined by "and"; an instant's `Time alert`.
    #[must_use]
    pub fn message(&self) -> String {
        if !self.alert.message.is_empty() {
            return self.alert.message.clone();
        }
        match &self.trigger {
            Trigger::Level {
                symbol,
                condition,
                interval,
                and,
                ..
            } => {
                // The message names the ticker, not the item.
                let symbol = symbol.key();
                let words: Vec<String> = std::iter::once(condition)
                    .chain(and)
                    .map(Condition::words)
                    .collect();
                // `RSI (14) Crossing EMA (20) on SPY, 1D`.
                if let Condition::Indicator { of, .. } = condition
                    && of.read()
                {
                    let on = match interval.as_deref() {
                        Some(word) if !word.starts_with(|c: char| c.is_ascii_digit()) => {
                            format!("{symbol}, 1{word}")
                        }
                        Some(word) => format!("{symbol}, {word}"),
                        None => symbol.clone(),
                    };
                    let (first, rest) = words
                        .split_first()
                        .map_or((String::new(), &[][..]), |(a, b)| (a.clone(), b));
                    return std::iter::once(format!("{first} on {on}"))
                        .chain(rest.iter().cloned())
                        .collect::<Vec<_>>()
                        .join(" and ");
                }
                match interval {
                    // `D` reads as `1D`.
                    Some(word) if !word.starts_with(|c: char| c.is_ascii_digit()) => {
                        format!("{symbol}, 1{word} {}", words.join(" and "))
                    }
                    Some(word) => format!("{symbol}, {word} {}", words.join(" and ")),
                    None => format!("{symbol} {}", words.join(" and ")),
                }
            }
            Trigger::Instant { .. } => "Time alert".to_string(),
        }
    }
}

impl Condition {
    /// An indicator condition's operands by slot, its source then its bounds;
    /// none on any other.
    #[must_use]
    pub fn operands(&self) -> [Option<&Operand>; 3] {
        match self {
            Self::Indicator {
                of, price, upper, ..
            } => [Some(of), price.as_ref(), upper.as_ref()],
            _ => [None, None, None],
        }
    }

    /// [`Self::operands`], to edit.
    pub fn operands_mut(&mut self) -> [Option<&mut Operand>; 3] {
        match self {
            Self::Indicator {
                of, price, upper, ..
            } => [Some(of), price.as_mut(), upper.as_mut()],
            _ => [None, None, None],
        }
    }

    #[must_use]
    pub fn when(&self) -> When {
        match self {
            Self::Price { when, .. }
            | Self::Move { when, .. }
            | Self::Drawing { when, .. }
            | Self::Indicator { when, .. } => *when,
        }
    }

    /// Its words: `Crossing 778.10`, `Moving Up 1% in 3 bars`
    /// (an absolute move at four decimals).
    #[must_use]
    pub fn words(&self) -> String {
        match self {
            Self::Indicator {
                when,
                of,
                price,
                upper,
                value,
                bars,
                ..
            } => {
                let head = match of.read() {
                    true => format!("{} ", of.words()),
                    false => String::new(),
                };
                let bound =
                    |one: &Option<Operand>| one.as_ref().map(Operand::words).unwrap_or_default();
                if when.moving() {
                    let moved = Self::Move {
                        when: *when,
                        value: value.unwrap_or_default(),
                        bars: bars.unwrap_or(1),
                    };
                    return format!("{head}{}", moved.words());
                }
                if when.channel() {
                    // A value bound sorts as the price channel's; any other keeps its place.
                    let (hi, lo) = match (price, upper) {
                        (Some(Operand::Value(a)), Some(Operand::Value(b))) => {
                            (price_words(a.max(*b)), price_words(a.min(*b)))
                        }
                        _ => (bound(upper), bound(price)),
                    };
                    return format!(
                        "{head}{} (Upper Bound: {hi}, Lower Bound: {lo})",
                        when.phrase()
                    );
                }
                format!("{head}{} {}", when.phrase(), bound(price))
            }
            _ => self.plain_words(),
        }
    }

    /// [`Self::words`] of a price, move or drawing condition.
    fn plain_words(&self) -> String {
        match *self {
            Self::Price {
                when,
                price,
                upper: Some(upper),
            } if when.channel() => format!(
                "{} (Upper Bound: {}, Lower Bound: {})",
                when.phrase(),
                price_words(price.max(upper)),
                price_words(price.min(upper))
            ),
            Self::Price { when, price, .. } => format!("{} {}", when.phrase(), price_words(price)),
            Self::Move { when, value, bars } => {
                let size = if when.percent() {
                    format!("{value}%")
                } else {
                    format!("{value:.4}")
                };
                let unit = if bars == 1 { "bar" } else { "bars" };
                // The percent rides on the size: `Moving Up 1% in 1 bar`.
                let head = when.phrase().trim_end_matches(" %");
                format!("{head} {size} in {bars} {unit}")
            }
            // The drawing's name lower-cased, a channel's bounds named by it.
            Self::Drawing { when, shape, .. } => match shape {
                Shape::ParallelChannel => format!(
                    "{} (Upper Bound: parallel channel, Lower Bound: parallel channel)",
                    when.phrase()
                ),
                Shape::Rectangle => {
                    format!("{} rectangle", when.phrase().trim_end_matches(" Channel"))
                }
                _ => format!("{} {}", when.phrase(), shape.name().to_lowercase()),
            },
            Self::Indicator { .. } => self.words(),
        }
    }
}

impl Operand {
    /// As a message prints it: a value's price words, `Price`, an
    /// indicator's title, a column's label (else its name).
    #[must_use]
    pub fn words(&self) -> String {
        match self {
            Self::Value(value) => price_words(*value),
            Self::Price(Spot::Price) => "Price".into(),
            Self::Indicator { indicator } => indicator.title(),
            Self::Product { product } => product
                .label
                .clone()
                .unwrap_or_else(|| product.column.clone()),
            Self::Tool { tool } => tool.label.clone().unwrap_or_else(|| tool.column.clone()),
        }
    }

    /// Whether it is read off a plot, a product or a table, not a number or the spot.
    #[must_use]
    pub fn read(&self) -> bool {
        !matches!(self, Self::Value(_) | Self::Price(_))
    }
}

impl Plot {
    /// The legend's words the window gave, else the name without its pin and
    /// its parameters' values in key order: `RSI (14)`.
    #[must_use]
    pub fn title(&self) -> String {
        if let Some(title) = self.title.as_deref().filter(|title| !title.is_empty()) {
            return title.to_string();
        }
        let values: Vec<String> = self
            .params
            .as_object()
            .map(|map| {
                map.values()
                    .map(|value| match value {
                        serde_json::Value::String(word) => word.clone(),
                        other => other.to_string(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let name = self
            .name
            .split_once('@')
            .map_or(&*self.name, |(name, _)| name);
        match values.is_empty() {
            true => name.to_string(),
            false => format!("{name} ({})", values.join(", ")),
        }
    }
}

/// A price as an alert prints it: as given, with at least two decimals.
#[must_use]
pub fn price_words(price: f64) -> String {
    let words = price.to_string();
    match words.split_once('.') {
        Some((_, decimals)) if decimals.len() >= 2 => words,
        _ => format!("{price:.2}"),
    }
}

/// An alert's options, as its dialog sets them: how often it fires, until
/// when, what it says and how the window tells the user.
#[derive(
    Clone, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(default)]
pub struct Alert {
    #[serde(rename = "trigger")]
    pub repeat: Repeat,
    /// `None` is Open-ended.
    pub expires_utc: Option<i64>,
    /// The text a fire carries; empty carries the default, as
    /// `<SYM> Crossing 778.10` or `Time alert`.
    pub message: String,
    /// The alert's own name, `None` for none.
    pub name: Option<String>,
    pub notify: Notify,
}

/// The Trigger: Once only, or Every time (at most once a minute
/// while the condition holds).
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    Default,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Repeat {
    #[default]
    Once,
    Every,
}

/// Who hears a fire: the window's toast and sound (`sound_secs` how long it
/// plays, 0 once), only inside `schedule`.
#[derive(
    Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(default)]
pub struct Notify {
    /// Whether the window shows a toast on a fire.
    pub toast: bool,
    /// Whether the window plays a sound on a fire.
    pub sound: bool,
    /// How long the sound plays, in seconds: 0 (once), 3, 5, 10, 30 or 60.
    pub sound_secs: u32,
    pub schedule: Schedule,
    /// Whether a fire starts a turn of the user's agent.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub agent: bool,
}

impl Default for Notify {
    fn default() -> Self {
        Self {
            toast: true,
            sound: true,
            sound_secs: 0,
            schedule: Schedule::default(),
            agent: false,
        }
    }
}

/// The Notification schedule, in the display timezone (`ui/display_tz`): `24/7`,
/// `weekdays`, `working` (Mo-Fr 09:00-18:00), or days and a `HH:MM` span (one
/// past midnight when `to` is before `from`, the whole day when equal).
#[derive(
    Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(untagged)]
pub enum Schedule {
    Named(Hours),
    Custom {
        days: Vec<Day>,
        /// The span's start, `HH:MM`.
        from: String,
        /// The span's end, `HH:MM`; before `from` it runs past midnight.
        to: String,
    },
}

impl Default for Schedule {
    fn default() -> Self {
        Self::Named(Hours::Always)
    }
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
pub enum Hours {
    #[serde(rename = "24/7")]
    Always,
    #[serde(rename = "weekdays")]
    Weekdays,
    #[serde(rename = "working")]
    Working,
}

/// Monday first, as the schedule's chips are.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
#[schemars(rename = "Weekday")]
pub enum Day {
    Mo,
    Tu,
    We,
    Th,
    Fr,
    Sa,
    Su,
}

/// Only an `Active` watch is polled; the rest wait for an edit to re-arm them.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    Default,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "WatchState")]
pub enum State {
    #[default]
    Active,
    Paused,
    Triggered,
    Expired,
}

/// What an alert fires on: a symbol's price on a condition, and on
/// `and`'s too when it holds one (both on the same poll), over `interval`'s
/// bars when a condition moves; or an instant on a session calendar.
#[derive(Clone, Debug, PartialEq, serde::Serialize, schemars::JsonSchema)]
#[serde(untagged)]
#[schemars(rename = "WatchTrigger")]
#[allow(clippy::large_enum_variant)] // boxing changes a public shape `taji` builds and matches; the rows are few
pub enum Trigger {
    Level {
        /// The item watched, `kind:key`.
        #[schemars(with = "String")]
        symbol: taji_brokerage::Subject,
        #[serde(flatten)]
        condition: Condition,
        /// The interval word a move is counted in bars of, `None` with no move.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        interval: Option<String>,
        /// At most one, a price or a move: a drawing or an indicator
        /// condition is the first.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        and: Vec<Condition>,
        /// The alert's one session: its spot's ticks, and a drawing's or an
        /// indicator's bars.
        session: BarSession,
    },
    Instant {
        fire: AlertFire,
        calendar: SessionCalendar,
    },
}

impl Trigger {
    /// Every operand of a level's conditions, `and`'s included; none on an
    /// instant.
    pub fn operands(&self) -> impl Iterator<Item = &Operand> {
        let conditions = match self {
            Self::Level { condition, and, .. } => Some(std::iter::once(condition).chain(and)),
            Self::Instant { .. } => None,
        };
        (conditions.into_iter().flatten())
            .flat_map(Condition::operands)
            .flatten()
    }
}

/// One condition on the spot: against a price (a channel's second price is
/// `upper`), a move over the last `bars` closed bars, `value` in price
/// units, or percent of the close `bars` back for a `_pct` word; or against
/// the annotation `drawing` on the watch's symbol, its level computed each
/// poll; or, `Indicator`, one whose source (`of`) or a bound is a built-in
/// indicator's plot, computed each poll over its chart's bars.
#[derive(Clone, Debug, PartialEq, serde::Serialize, schemars::JsonSchema)]
#[serde(untagged)]
#[allow(clippy::large_enum_variant)] // boxing changes a public shape `taji` builds and matches; the rows are few
pub enum Condition {
    Indicator {
        when: When,
        of: Operand,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        price: Option<Operand>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        upper: Option<Operand>,
        /// The size of the move, for a moving `when`; `None` otherwise.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<f64>,
        /// Closed bars back the move is measured from, for a moving `when`; `None` otherwise.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bars: Option<u32>,
    },
    Price {
        when: When,
        /// The price compared with; a channel's one bound, `upper` its other.
        price: f64,
        /// A channel's second price; `None` for a level.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        upper: Option<f64>,
    },
    Move {
        when: When,
        /// The move that trips it: price units, or percent of the close `bars` back for a `_pct` `when`.
        value: f64,
        /// Closed bars back the move is measured from, 1 to 300.
        bars: u32,
    },
    Drawing {
        when: When,
        /// The annotation's id, a UUID.
        #[schemars(with = "String")]
        drawing: uuid::Uuid,
        /// The drawing's kind, as its extend flags now make it.
        shape: Shape,
    },
}

/// One side of an indicator condition: a number, the spot, an indicator's
/// plot, its name pinned when the alert was added, a product's column or a stored
/// table's value, each read on the trigger's symbol.
#[derive(Clone, Debug, PartialEq, serde::Serialize, schemars::JsonSchema)]
#[serde(untagged)]
pub enum Operand {
    Value(f64),
    Price(Spot),
    Indicator { indicator: Plot },
    Product { product: ProductColumn },
    Tool { tool: ToolColumn },
}

/// A level by its `symbol`, else an instant.
impl<'de> serde::Deserialize<'de> for Trigger {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Row::read(deserializer, |mut row| {
            Ok(if row.has("symbol") {
                Self::Level {
                    symbol: row.take("symbol")?,
                    interval: row.opt("interval")?,
                    and: row.opt("and")?.unwrap_or_default(),
                    session: row.take("session")?,
                    condition: Condition::keyed(row)?,
                }
            } else {
                Self::Instant {
                    fire: row.take("fire")?,
                    calendar: row.take("calendar")?,
                }
            })
        })
    }
}

impl<'de> serde::Deserialize<'de> for Condition {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Row::read(deserializer, Self::keyed)
    }
}

impl Condition {
    /// By key: `of` an indicator condition, `drawing` a drawing's, `price` a
    /// price's, else a move.
    fn keyed(mut row: Row) -> serde_json::Result<Self> {
        let when = row.take("when")?;
        Ok(if row.has("of") {
            Self::Indicator {
                when,
                of: row.take("of")?,
                price: row.opt("price")?,
                upper: row.opt("upper")?,
                value: row.opt("value")?,
                bars: row.opt("bars")?,
            }
        } else if row.has("drawing") {
            Self::Drawing {
                when,
                drawing: row.take("drawing")?,
                shape: row.take("shape")?,
            }
        } else if row.has("price") {
            Self::Price {
                when,
                price: row.take("price")?,
                upper: row.opt("upper")?,
            }
        } else {
            Self::Move {
                when,
                value: row.take("value")?,
                bars: row.take("bars")?,
            }
        })
    }
}

/// By shape, as [`WatchColumn`]'s.
impl<'de> serde::Deserialize<'de> for Operand {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "snake_case")]
        enum Named {
            Indicator(Plot),
            Product(ProductColumn),
            Tool(ToolColumn),
        }
        let value = serde_json::Value::deserialize(deserializer)?;
        match value {
            serde_json::Value::Number(_) => serde_json::from_value(value).map(Self::Value),
            serde_json::Value::String(_) => serde_json::from_value(value).map(Self::Price),
            _ => serde_json::from_value(value).map(|named| match named {
                Named::Indicator(indicator) => Self::Indicator { indicator },
                Named::Product(product) => Self::Product { product },
                Named::Tool(tool) => Self::Tool { tool },
            }),
        }
        .map_err(serde::de::Error::custom)
    }
}

/// A product's column, read on the symbol of the alert or the watchlist row
/// that names it. Equal to another that differs in `label` alone.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProductColumn {
    /// The product's word: `<plugin>.<product>` or a hub word.
    pub name: String,
    /// A served numeric or bool column.
    pub column: String,
    /// The product's words, `symbols` aside.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub words: std::collections::BTreeMap<String, serde_json::Value>,
    /// The kernel's words for the column, set at add (a sent one is replaced).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

impl PartialEq for ProductColumn {
    fn eq(&self, other: &Self) -> bool {
        (&self.name, &self.column, &self.words) == (&other.name, &other.column, &other.words)
    }
}

impl Eq for ProductColumn {}

/// A stored table's value, its cell on the symbol of the alert or the
/// watchlist row that names it. Equal to another that differs in `label`
/// alone.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolColumn {
    /// The stored table's id.
    pub table: String,
    /// A column's name, or `rank`, the row's 1-based place in the table's ranking.
    pub column: String,
    /// `<table title> · <column label>`, the kernel's, set at add.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

impl PartialEq for ToolColumn {
    fn eq(&self, other: &Self) -> bool {
        (&self.table, &self.column) == (&other.table, &other.column)
    }
}

impl Eq for ToolColumn {}

/// A product's or a stored table's column, as an alert operand or an added
/// watchlist column names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColumnRef<'a> {
    Product(&'a ProductColumn),
    Tool(&'a ToolColumn),
}

/// A column a desk names ([`Desk::columns`]) and the symbols it is read on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedColumn<'a> {
    pub column: ColumnRef<'a>,
    pub symbols: Vec<&'a taji_brokerage::Subject>,
    /// An added watchlist column's; else an alert's operand.
    pub listed: bool,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Spot {
    Price,
}

/// An indicator's plot: a built-in, else an installed plugin's script (bare or
/// at its plugin's semver version), else the Desk's custom (bare or at an
/// integer `@N`); a plugin's layer draws no plot and is refused. The name is pinned at add (`rsi@1`, a custom's
/// `name@N`, a plugin's script `name@<its plugin's version>`, refused once
/// that version is no longer installed), the pane's parameters when the alert
/// was made (a later pane edit leaves it), and the series.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Plot {
    /// The indicator, `rsi@1`, a custom's `name@N` or a plugin's script
    /// `name@<its plugin's version>`.
    pub name: String,
    /// The pane's parameters for the indicator when the alert was made.
    pub params: serde_json::Value,
    /// The indicator's series read.
    pub plot: String,
    /// The legend's words for it, as the window names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

/// The session an alert reads: an intraday equity's or future's view (an
/// equity's extended hours or `24h`, a future's Globex session), else the
/// regular session.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum BarSession {
    Regular,
    Extended,
    #[serde(rename = "24h")]
    H24,
}

/// The drawings an alert is set on.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    TrendLine,
    Ray,
    ExtendedLine,
    HorizontalLine,
    HorizontalRay,
    ParallelChannel,
    Rectangle,
    VerticalLine,
}

impl Shape {
    /// Its name, as the dialog's field shows it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::TrendLine => "Trendline",
            Self::Ray => "Ray",
            Self::ExtendedLine => "Extended line",
            Self::HorizontalLine => "Horizontal line",
            Self::HorizontalRay => "Horizontal ray",
            Self::ParallelChannel => "Parallel channel",
            Self::Rectangle => "Rectangle",
            Self::VerticalLine => "Vertical line",
        }
    }

    /// Its conditions, the default first: a channel and a
    /// rectangle take the channel words.
    #[must_use]
    pub fn whens(self) -> &'static [When] {
        use When::*;
        match self {
            Self::ParallelChannel => &[
                EnteringChannel,
                ExitingChannel,
                InsideChannel,
                OutsideChannel,
            ],
            Self::Rectangle => &[
                EnteringChannel,
                ExitingChannel,
                InsideChannel,
                OutsideChannel,
                Above,
                Below,
            ],
            Self::VerticalLine => &[Crosses],
            _ => &[Crosses, CrossesUp, CrossesDown, Above, Below],
        }
    }
}

/// A drawing condition's level at the forming bar: a line's price, a
/// channel's or a rectangle's bounds, or a vertical line's time with the
/// forming bar's open.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, schemars::JsonSchema)]
#[serde(untagged)]
pub enum Level {
    /// A line's price.
    Price(f64),
    /// A channel's or a rectangle's bounds.
    Band {
        /// The upper bound.
        upper: f64,
        /// The lower bound.
        lower: f64,
    },
    /// A vertical line's time.
    Time {
        /// The line's time, a UTC second.
        time: i64,
        #[serde(skip)]
        opened: i64,
    },
}

/// How a level alert compares the spot with its price, the
/// conditions in menu order.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum When {
    Crosses,
    CrossesUp,
    CrossesDown,
    Above,
    Below,
    EnteringChannel,
    ExitingChannel,
    InsideChannel,
    OutsideChannel,
    MovingUp,
    MovingDown,
    MovingUpPct,
    MovingDownPct,
}

impl When {
    pub const ALL: [Self; 13] = [
        Self::Crosses,
        Self::CrossesUp,
        Self::CrossesDown,
        Self::Above,
        Self::Below,
        Self::EnteringChannel,
        Self::ExitingChannel,
        Self::InsideChannel,
        Self::OutsideChannel,
        Self::MovingUp,
        Self::MovingDown,
        Self::MovingUpPct,
        Self::MovingDownPct,
    ];

    /// The word the wire takes and answers.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Above => "above",
            Self::Below => "below",
            Self::Crosses => "crosses",
            Self::CrossesUp => "crosses_up",
            Self::CrossesDown => "crosses_down",
            Self::EnteringChannel => "entering_channel",
            Self::ExitingChannel => "exiting_channel",
            Self::InsideChannel => "inside_channel",
            Self::OutsideChannel => "outside_channel",
            Self::MovingUp => "moving_up",
            Self::MovingDown => "moving_down",
            Self::MovingUpPct => "moving_up_pct",
            Self::MovingDownPct => "moving_down_pct",
        }
    }

    /// The condition title, as a message or a chip prints it.
    #[must_use]
    pub fn phrase(self) -> &'static str {
        match self {
            Self::Above => "Greater Than",
            Self::Below => "Less Than",
            Self::Crosses => "Crossing",
            Self::CrossesUp => "Crossing Up",
            Self::CrossesDown => "Crossing Down",
            Self::EnteringChannel => "Entering Channel",
            Self::ExitingChannel => "Exiting Channel",
            Self::InsideChannel => "Inside Channel",
            Self::OutsideChannel => "Outside Channel",
            Self::MovingUp => "Moving Up",
            Self::MovingDown => "Moving Down",
            Self::MovingUpPct => "Moving Up %",
            Self::MovingDownPct => "Moving Down %",
        }
    }

    /// Whether it takes a second price, `upper`.
    #[must_use]
    pub fn channel(self) -> bool {
        matches!(
            self,
            Self::EnteringChannel
                | Self::ExitingChannel
                | Self::InsideChannel
                | Self::OutsideChannel
        )
    }

    /// Whether it is a move over bars, `value` and `bars`.
    #[must_use]
    pub fn moving(self) -> bool {
        matches!(
            self,
            Self::MovingUp | Self::MovingDown | Self::MovingUpPct | Self::MovingDownPct
        )
    }

    /// Whether its move is in percent.
    #[must_use]
    pub fn percent(self) -> bool {
        matches!(self, Self::MovingUpPct | Self::MovingDownPct)
    }

    #[must_use]
    pub fn from_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|when| when.word() == word)
    }
}

/// When an alert tripped, at what price (`null` for an instant), and
/// whether the user has read it in the Alerts log.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct Fired {
    /// When it tripped, UTC seconds.
    pub at_utc: i64,
    /// The price it tripped at, `None` for an instant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price: Option<f64>,
    /// Whether the user has read it in the Alerts log.
    #[serde(default)]
    pub read: bool,
    /// Outside its alert's schedule: logged, told to no one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub muted: bool,
    /// When a late poll logged it, past `at_utc`; `None` when on time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logged_utc: Option<i64>,
}

/// One note left on a Desk, by whoever left it: an external agent through
/// `desk/<id>/notes/add`, or a client that named itself something else.
#[derive(
    Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
pub struct Note {
    /// When it was written, UTC seconds.
    pub at_utc: i64,
    /// Who wrote it — the MCP client's own name (`claude-code`), or `wire` for
    /// a caller that named nobody.
    pub author: String,
    /// The note verbatim.
    pub text: String,
}

/// Per-layout pane sync, the layout toggles: a symbol or interval
/// change on one chart pane moves the others; the crosshair is drawn on every
/// pane at the hovered time; `time` and `date_range` are the window's to
/// apply across its charts.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(deny_unknown_fields)]
pub struct Sync {
    /// A symbol change on one chart pane moves the others.
    pub symbol: bool,
    /// An interval change on one chart pane moves the others.
    pub interval: bool,
    /// The crosshair is drawn on every pane at the hovered time.
    pub crosshair: bool,
    /// The window applies one time across its charts.
    #[serde(default)]
    pub time: bool,
    /// The window applies one date range across its charts.
    #[serde(default)]
    pub date_range: bool,
}

impl Default for Sync {
    fn default() -> Self {
        Self {
            symbol: false,
            interval: false,
            crosshair: true,
            time: false,
            date_range: false,
        }
    }
}

/// One pane of a chart's stack, top to bottom:
/// the price's (`main`) or indicators' own, each with its price axis.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct ViewPane {
    /// Whether it is the price pane.
    #[serde(default)]
    pub main: bool,
    /// The indicator ids drawn in it.
    #[serde(default)]
    pub indicators: Vec<String>,
    /// Its height against the others' (its stretch factor).
    pub share: f64,
    /// Collapsed; the price pane never is, and some pane stays open.
    #[serde(default)]
    pub collapsed: bool,
    /// Drawn alone, filling the stack; at most one pane is.
    #[serde(default)]
    pub maximized: bool,
    /// An indicator pane's own log scale (its axis foot's `L`); the price pane's is `PaneView::scale`.
    #[serde(default)]
    pub log: bool,
}

/// One chart pane's view picks, set by `set_view` and drawn by the window;
/// on any other kind, only `link` and `provider`.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneView {
    pub scale: Scale,
    pub style: ChartStyle,
    /// The renko/range box; `None` is the ATR box.
    #[serde(rename = "box")]
    pub box_size: Option<f64>,
    /// Items drawn in percent over this pane's, at most 3.
    pub compare: Vec<taji_brokerage::Subject>,
    pub profile: bool,
    /// The link group, on any kind: a symbol or interval switch on any chart
    /// in it moves every other, across the desk's layouts, and its other
    /// panes follow its first chart.
    #[serde(default)]
    pub link: Option<Link>,
    /// The tool the pane was built from (`RecipePane.from`); absent, none. Skipped when none, so a record without it is byte-identical to one written before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// A spread pane draws each leg's closes beside its net.
    #[serde(default)]
    pub legs: bool,
    /// The pane stack; empty is the window's default.
    #[serde(default)]
    pub panes: Vec<ViewPane>,
    /// The price axis drawn top to bottom.
    #[serde(default)]
    pub invert: bool,
    /// Price units per bar width while the price is locked to the bars; `None` unlocked.
    #[serde(default)]
    pub ratio: Option<f64>,
    #[serde(default)]
    pub axis: Axis,
    #[serde(default)]
    pub settings: crate::settings::ChartSettings,
    /// Bars the serving provider adjusts for cash dividends (the
    /// ADJ toggle); Taji computes no adjustment.
    #[serde(default)]
    pub adjust_dividends: bool,
    /// The session the pane's intraday stock bars cover; `None` is the
    /// class's own ([`taji_brokerage::EquitySession`]), as a record from
    /// before the field reads.
    #[serde(default)]
    pub session: Option<taji_brokerage::EquitySession>,
    /// The provider the pane's bars are pinned to; `None` the hub's ranking.
    #[serde(default, with = "taji_brokerage::read::provider_word::option")]
    pub provider: Option<taji_brokerage::ProviderId>,
    /// The bars the window's plot holds in its default frame (`set_width`),
    /// which the pane's loads are sized by; 0 until a window says.
    #[serde(default)]
    pub bars: usize,
}

impl PaneView {
    /// The pane switched to `item`: a box sized for another item means
    /// nothing here, nor do legs off a spread.
    pub fn switched(&mut self, item: &taji_brokerage::Subject) {
        self.box_size = None;
        self.legs &= matches!(item, taji_brokerage::Subject::Spread(_));
    }
}

/// The five chart-syncing groups, by their emoji: 🔶 🍀 💧 ❤ 💩.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "SyncGroup")]
pub enum Link {
    Rhomb,
    Leaf,
    Drop,
    Heart,
    Poo,
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "PriceScale")]
pub enum Scale {
    #[default]
    Linear,
    Log,
    Percent,
    /// The first visible bar's close is 100.
    Indexed,
}

/// The side the price axis draws on.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    #[default]
    Right,
    Left,
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ChartStyle {
    #[default]
    Candles,
    Bars,
    HollowCandles,
    VolumeCandles,
    Line,
    LineMarkers,
    StepLine,
    Area,
    HlcArea,
    Baseline,
    Columns,
    HighLow,
    Heikin,
    Renko,
    LineBreak,
    Kagi,
    PointFigure,
    Range,
}

impl Desk {
    /// Every id it holds from the desks' counter: its layout's panes, popup
    /// and splits, every shelved layout's, and its answers'.
    pub(crate) fn ids(&self) -> Vec<u32> {
        let mut ids = self.layout.as_grid().map_or_else(Vec::new, |g| {
            let mut ids = g.pane_ids();
            ids.extend(g.popup());
            ids.extend(g.tree().map_or_else(Vec::new, Tree::splits));
            ids
        });
        ids.extend(
            (self.layouts.iter())
                .filter_map(|s| s.shelved.as_ref())
                .flat_map(crate::persist::ShelvedLayout::ids),
        );
        ids.extend(self.answers.iter().map(|a| a.pane_id));
        ids
    }

    /// Why each pane of the layout shown, and each answer, whose props this
    /// Taji cannot read is so, by pane id.
    #[must_use]
    pub fn unread(&self) -> std::collections::BTreeMap<PaneId, String> {
        let panes = (self.layout.as_grid().into_iter())
            .flat_map(PaneLayout::panes_iter)
            .filter_map(|(id, pane)| {
                let pane = pane.as_any();
                let pane = pane.downcast_ref::<crate::pane_layout::KindPane>()?;
                Some((id, pane.unread.clone()?))
            });
        let answers =
            (self.answers.iter()).filter_map(|one| Some((one.pane_id, one.unread.clone()?)));
        panes.chain(answers).collect()
    }

    /// The items on its lists, the active one's first, shelved ones included.
    pub fn items(&self) -> impl Iterator<Item = &taji_brokerage::Subject> {
        (self.watchlist.iter())
            .chain(self.watchlists.shelved.iter().flat_map(|list| &list.rows))
            .filter_map(|row| match row {
                Listed::Item(item) => Some(item),
                Listed::Section(_) => None,
            })
    }

    /// Each product and tool column the desk names, with the symbols it is
    /// read on: each active or paused alert's operands, on its symbol; then
    /// each added watchlist column, on [`Self::items`]. An ended alert names
    /// none.
    pub fn columns(&self) -> impl Iterator<Item = NamedColumn<'_>> {
        let alerts = (self.watches.iter())
            .filter(|watch| matches!(watch.state, State::Active | State::Paused))
            .filter_map(|watch| match &watch.trigger {
                Trigger::Level { symbol, .. } => Some((&watch.trigger, symbol)),
                Trigger::Instant { .. } => None,
            })
            .flat_map(|(trigger, symbol)| {
                trigger.operands().filter_map(move |one| {
                    let column = match one {
                        Operand::Product { product } => ColumnRef::Product(product),
                        Operand::Tool { tool } => ColumnRef::Tool(tool),
                        _ => return None,
                    };
                    Some(NamedColumn {
                        column,
                        symbols: vec![symbol],
                        listed: false,
                    })
                })
            });
        let items: Vec<&taji_brokerage::Subject> = self.items().collect();
        let listed = (self.watchlists.columns.iter()).filter_map(move |column| {
            let column = match column {
                WatchColumn::Product { product } => ColumnRef::Product(product),
                WatchColumn::Tool { tool } => ColumnRef::Tool(tool),
                WatchColumn::Figure(_) => return None,
            };
            Some(NamedColumn {
                column,
                symbols: items.clone(),
                listed: true,
            })
        });
        alerts.chain(listed)
    }

    /// Construct a desk from a pre-built [`PaneLayout`]. Production callers
    /// route through [`Desks`] mutators (which mint the desk); this
    /// constructor exists for tests + the cold-boot recovery path (1.8/D).
    ///
    /// This is the `PaneLayout`-handoff seam:
    /// the caller hands in a `PaneLayout`, and it is wrapped into
    /// [`DeskLayout::Grid`] right here. Every existing caller — production
    /// and the ~30 test call sites across this crate and `taji` — keeps
    /// compiling unchanged.
    #[must_use]
    pub fn new(layout: PaneLayout) -> Self {
        Self::new_with_layout(DeskLayout::Grid(layout))
    }

    fn new_with_layout(layout: DeskLayout) -> Self {
        let now = chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now());
        Self {
            id: DeskId::new(),
            name: None,
            layout,
            last_active_at: now,
            primary_chart_pane_id: None,
            sync: Sync::default(),
            pane_views: std::collections::BTreeMap::new(),
            annotations: std::collections::HashMap::new(),
            agent_pane_provenance: std::collections::HashMap::new(),
            notes: Vec::new(),
            created_at: now.timestamp(),
            capital_allocation: 0.0,
            series: Vec::new(),
            watches: Vec::new(),
            watchlist: Vec::new(),
            watchlists: Watchlists::default(),
            symbol_notes: Vec::new(),
            popup_rect: None,
            layouts: crate::persist::LayoutSlot::first(),
            answers: Vec::new(),
        }
    }

    /// The active layout's id; `None` only mid-pick.
    #[must_use]
    pub fn active_layout(&self) -> Option<u32> {
        self.layouts
            .iter()
            .find(|s| s.shelved.is_none())
            .map(|s| s.id)
    }

    /// Put the active layout away into its slot and answer its grid, whose
    /// panes the caller tears down. The desk is `Empty` until
    /// [`Desk::unshelve`] or [`Self::open_layout`].
    pub fn shelve(&mut self) -> DeskLayout {
        let shelf = crate::persist::capture_shelf(self);
        if let Some(slot) = self.layouts.iter_mut().find(|s| s.shelved.is_none()) {
            slot.shelved = Some(shelf);
        }
        self.primary_chart_pane_id = None;
        self.pane_views.clear();
        self.sync = Sync::default();
        self.popup_rect = None;
        self.agent_pane_provenance.clear();
        std::mem::replace(&mut self.layout, DeskLayout::Empty)
    }

    /// A new active layout at the end of the strip, after [`Self::shelve`];
    /// answers its id. Its grid is the caller's to install.
    pub fn open_layout(&mut self, name: Option<String>) -> u32 {
        let id = self.layouts.iter().map(|s| s.id).max().unwrap_or(0) + 1;
        self.layouts.push(crate::persist::LayoutSlot {
            id,
            name: name.unwrap_or_else(|| format!("Layout {id}")),
            shelved: None,
        });
        id
    }

    /// Put the layouts in `ids`' order. `false`, with nothing moved, unless
    /// `ids` names each layout once.
    pub fn reorder_layouts(&mut self, ids: &[u32]) -> bool {
        if !names_each_once(self.layouts.iter().map(|slot| slot.id), ids) {
            return false;
        }
        self.layouts
            .sort_by_cached_key(|slot| ids.iter().position(|id| *id == slot.id));
        true
    }

    /// The layout a removal of `id` makes active: its left neighbour, else its
    /// right. `None` for an unknown id or the only layout.
    #[must_use]
    pub fn neighbour_of(&self, id: u32) -> Option<u32> {
        let at = self.layouts.iter().position(|s| s.id == id)?;
        at.checked_sub(1)
            .or_else(|| (at + 1 < self.layouts.len()).then_some(at + 1))
            .map(|ix| self.layouts[ix].id)
    }

    /// Install `pane` as the sole pane of an `Empty` desk, its root, as its
    /// chart pane.
    pub fn install_single(&mut self, id: PaneId, pane: Box<dyn taji_chart::Pane>) {
        debug_assert!(
            self.layout.is_empty(),
            "install_single on a desk with panes would discard them"
        );
        let mut grid = PaneLayout::create();
        grid.insert_pane_with(id, move |_| pane);
        grid.set_workspace_layout(Tree::single(id))
            .expect("invariant: the one inserted pane is valid as the root");
        self.layout = DeskLayout::Grid(grid);
        self.set_primary_chart_pane_id(id);
    }

    /// Records the chart pane id for this desk. Called once after the
    /// chart pane is inserted into the desk's PaneLayout.
    pub fn set_primary_chart_pane_id(&mut self, id: PaneId) {
        self.primary_chart_pane_id = Some(id);
    }

    /// Resolve a [`taji_chart::ChartBinding`] for spawning a new ChartPane via
    /// `add_pane` or `set_layout`. 3-tier fallback chain — always returns a usable
    /// binding so the user never hits a silent no-op when invoking the verb on
    /// a non-chart pane.
    ///
    /// Tiers:
    /// 1. **Active pane is a `ChartPane`** — clone its binding (preserves the
    ///    user's mental model: "duplicate / fork from what I'm looking at").
    /// 2. **First `ChartPane` in the active Desk's `panes_iter()`** — covers
    ///    the case where the user invoked the verb on a non-chart pane (stub /
    ///    future inspector pane). Iteration order is `HashMap`-unspecified;
    ///    "first" means "any" for this fallback.
    /// 3. **Hard-coded SPY 5m default** — defense-in-depth for the structurally
    ///    impossible "Desk with zero `ChartPane`s" case (the
    ///    [`Self::primary_chart_pane_id`] invariant says this can't happen post-desk-
    ///    creation; a `debug_assert!(false, ...)` trips in dev builds while
    ///    release falls back to SPY 5m so the user is never blocked).
    ///
    /// The returned binding feeds straight into [`taji_chart::ChartPane::new`]
    /// + the pipeline's `subscribe(&symbol, timeframe, None)` call.
    #[must_use]
    pub fn resolve_extra_pane_binding(&self) -> taji_chart::ChartBinding {
        if let Some(grid) = self.layout.as_grid() {
            // Tier 1: active pane is a ChartPane → clone its binding.
            if let Some(active_id) = grid.active_pane()
                && let Some(pane) = grid.chart_pane(active_id)
            {
                return pane.binding().clone();
            }

            // Tier 2: first ChartPane in the active Desk → clone its binding.
            for (_, pane) in grid.panes_iter() {
                if let Some(chart) = pane.as_any().downcast_ref::<taji_chart::ChartPane>() {
                    return chart.binding().clone();
                }
            }
        }

        // Tier 3: SPY 5m default when no chart pane is present (e.g. an Empty
        // layout or one holding only non-chart panes).
        taji_chart::ChartBinding::new(
            "equity:SPY".parse().expect("an item"),
            taji_types::Timeframe::FiveMinute,
        )
    }

    // ── Layout verbs ──
    //
    // Each leaves `Empty` when no pane is left and re-designates the chart
    // pane (`settle`). `resize` changes neither, so the caller reaches it
    // through `layout.as_grid_mut()`.

    /// The layout an adding verb works on: an `Empty` desk becomes an empty
    /// canvas.
    fn grid_mut(&mut self) -> &mut PaneLayout {
        if self.layout.is_empty() {
            self.layout = DeskLayout::Grid(PaneLayout::create());
        }
        match &mut self.layout {
            DeskLayout::Grid(grid) => grid,
            DeskLayout::Empty => unreachable!("an Empty desk was just given a canvas"),
        }
    }

    /// No pane left is `Empty`; the chart pane is the focused pane when that
    /// is a chart, else the live chart it names, else the first in slot
    /// order, else a chart popup, else none.
    fn settle(&mut self) {
        let Some(grid) = self.layout.as_grid() else {
            return;
        };
        if grid.tree().is_none() && grid.popup().is_none() {
            self.layout = DeskLayout::Empty;
            self.primary_chart_pane_id = None;
            return;
        }
        let focused = grid
            .active_pane()
            .filter(|&id| grid.chart_pane(id).is_some());
        if focused.is_some() {
            self.primary_chart_pane_id = focused;
            return;
        }
        if self
            .primary_chart_pane_id
            .is_some_and(|id| grid.chart_pane(id).is_some())
        {
            return;
        }
        self.primary_chart_pane_id = grid
            .pane_ids()
            .into_iter()
            .chain(grid.popup())
            .find(|&id| grid.chart_pane(id).is_some());
    }

    /// Replace the layout's tree over panes already inserted.
    ///
    /// # Errors
    /// [`PaneLayoutError::NoActivePane`] on an `Empty` desk; see
    /// [`PaneLayout::set_workspace_layout`].
    pub fn set_workspace_layout(
        &mut self,
        tree: Tree,
    ) -> Result<HashMap<PaneId, DirtyReasons>, PaneLayoutError> {
        let dirty = self
            .layout
            .as_grid_mut()
            .ok_or(PaneLayoutError::NoActivePane)?
            .set_workspace_layout(tree)?;
        self.settle();
        Ok(dirty)
    }

    /// See [`PaneLayout::set_preset`]. Refused on an `Empty` desk, which
    /// [`Desks::birth_from_empty`] gives its first pane.
    ///
    /// # Errors
    /// [`PaneLayoutError::NoActivePane`] on an `Empty` desk; see
    /// [`PaneLayout::set_preset`].
    pub fn set_preset(
        &mut self,
        preset: Preset,
        mint: impl FnMut() -> u32,
        make_pane: impl FnMut(PaneId) -> Box<dyn taji_chart::Pane>,
    ) -> Result<(), PaneLayoutError> {
        self.layout
            .as_grid_mut()
            .ok_or(PaneLayoutError::NoActivePane)?
            .set_preset(preset, mint, make_pane)?;
        self.settle();
        Ok(())
    }

    /// See [`PaneLayout::add_pane`]; on an `Empty` desk the pane is the root.
    ///
    /// # Errors
    /// See [`PaneLayout::add_pane`].
    pub fn add_pane<F>(
        &mut self,
        id: PaneId,
        kind: &PaneKindRecord,
        anchor: Option<PaneId>,
        position: Position,
        mint: impl FnMut() -> u32,
        make_pane: F,
    ) -> Result<PaneId, PaneLayoutError>
    where
        F: FnOnce(PaneId) -> Box<dyn taji_chart::Pane>,
    {
        let added = self
            .grid_mut()
            .add_pane(id, kind, anchor, position, mint, make_pane);
        self.settle();
        added
    }

    /// See [`PaneLayout::move_pane`].
    ///
    /// # Errors
    /// [`PaneLayoutError::NoActivePane`] on an `Empty` desk; see
    /// [`PaneLayout::move_pane`].
    pub fn move_pane(
        &mut self,
        pane: PaneId,
        anchor: Option<PaneId>,
        position: Position,
        mint: impl FnMut() -> u32,
    ) -> Result<(), PaneLayoutError> {
        self.layout
            .as_grid_mut()
            .ok_or(PaneLayoutError::NoActivePane)?
            .move_pane(pane, anchor, position, mint)?;
        self.settle();
        Ok(())
    }

    /// See [`PaneLayout::set_active_pane`].
    ///
    /// # Errors
    /// [`PaneLayoutError::NoActivePane`] on an `Empty` desk; see
    /// [`PaneLayout::set_active_pane`].
    pub fn focus(&mut self, id: PaneId) -> Result<(), PaneLayoutError> {
        self.layout
            .as_grid_mut()
            .ok_or(PaneLayoutError::NoActivePane)?
            .set_active_pane(id)?;
        self.settle();
        Ok(())
    }

    /// See [`PaneLayout::close_pane`]. Closing the chart pane hands the
    /// designation on; closing the last pane leaves `Empty`.
    ///
    /// # Errors
    /// [`PaneLayoutError::NoActivePane`] on an `Empty` desk; see
    /// [`PaneLayout::close_pane`].
    pub fn close_pane(&mut self, id: PaneId) -> Result<(), PaneLayoutError> {
        self.layout
            .as_grid_mut()
            .ok_or(PaneLayoutError::NoActivePane)?
            .close_pane(id)?;
        self.settle();
        Ok(())
    }

    /// See [`PaneLayout::popup_pane`]; an `Empty` desk takes the popup as its
    /// one pane.
    ///
    /// # Errors
    /// See [`PaneLayout::popup_pane`].
    pub fn popup(
        &mut self,
        kind: &PaneKindRecord,
        make: impl FnOnce() -> (PaneId, Box<dyn taji_chart::Pane>),
    ) -> Result<PaneId, PaneLayoutError> {
        let opened = self.grid_mut().popup_pane(kind, make);
        self.settle();
        opened
    }

    /// Window-bounds change; delegates to [`PaneLayout::on_window_resized`].
    pub fn on_window_resized(&mut self, new_bounds: Rect) -> HashMap<PaneId, DirtyReasons> {
        // `Empty` has no `PaneLayout` to cache bounds on and no panes to
        // dispatch `Resize` to: a no-op, NOT a refusal.
        let Some(grid) = self.layout.as_grid_mut() else {
            return HashMap::new();
        };
        grid.on_window_resized(new_bounds)
    }
}

/// Whether `ids` names each of `held` once.
fn names_each_once<T: Copy + Eq + std::hash::Hash>(
    held: impl Iterator<Item = T>,
    ids: &[T],
) -> bool {
    let given: HashSet<T> = ids.iter().copied().collect();
    given.len() == ids.len() && given == held.collect()
}

// ─── Desks — runtime root ─────────────────────────────

/// The runtime root. Owns the entire stack of desks the user has open; only
/// one is active at a time. Switching is instant — `set_active` swaps
/// `active_id`.
///
/// **Identity.** Each [`Desk`] is identified by its [`DeskId`]
/// (minted by `Desks`); desks are stable across reorderings. The
/// active workspace is referenced by [`DeskId`]
/// (O(N) lookup accepted; ID survives consumer reordering).
/// Positional callers convert at the dispatch boundary via
/// `stack.all()[idx].id`.
///
/// **Globally-unique ids.** One counter mints every pane id and every split
/// id across the stack, so neither collides across desks or layouts; a
/// cross-workspace move preserves the id (no rebind, no resubscribe).
///
/// **Layout epoch.** `layout_epoch` is bumped on add, remove and
/// `set_active` of a desk, never by a layout verb inside one.
pub struct Desks {
    desks: Vec<Desk>,
    /// Identifies the currently-active desk by ID rather than positional
    /// index. O(N) lookup accepted for active
    /// access (small desk counts; ID survives consumer reordering). `None`
    /// exactly when the list is empty.
    active_id: Option<DeskId>,

    /// Bumped on any structural mutation of the desk list.
    layout_epoch: u64,

    /// The pane and split id counter. Widens to `u64` — the
    /// `PaneId` type itself stays `u32` (per `taji-chart::pane::PaneId`),
    /// `mint_pane_id` casts on extraction with a `debug_assert!` on overflow.
    /// At 4 billion pane mints over the workspace lifetime, overflow is a
    /// non-issue in practice.
    next_pane_id: u64,
}

impl Desks {
    /// No desks, none active: a fresh boot.
    ///
    /// `next_pane_id` initializes to `1` so the first `mint_pane_id` returns
    /// the same starting id [`PaneLayout`] uses today (per `pane_layout.rs`
    /// constants).
    #[must_use]
    pub fn empty() -> Self {
        Self {
            desks: Vec::new(),
            active_id: None,
            layout_epoch: 0,
            next_pane_id: 1,
        }
    }

    /// Reconstruct a [`Desks`] from already-restored desks — the
    /// stack-level half of the `from_record` family. Desks are built by
    /// [`Desk::from_record`] (the caller owns
    /// the per-desk pane construction + rebind closure); this constructor wires
    /// them into the runtime root, restoring the active desk.
    ///
    /// **Order.** `desks` is taken in the caller's vec order. No reordering.
    ///
    /// **`next_pane_id` is computed from the data (invariant).** It is
    /// `max(every restored pane and split id across every desk, shelved
    /// layouts included) + 1`, NOT the persisted
    /// counter — defense in depth: a persisted counter lower than `max + 1`
    /// (corruption, a manual edit, a pre-invariant write) would let
    /// [`Self::mint_pane_id`] collide with a live id and trip the
    /// `insert_pane_with` occupied-entry panic. Computing from the live ids makes
    /// the invariant hold by construction. An empty stack (no pane ids anywhere)
    /// falls back to `1` (the fresh-stack starting value).
    ///
    /// **`active_id`.** Restored from `active_id` if that id is
    /// present in the set; otherwise (absent / corrupt) falls back to the
    /// first desk, or none when `desks` is empty — never panics on a stale
    /// persisted active id.
    ///
    /// `layout_epoch` starts at `0` (a fresh process generation; the counter is
    /// meaningless across boots).
    pub fn from_records(
        desks: Vec<Desk>,
        active_id: Option<DeskId>,
    ) -> Result<Self, crate::persist::RestoreError> {
        let max_id: u64 = desks
            .iter()
            .flat_map(Desk::ids)
            .map(u64::from)
            .max()
            .unwrap_or(0);
        let next_pane_id = max_id + 1;

        // active_id: restore if present in the set, else fall back to the
        // first desk (defense against a stale/corrupt persisted active id).
        let active_id = active_id
            .filter(|id| desks.iter().any(|t| t.id == *id))
            .or_else(|| desks.first().map(|desk| desk.id));

        Ok(Self {
            desks,
            active_id,
            layout_epoch: 0,
            next_pane_id,
        })
    }

    /// Mint a new globally-unique id, a pane's or a split's.
    pub fn mint_pane_id(&mut self) -> PaneId {
        mint(&mut self.next_pane_id)
    }

    /// The active desk and the id counter, borrowed apart so a verb can mint
    /// while it edits the desk.
    fn active_and_mint(&mut self) -> Result<(&mut Desk, impl FnMut() -> u32), PaneLayoutError> {
        let active_id = self.active_id;
        let next = &mut self.next_pane_id;
        let desk = self
            .desks
            .iter_mut()
            .find(|t| Some(t.id) == active_id)
            .ok_or(PaneLayoutError::NoActivePane)?;
        Ok((desk, move || mint(next)))
    }

    /// Desk `id` and the id counter, borrowed apart.
    pub(crate) fn desk_and_counter(
        &mut self,
        id: DeskId,
    ) -> Result<(&mut Desk, &mut u64), PaneLayoutError> {
        let desk = self
            .desks
            .iter_mut()
            .find(|desk| desk.id == id)
            .ok_or(PaneLayoutError::NoActivePane)?;
        Ok((desk, &mut self.next_pane_id))
    }

    // ── Layout verbs on the active desk, minting from the one counter ──

    /// Mint a pane id and place a pane built by `make_pane` on the active
    /// desk; see [`Desk::add_pane`].
    ///
    /// # Errors
    /// [`PaneLayoutError::NoActivePane`] with no desk; see
    /// [`PaneLayout::add_pane`].
    pub fn add_pane<F>(
        &mut self,
        kind: &PaneKindRecord,
        anchor: Option<PaneId>,
        position: Position,
        make_pane: F,
    ) -> Result<PaneId, PaneLayoutError>
    where
        F: FnOnce(PaneId) -> Box<dyn taji_chart::Pane>,
    {
        let (desk, mut mint) = self.active_and_mint()?;
        let id = mint();
        desk.add_pane(id, kind, anchor, position, mint, make_pane)
    }

    /// See [`Desk::move_pane`], on the active desk.
    ///
    /// # Errors
    /// [`PaneLayoutError::NoActivePane`] with no desk; see
    /// [`PaneLayout::move_pane`].
    pub fn move_pane(
        &mut self,
        pane: PaneId,
        anchor: Option<PaneId>,
        position: Position,
    ) -> Result<(), PaneLayoutError> {
        let (desk, mint) = self.active_and_mint()?;
        desk.move_pane(pane, anchor, position, mint)
    }

    /// See [`Desk::carry`], on desk `id`, minting from the one counter.
    ///
    /// # Errors
    /// [`PaneLayoutError::NoActivePane`] for a desk not held; see
    /// [`Desk::carry`].
    pub fn carry(
        &mut self,
        id: DeskId,
        pane: PaneId,
        to: u32,
        anchor: Option<PaneId>,
        position: Position,
    ) -> Result<(), PaneLayoutError> {
        let (desk, next) = self.desk_and_counter(id)?;
        desk.carry(pane, to, anchor, position, || mint(next))
    }

    /// See [`Desk::carry_live`], on desk `id`, minting from the one counter.
    ///
    /// # Errors
    /// [`PaneLayoutError::NoActivePane`] for a desk not held; see
    /// [`Desk::carry_live`].
    pub fn carry_live(
        &mut self,
        id: DeskId,
        pane: PaneId,
        anchor: Option<PaneId>,
        position: Position,
        build: impl FnOnce(&crate::PaneRecord) -> Result<Box<dyn taji_chart::Pane>, PaneLayoutError>,
        rebind: &mut crate::IndicatorRebind<'_>,
    ) -> Result<(), PaneLayoutError> {
        let (desk, next) = self.desk_and_counter(id)?;
        desk.carry_live(pane, anchor, position, || mint(next), build, rebind)
    }

    /// See [`Desk::popup`], on the active desk; `make_pane` builds a new
    /// popup at a freshly minted id.
    ///
    /// # Errors
    /// [`PaneLayoutError::NoActivePane`] with no desk; see
    /// [`PaneLayout::popup_pane`].
    pub fn popup<F>(
        &mut self,
        kind: &PaneKindRecord,
        make_pane: F,
    ) -> Result<PaneId, PaneLayoutError>
    where
        F: FnOnce(PaneId) -> Box<dyn taji_chart::Pane>,
    {
        let (desk, mut mint) = self.active_and_mint()?;
        desk.popup(kind, || {
            let id = mint();
            (id, make_pane(id))
        })
    }

    /// Birth branch: materialize `Empty → Grid` and install `id` — caller-minted via
    /// [`Self::mint_pane_id`] — as the desk's sole pane. The ONE
    /// production caller is `dispatch_agent_pane`'s `SetLayout` arm (the `taji` binary): when
    /// the active desk is `Empty`, this installs the birth-specific first pane BEFORE the
    /// ordinary [`Self::set_preset`] runs — which then fills the preset's other slots,
    /// exactly as if the birth pane had always been there.
    ///
    /// `make_pane` MUST build the pane already bound to its FINAL resolved
    /// binding ("binding slot 0 at install kills its
    /// double-subscribe") — unlike the panes `set_preset` builds, this pane is
    /// never rebound by a subsequent mismatch check.
    ///
    /// A no-op with no active desk. Debug-asserts the active desk is `Empty`.
    pub fn birth_from_empty<F>(&mut self, id: PaneId, make_pane: F)
    where
        F: FnOnce(PaneId) -> Box<dyn taji_chart::Pane>,
    {
        let Some(desk) = self.active_mut() else {
            return;
        };
        desk.install_single(id, make_pane(id));
    }

    /// `set_layout` on the active desk; see [`PaneLayout::set_preset`].
    ///
    /// # Errors
    /// [`PaneLayoutError::NoActivePane`] with no desk or an `Empty` one; see
    /// [`PaneLayout::set_preset`].
    pub fn set_preset<F>(&mut self, preset: Preset, make_pane: F) -> Result<(), PaneLayoutError>
    where
        F: FnMut(PaneId) -> Box<dyn taji_chart::Pane>,
    {
        let (desk, mint) = self.active_and_mint()?;
        desk.set_preset(preset, mint, make_pane)
    }

    // ── Desk lifecycle (set_active / add / remove) ─────────────────────

    /// Switch the active workspace to `desk_id`:
    ///
    /// 1. id-lookup (return [`DesksError::NotFound`] if missing)
    /// 2. idempotent guard at `desk_id == self.active_id` returns
    ///    `Ok(())` (no event, no epoch bump)
    /// 3. update `active_id`
    /// 4. bump `layout_epoch` (structural mutation)
    ///
    /// **Does NOT update `last_active_at`**: focus is view state, not activity — see the field
    /// rustdoc on [`Desk::last_active_at`] for the activity-not-focus
    /// invariant.
    ///
    /// The lookup is O(N); positional callers convert
    /// at the dispatch boundary via `stack.all()[idx].id`.
    pub fn set_active(&mut self, desk_id: DeskId) -> Result<(), DesksError> {
        // Idempotent guard — re-asserting current active is a no-op.
        if Some(desk_id) == self.active_id {
            return Ok(());
        }
        // Locate the destination desk; absent id is a misuse error.
        if !self.desks.iter().any(|t| t.id == desk_id) {
            return Err(DesksError::NotFound(desk_id));
        }

        self.active_id = Some(desk_id);
        // Structural mutation bumps stack-level epoch.
        // `wrapping_add` is defensive vs u64 overflow on a long-lived
        // desk; wrap-to-zero collides only with epoch 0 which only
        // appears on a freshly-constructed stack.
        self.layout_epoch = self.layout_epoch.wrapping_add(1);
        // Activity-not-focus invariant (Subtask 9.fix.1) — do NOT bump
        // `last_active_at` here. See `Desk::last_active_at`.
        Ok(())
    }

    /// A new desk over `new_layout` below the active one, focused; see
    /// [`Self::add`].
    pub fn add_below_active(&mut self, new_layout: PaneLayout) -> Result<DeskId, DesksError> {
        Ok(self.add(Desk::new(new_layout)))
    }

    /// Insert `desk` below the active one (at the end when none is active)
    /// and switch focus to it, so the first desk added is the active one.
    ///
    /// Returns the desk's [`DeskId`].
    pub fn add(&mut self, desk: Desk) -> DeskId {
        let new_id = desk.id;
        // Position the new desk immediately after the active one. The
        // active-idx lookup is internal-only — public callers identify
        // desks by id
        let new_idx = self
            .active_idx_internal()
            .map_or(self.desks.len(), |idx| idx + 1);
        self.desks.insert(new_idx, desk);
        // Auto-switch to the freshly-inserted workspace. `set_active`
        // handles the epoch bump (NOT
        // `last_active_at` — Subtask 9.fix.1; the new desk already
        // carries `last_active_at` set to now from `Desk::new`, which
        // IS the genuine-creation activity stamp). The `.expect(...)` is
        // invariant-driven (we just inserted the desk at `new_idx`, so
        // the id-lookup inside `set_active` cannot fail). NLL handles the
        // sequential `&mut self` calls — `insert` returns before
        // `set_active` takes its borrow.
        self.set_active(new_id)
            .expect("invariant: just-inserted desk id resolves in set_active");
        new_id
    }

    /// Put the desks in `ids`' order. `false`, with nothing moved, unless
    /// `ids` names each desk once.
    pub fn reorder(&mut self, ids: &[DeskId]) -> bool {
        if !names_each_once(self.desks.iter().map(|desk| desk.id), ids) {
            return false;
        }
        self.desks
            .sort_by_cached_key(|desk| ids.iter().position(|id| *id == desk.id));
        self.layout_epoch = self.layout_epoch.wrapping_add(1);
        true
    }

    /// Remove the workspace with the given `desk_id`. The last one may go,
    /// leaving none active. Unknown ids return [`DesksError::NotFound`].
    ///
    /// Active-shift semantics (4 cases — expressed in terms of the active
    /// desk's *position* computed internally):
    /// - `removed_idx > active_idx`: no shift.
    /// - `removed_idx < active_idx`: the active desk's identity is
    ///   unchanged (its positional index simply shifts down by 1, which is
    ///   invisible to the id-based field).
    /// - `removed_idx == active_idx` (active removal): switch to
    ///   predecessor (`active_idx.saturating_sub(1)` clamped to `len - 1`
    ///   for the `removed_idx == 0` active-removal case where the new
    ///   active is what used to be `desks[1]`), or to none when it was the
    ///   last.
    /// - `layout_epoch` bumps in all paths (structural mutation).
    ///
    /// The position of the removed desk is computed internally from `desk_id`.
    pub fn remove(&mut self, desk_id: DeskId) -> Result<(), DesksError> {
        let removed_idx = self
            .desks
            .iter()
            .position(|t| t.id == desk_id)
            .ok_or(DesksError::NotFound(desk_id))?;

        // Compute the active desk's position pre-removal so we can
        // detect active-removal + predecessor-bias case.
        let active_idx_pre = self.active_idx_internal();
        let was_active = active_idx_pre == Some(removed_idx);
        self.desks.remove(removed_idx);

        // Active-shift recompute. The new len is len()-1 (already removed).
        // The `removed_idx < active_idx_pre` case requires no field update:
        // identifying the active desk by id means the positional shift is
        // invisible at the field level.
        if was_active {
            // Predecessor bias; clamp to len-1 for the removed_idx==0
            // active-removal case where there is no predecessor (new active
            // is what used to be desks[1]).
            let new_active_idx = removed_idx
                .saturating_sub(1)
                .min(self.desks.len().saturating_sub(1));
            self.active_id = self.desks.get(new_active_idx).map(|desk| desk.id);
        }

        // Structural mutation bumps stack-level epoch unconditionally.
        // Activity-not-focus invariant (Subtask 9.fix.1) — the predecessor's
        // auto-promotion is NOT activity, so its `last_active_at` stays put.
        self.layout_epoch = self.layout_epoch.wrapping_add(1);
        Ok(())
    }

    // ── Read accessors ──────────────────────────────────────────────────────

    #[must_use]
    pub fn all(&self) -> &[Desk] {
        &self.desks
    }

    /// Mutable borrow of a desk by id.  Returns `None` if no desk
    /// with that id exists.  Use this for non-lifecycle field mutations
    /// (e.g. bumping `last_active_at` on agent stream completion) that
    /// must not go through `set_active` / `add_below_active`.
    pub fn get_mut(&mut self, id: DeskId) -> Option<&mut Desk> {
        self.desks.iter_mut().find(|t| t.id == id)
    }

    /// Borrow the active workspace; `None` with no desk. O(N) lookup; the
    /// active access is on the hot path but desk counts are small.
    #[must_use]
    pub fn active(&self) -> Option<&Desk> {
        self.desks.iter().find(|t| Some(t.id) == self.active_id)
    }

    /// Mutably borrow the active workspace; `None` with no desk.
    pub fn active_mut(&mut self) -> Option<&mut Desk> {
        let active_id = self.active_id;
        self.desks.iter_mut().find(|t| Some(t.id) == active_id)
    }

    /// Identity of the currently-active desk; `None` with no desk.
    #[must_use]
    pub fn active_id(&self) -> Option<DeskId> {
        self.active_id
    }

    /// PRIVATE — position of the active desk inside `self.desks`.
    /// Used by the few internal mutators that genuinely need a position
    /// (`add_below_active` insert-site, `remove`
    /// active-shift cases). Public callers identify desks by id.
    fn active_idx_internal(&self) -> Option<usize> {
        self.desks.iter().position(|t| Some(t.id) == self.active_id)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.desks.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.desks.is_empty()
    }

    #[must_use]
    pub fn layout_epoch(&self) -> u64 {
        self.layout_epoch
    }

    #[must_use]
    pub fn next_pane_id(&self) -> u64 {
        self.next_pane_id
    }

    /// Window-bounds change is the one engine event that must reach EVERY
    /// workspace's [`PaneLayout`], not just the active one — each workspace
    /// caches `cached_window_bounds` for its pane rectangles. Without this
    /// fan-out, an inactive workspace's rectangles go stale across a resize.
    ///
    /// The per-workspace [`PaneLayout::on_window_resized`] is idempotent on
    /// no-change (early-return when `cached_window_bounds == Some(new)`), so
    /// the common case (bounds untouched, called every loop pass) is cheap. With
    /// `len() == 1` (a single workspace), the fan-out is
    /// equivalent to the route-through `active_mut().layout.on_window_resized`.
    ///
    /// Returns the merged per-pane dirty-reasons across all desks.
    /// Dirty flags are bitwise-ORed across desks — if the same `PaneId`
    /// somehow appeared in two desks (illegal under globally
    /// unique pane IDs but defensive), all bits survive. Last-wins via
    /// `extend()` would silently drop reasons; the OR-merge preserves them.
    /// Workspace state independence demands the fan-out.
    #[must_use]
    pub fn on_window_resized(&mut self, new_bounds: Rect) -> HashMap<PaneId, DirtyReasons> {
        let mut all_dirty = HashMap::new();
        for ws in &mut self.desks {
            for (pid, reasons) in ws.on_window_resized(new_bounds) {
                let entry = all_dirty.entry(pid).or_insert_with(DirtyReasons::empty);
                *entry |= reasons;
            }
        }
        all_dirty
    }

    /// Returns the chart pane id for the currently-active desk, or
    /// None with no desk or no chart pane inserted yet. Use this instead of
    /// caching the id on App, so desk switches always resolve to the correct
    /// pane.
    #[must_use]
    pub fn primary_chart_pane_id(&self) -> Option<PaneId> {
        self.active()?.primary_chart_pane_id
    }
}

/// The largest id a restore takes ([`Desk::from_record`]): past it the
/// counter has too little room before [`mint`] panics, where a workspace
/// mints one id per pane or split it ever made, so only a corrupt or edited
/// file holds one.
pub(crate) const MAX_RESTORED_ID: u32 = u32::MAX / 2;

/// `try_from` panics rather than silently truncating if the counter passes
/// `u32::MAX`: at >4B mints only a leak or a test bug gets there.
pub(crate) fn mint(next: &mut u64) -> u32 {
    let id = *next;
    *next += 1;
    u32::try_from(id).expect(
        "invariant: PaneId space exhausted (next_pane_id exceeds u32::MAX) — \
         at >4B mints over the workspace lifetime, this indicates a leak or test bug",
    )
}

#[cfg(test)]
mod tests {
    //! Unit tests — type construction + invariants: stack construction, ID
    //! minting, single-desk behavior, the chart pane and annotations.

    fn item(symbol: &str) -> taji_brokerage::Subject {
        format!("equity:{symbol}").parse().unwrap()
    }

    use super::*;
    use crate::pane_layout::PaneLayout;
    use tempfile::TempDir;

    /// An indicator watch as a `desk.json` written before product and table
    /// operands holds it.
    const PRE_M4_WATCH: &str = r#"{"id":"6f1c2a1e-0000-4000-8000-000000000001","symbol":"equity:SPY",
        "when":"crosses","of":{"indicator":{"name":"rsi@1","params":{"length":14},"plot":"rsi"}},
        "price":70.0,"interval":"D","session":"regular","added_utc":1,"state":"active","fires":[]}"#;

    #[test]
    fn a_watch_saved_before_m4_loads_with_no_tool_and_saves_as_it_was() {
        let watch: Watch = serde_json::from_str(PRE_M4_WATCH).expect("an old record loads");
        assert_eq!(watch.tool, None);
        let Trigger::Level { condition, .. } = &watch.trigger else {
            panic!("a level");
        };
        assert!(matches!(
            condition.operands(),
            [
                Some(Operand::Indicator { .. }),
                Some(Operand::Value(_)),
                None
            ]
        ));
        let saved = serde_json::to_value(&watch).unwrap();
        assert!(saved.get("tool").is_none(), "{saved}");
        let old: serde_json::Value = serde_json::from_str(PRE_M4_WATCH).unwrap();
        for (key, value) in old.as_object().unwrap() {
            assert_eq!(saved.get(key), Some(value), "{key}");
        }
    }

    #[test]
    fn a_watchs_tool_judgement_round_trips() {
        let mut watch: Watch = serde_json::from_str(PRE_M4_WATCH).unwrap();
        watch.tool = Some(ToolJudged {
            computed_utc: 1_700_000_000,
            held: true,
        });
        let back: Watch = serde_json::from_str(&serde_json::to_string(&watch).unwrap()).unwrap();
        assert_eq!(back.tool, watch.tool);
    }

    fn product() -> ProductColumn {
        ProductColumn {
            name: "fake.levels".into(),
            column: "call_wall".into(),
            words: [("rate_pct".to_string(), serde_json::json!(4.5))].into(),
            label: Some("Call wall".into()),
        }
    }

    fn tool() -> ToolColumn {
        ToolColumn {
            table: "t1".into(),
            column: "rank".into(),
            label: Some("Leaders · Rank".into()),
        }
    }

    #[test]
    fn each_operand_round_trips_as_itself() {
        let shapes = [
            (Operand::Value(70.0), serde_json::json!(70.0)),
            (Operand::Price(Spot::Price), serde_json::json!("price")),
            (
                Operand::Indicator {
                    indicator: Plot {
                        name: "rsi@1".into(),
                        params: serde_json::json!({"length": 14}),
                        plot: "rsi".into(),
                        title: None,
                    },
                },
                serde_json::json!({"indicator": {"name": "rsi@1", "params": {"length": 14}, "plot": "rsi"}}),
            ),
            (
                Operand::Product { product: product() },
                serde_json::json!({"product": {"name": "fake.levels", "column": "call_wall",
                    "words": {"rate_pct": 4.5}, "label": "Call wall"}}),
            ),
            (
                Operand::Tool { tool: tool() },
                serde_json::json!({"tool": {"table": "t1", "column": "rank", "label": "Leaders · Rank"}}),
            ),
        ];
        for (operand, json) in shapes {
            assert_eq!(serde_json::to_value(&operand).unwrap(), json);
            let back: Operand = serde_json::from_value(json.clone()).unwrap();
            assert_eq!(
                std::mem::discriminant(&back),
                std::mem::discriminant(&operand),
                "{json}"
            );
            assert_eq!(serde_json::to_value(&back).unwrap(), json);
        }
        let bare: Operand = serde_json::from_value(
            serde_json::json!({"product": {"name": "fake.levels", "column": "net"}}),
        )
        .unwrap();
        let Operand::Product { product } = bare else {
            panic!("a product");
        };
        assert!(product.words.is_empty() && product.label.is_none());
    }

    #[test]
    fn a_column_with_a_member_it_does_not_take_is_no_operand() {
        for json in [
            serde_json::json!({"product": {"name": "fake.levels", "column": "net", "symbol": "index:SPX"}}),
            serde_json::json!({"tool": {"table": "t1", "column": "rank", "symbol": "equity:SPY"}}),
            serde_json::json!({"tool": {"table": "t1"}}),
        ] {
            assert!(
                serde_json::from_value::<Operand>(json.clone()).is_err(),
                "{json}"
            );
        }
    }

    #[test]
    fn each_condition_round_trips_as_itself() {
        let rows = [
            serde_json::json!({"when": "crosses_up", "of": "price", "price": 50.0}),
            serde_json::json!({"when": "crosses_up", "of": {"indicator":
                {"name": "rsi@1", "params": {"length": 14}, "plot": "rsi"}}, "price": 50.0}),
            serde_json::json!({"when": "moving_up", "of": {"tool": {"table": "t1", "column": "rank"}},
                "value": 2.0, "bars": 3}),
            serde_json::json!({"when": "crosses", "price": 3.0}),
            serde_json::json!({"when": "entering_channel", "price": 3.0, "upper": 4.0}),
            serde_json::json!({"when": "moving_up_pct", "value": 3.0, "bars": 1}),
            serde_json::json!({"when": "crosses", "drawing": "6f1c2a1e-0000-4000-8000-000000000001",
                "shape": "horizontal_line"}),
        ];
        for json in rows {
            let condition: Condition = serde_json::from_value(json.clone()).expect("a condition");
            assert_eq!(serde_json::to_value(&condition).unwrap(), json);
        }
    }

    /// A row naming `of` is an indicator condition: one it does not parse
    /// as is refused with its own error, never read as a price.
    #[test]
    fn a_bad_of_answers_its_own_error() {
        let refused = |of| {
            let row = serde_json::json!({"symbol": "equity:SPY", "when": "crosses_up", "of": of,
                "price": 3, "interval": "D", "session": "regular"});
            serde_json::from_value::<Trigger>(row)
                .map(|trigger| format!("{trigger:?}"))
                .unwrap_err()
                .to_string()
        };
        let said = refused(serde_json::json!({"indicator": {"name": "rsi", "plot": "rsi"}}));
        assert!(said.contains("missing field `params`"), "{said}");
        let said = refused(serde_json::json!({"indicator":
            {"name": "rsi", "params": {"length": 14}, "plott": "rsi"}}));
        assert!(said.contains("unknown field `plott`"), "{said}");
    }

    #[test]
    fn each_watch_column_round_trips_as_itself() {
        let shapes = [
            (
                WatchColumn::Figure(WatchFigure::ChangePct),
                serde_json::json!("change_pct"),
            ),
            (
                WatchColumn::Product { product: product() },
                serde_json::json!({"product": {"name": "fake.levels", "column": "call_wall",
                    "words": {"rate_pct": 4.5}, "label": "Call wall"}}),
            ),
            (
                WatchColumn::Tool { tool: tool() },
                serde_json::json!({"tool": {"table": "t1", "column": "rank", "label": "Leaders · Rank"}}),
            ),
        ];
        for (column, json) in shapes {
            assert_eq!(serde_json::to_value(&column).unwrap(), json);
            let back: WatchColumn = serde_json::from_value(json.clone()).unwrap();
            assert_eq!(back, column, "{json}");
            assert_eq!(serde_json::to_value(&back).unwrap(), json);
        }
        let refused = |json| {
            serde_json::from_value::<WatchColumn>(json)
                .unwrap_err()
                .to_string()
        };
        assert!(refused(serde_json::json!("bid")).contains("unknown variant `bid`"));
        assert!(refused(serde_json::json!({"tool": {"table": "t1"}})).contains("column"));
        assert!(
            refused(serde_json::json!({"tool": {"table": "t1"}, "x": 1})).contains("single key")
        );
    }

    #[test]
    fn watchlists_saved_before_m4_load_their_figures() {
        let lists: Watchlists = serde_json::from_str(r#"{"columns":["volume","last"]}"#).unwrap();
        assert_eq!(
            lists.columns,
            [WatchFigure::Volume, WatchFigure::Last].map(WatchColumn::Figure)
        );
    }

    #[test]
    fn figures_keep_the_standard_order_then_added_columns_theirs_each_once() {
        let unlabelled = WatchColumn::Product {
            product: ProductColumn {
                label: None,
                ..product()
            },
        };
        let net = WatchColumn::Product {
            product: ProductColumn {
                column: "net".into(),
                ..product()
            },
        };
        let rank = WatchColumn::Tool { tool: tool() };
        let figure = WatchColumn::Figure;
        let ordered = WatchColumn::ordered(vec![
            net.clone(),
            figure(WatchFigure::Ext),
            rank.clone(),
            figure(WatchFigure::Last),
            unlabelled,
            net.clone(),
            figure(WatchFigure::Ext),
            WatchColumn::Product { product: product() },
        ])
        .unwrap();
        assert_eq!(
            ordered,
            [
                figure(WatchFigure::Last),
                figure(WatchFigure::Ext),
                net,
                rank,
                WatchColumn::Product { product: product() },
            ],
            "a label alone makes no new column"
        );
    }

    #[test]
    fn at_most_six_columns_are_added() {
        let added = |n: usize| -> Vec<WatchColumn> {
            (0..n)
                .map(|i| WatchColumn::Tool {
                    tool: ToolColumn {
                        table: format!("t{i}"),
                        column: "rank".into(),
                        label: None,
                    },
                })
                .collect()
        };
        let mut six = added(ADDED_MAX);
        six.push(six[0].clone());
        six.push(WatchColumn::Figure(WatchFigure::Last));
        assert_eq!(WatchColumn::ordered(six).unwrap().len(), ADDED_MAX + 1);
        assert_eq!(
            WatchColumn::ordered(added(ADDED_MAX + 1)).unwrap_err(),
            "at most 6 added columns"
        );
    }

    #[test]
    fn a_column_operand_reads_its_label_else_its_name() {
        assert_eq!(Operand::Product { product: product() }.words(), "Call wall");
        let bare = ToolColumn {
            label: None,
            ..tool()
        };
        assert_eq!(Operand::Tool { tool: bare }.words(), "rank");
    }

    #[test]
    fn a_view_pane_saved_before_log_loads_linear() {
        let pane: ViewPane =
            serde_json::from_str(r#"{"indicators":["rsi"],"share":1.0,"collapsed":true}"#)
                .expect("an old record loads");
        assert!(!pane.log && pane.collapsed && pane.indicators == ["rsi"]);
    }

    /// A switch drops the box always, and `legs` where the new symbol is no spread.
    #[test]
    fn a_switch_off_a_spread_drops_its_legs() {
        let spread = &"spread:buy:1:AAPL261012C00335000,sell:1:AAPL261012C00340000"
            .parse()
            .unwrap();
        let mut view = PaneView {
            box_size: Some(1.0),
            legs: true,
            ..PaneView::default()
        };
        view.switched(spread);
        assert_eq!((view.box_size, view.legs), (None, true));
        view.switched(&item("AAPL"));
        assert!(!view.legs);
    }

    #[test]
    fn a_pinned_provider_is_stored_as_its_wire_word() {
        let view = PaneView {
            provider: Some(taji_alpaca::provider()),
            ..PaneView::default()
        };
        let json = serde_json::to_value(&view).unwrap();
        assert_eq!(json["provider"], "alpaca");
        let back: PaneView = serde_json::from_value(json).unwrap();
        assert_eq!(back.provider, view.provider);
        assert_eq!(
            serde_json::to_value(PaneView::default()).unwrap()["provider"],
            serde_json::Value::Null
        );
    }

    #[test]
    fn a_layout_pinning_an_unregistered_provider_loads_its_wire_word() {
        const WORD: &str = "r10-absent-provider";
        assert!(taji_brokerage::ProviderId::from_wire(WORD).is_none());

        let record = crate::persist::LayoutRecord {
            layout: crate::persist::DeskLayoutRecord::Empty,
            popup: None,
            panes: Vec::new(),
            annotations: std::collections::BTreeMap::new(),
            agent_pane_provenance: std::collections::BTreeMap::new(),
            chart_pane_id: None,
            sync: Sync::default(),
            pane_views: std::collections::BTreeMap::from([(1, PaneView::default())]),
            popup_rect: None,
            layouts: crate::persist::LayoutSlot::first(),
            answers: Vec::new(),
        };
        let mut value = serde_json::to_value(&record).unwrap();
        value["paneViews"]["1"]["provider"] = serde_json::json!(WORD);
        let json = serde_json::to_string(&value).unwrap();
        assert!(taji_brokerage::ProviderId::from_wire(WORD).is_none());

        let loaded = crate::persist::decode(crate::persist::LAYOUT_SCHEMA_VERSION, &json)
            .expect("layout.json loads");
        assert_eq!(loaded.pane_views[&1].provider.map(|p| p.wire()), Some(WORD));

        value["paneViews"]["1"]["provider"] = serde_json::json!("Not An Id");
        let bad = serde_json::to_string(&value).unwrap();
        assert!(crate::persist::decode(crate::persist::LAYOUT_SCHEMA_VERSION, &bad).is_err());
    }

    fn fresh_pane_layout() -> (TempDir, PaneLayout) {
        let tmp = TempDir::new().expect("tempdir creation");
        let layout = PaneLayout::create();
        (tmp, layout)
    }

    // ── Bare-desk structural core — state-model tests ────
    //
    // `Empty` constructs and transitions to `Grid` on first insert.
    // Persistence round-trip lives in
    // `persist::tests::empty_layout_record_round_trips`.

    #[test]
    fn empty_desk_constructs() {
        let desk = Desk::new_with_layout(DeskLayout::Empty);
        assert!(desk.layout.is_empty());
        assert!(desk.layout.as_grid().is_none());
        assert_eq!(desk.primary_chart_pane_id, None);
    }

    #[test]
    fn an_empty_list_has_no_active_desk() {
        let stack = Desks::empty();
        assert!(stack.is_empty());
        assert!(stack.active().is_none());
        assert_eq!(stack.primary_chart_pane_id(), None);
    }

    /// `Empty` → `Grid` on first insert. Mirrors the `install_chart_pane_
    /// in_active_desk` bootstrap shim (`main.rs`): materialize
    /// `Grid(PaneLayout::create())`, then insert a pane exactly as any other creation path does.
    #[test]
    fn empty_transitions_to_grid_on_first_insert() {
        let mut desk = Desk::new_with_layout(DeskLayout::Empty);
        assert!(desk.layout.is_empty());

        desk.layout = DeskLayout::Grid(PaneLayout::create());
        let pane_id: PaneId = 1;
        desk.layout
            .as_grid_mut()
            .expect("just materialized Grid")
            .insert_pane_with(pane_id, |id| Box::new(splitter_test_pane(id)));

        assert!(!desk.layout.is_empty());
        let grid = desk.layout.as_grid().expect("now Grid");
        assert!(grid.pane(pane_id).is_some());
    }

    /// `resolve_extra_pane_binding`'s Tier 3 SPY-5m fallback is legitimate
    /// (not a tripped invariant) for an `Empty` desk — the state
    /// has no chart pane to clone a binding from.
    #[test]
    fn empty_desk_resolve_extra_pane_binding_falls_back_to_spy_default() {
        let desk = Desk::new_with_layout(DeskLayout::Empty);
        let binding = desk.resolve_extra_pane_binding();
        assert_eq!(binding.symbol, item("SPY"));
        assert_eq!(binding.timeframe, taji_types::Timeframe::FiveMinute);
    }

    // ── Birth: `set_layout` on an `Empty` desk ─────────────────────────
    //
    // `set_preset` alone refuses an `Empty` desk (a caller that is not
    // birth-aware keeps refusing); `birth_from_empty` then `set_preset` is
    // the grow-from-0 `dispatch_agent_pane`'s birth branch relies on.

    #[test]
    fn set_preset_alone_still_refuses_grow_from_empty() {
        let mut stack = Desks::empty();
        stack.add(Desk::new_with_layout(DeskLayout::Empty));
        assert!(stack.active().unwrap().layout.is_empty());

        let err = stack
            .set_preset(Preset::Single, |id| Box::new(splitter_test_pane(id)))
            .expect_err("a bare grow-from-0 with no birth-install still refuses");
        assert!(matches!(err, PaneLayoutError::NoActivePane));
        assert!(
            stack.active().unwrap().layout.is_empty(),
            "a refused apply must not have mutated the Empty desk"
        );
    }

    /// The birth pane keeps slot 0 through the grow.
    #[test]
    fn birth_from_empty_then_set_preset_grows_from_zero() {
        let mut stack = Desks::empty();
        stack.add(Desk::new_with_layout(DeskLayout::Empty));
        assert!(stack.active().unwrap().layout.is_empty());

        let birth_id = stack.mint_pane_id();
        stack.birth_from_empty(birth_id, |id| Box::new(splitter_test_pane(id)));

        assert!(!stack.active().unwrap().layout.is_empty());
        assert_eq!(
            stack.active().unwrap().primary_chart_pane_id,
            Some(birth_id),
            "birth installs the primary_chart_pane_id"
        );
        let grid = stack
            .active()
            .unwrap()
            .layout
            .as_grid()
            .expect("birth_from_empty materializes Grid");
        assert_eq!(grid.pane_ids(), vec![birth_id]);

        stack
            .set_preset(Preset::TwoCol, |id| Box::new(splitter_test_pane(id)))
            .expect("growing from the birthed single pane to TwoCol succeeds");

        let ids = stack
            .active()
            .unwrap()
            .layout
            .as_grid()
            .expect("still Grid")
            .pane_ids();
        assert_eq!(ids.len(), 2, "TwoCol holds 2 panes post-grow");
        assert_eq!(ids[0], birth_id, "the birth pane keeps slot 0");
    }

    // ── Group 1 — Stack construction (gate) ────────────────────

    #[test]
    fn new_stack_carries_one_desk() {
        let (_tmp, layout) = fresh_pane_layout();
        let mut stack = Desks::empty();
        stack.add(Desk::new(layout));

        assert_eq!(stack.len(), 1);
        // Active desk is the sole desk created at construction.
        assert_eq!(stack.active_id().unwrap(), stack.all()[0].id);
    }

    #[test]
    fn mint_pane_id_is_monotonic_within_u32_range() {
        let (_tmp, layout) = fresh_pane_layout();
        let mut stack = Desks::empty();
        stack.add(Desk::new(layout));

        let first = stack.mint_pane_id();
        let second = stack.mint_pane_id();
        let third = stack.mint_pane_id();
        assert_eq!(first, 1);
        assert_eq!(second, 2);
        assert_eq!(third, 3);
        // Stack-level counter advanced past the last mint.
        assert_eq!(stack.next_pane_id(), 4);
    }

    #[test]
    fn active_desk_id_invariant_holds_post_construction() {
        let (_tmp, layout) = fresh_pane_layout();
        let mut stack = Desks::empty();
        stack.add(Desk::new(layout));

        // The first desk added is the active one.
        assert_eq!(stack.active_id().unwrap(), stack.all()[0].id);
        assert!(!stack.is_empty());
    }

    // ── Group 4 — ID minting (uniqueness across many mints) ────────────────

    #[test]
    fn desk_id_uniqueness_across_1000_mints() {
        use std::collections::HashSet;
        let mut ids = HashSet::with_capacity(1000);
        for _ in 0..1000 {
            assert!(ids.insert(DeskId::new()), "duplicate DeskId minted");
        }
        assert_eq!(ids.len(), 1000);
    }

    #[test]
    fn desk_id_serde_round_trips_as_transparent_uuid_string() {
        let id = DeskId::new();
        let json = serde_json::to_string(&id).expect("serialize");
        // `#[serde(transparent)]` — emits the bare UUID string (with quotes
        // around it as a JSON string), NOT a wrapper object.
        assert!(json.starts_with('"') && json.ends_with('"'));
        assert!(
            !json.contains('{'),
            "transparent serde must not emit object wrapper"
        );
        let round_trip: DeskId = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(id, round_trip);
    }

    // ── Single-desk continuity ──────────────

    #[test]
    fn on_window_resized_single_desk_matches_route_through() {
        let (_tmp_a, layout_a) = fresh_pane_layout();
        let (_tmp_b, mut layout_b) = fresh_pane_layout();

        let mut stack = Desks::empty();
        stack.add(Desk::new(layout_a));
        let new_bounds = Rect {
            x: 0.0,
            y: 0.0,
            width: 1200.0,
            height: 800.0,
        };

        let stack_dirty = stack.on_window_resized(new_bounds);
        let route_dirty = layout_b.on_window_resized(new_bounds);

        // With one desk, the fan-out result is identical to the
        // route-through result on a fresh sibling layout (same starter
        // PaneLayout shape).
        assert_eq!(stack_dirty, route_dirty);
        // Active desk's cache is now current — second call with same
        // bounds returns empty (PaneLayout's idempotent early-return path).
        let second_call = stack.on_window_resized(new_bounds);
        assert!(
            second_call.is_empty(),
            "idempotent on no-change: cached_window_bounds tracked"
        );
    }

    #[test]
    fn on_window_resized_fans_out_to_all_desks() {
        let (_tmp_a, layout_a) = fresh_pane_layout();
        let (_tmp_b, layout_b) = fresh_pane_layout();

        let mut stack = Desks::empty();
        stack.add(Desk::new(layout_a));
        // Push a second desk directly, reaching into
        // the field to stage the multi-desk assertion.
        stack.desks.push(Desk::new(layout_b));
        assert_eq!(stack.len(), 2);

        let new_bounds = Rect {
            x: 0.0,
            y: 0.0,
            width: 1024.0,
            height: 768.0,
        };
        // First call propagates to both desks; second call is idempotent
        // for both (each PaneLayout's early-return absorbs the no-change path).
        let _ = stack.on_window_resized(new_bounds);
        let second_call = stack.on_window_resized(new_bounds);
        assert!(
            second_call.is_empty(),
            "every desk's cached_window_bounds must track the current window — \
             without fan-out, the inactive desk would still emit dirty reasons \
             on the second call (its cache lagged)"
        );
    }

    /// A pane that is no chart.
    fn splitter_test_pane(id: PaneId) -> SplitterTestPane {
        SplitterTestPane { id }
    }

    struct SplitterTestPane {
        id: PaneId,
    }

    impl taji_chart::Pane for SplitterTestPane {
        fn id(&self) -> PaneId {
            self.id
        }
        fn version(&self) -> u64 {
            1
        }
        fn handle_event(&mut self, _event: &taji_chart::PaneEvent) -> DirtyReasons {
            DirtyReasons::empty()
        }
        fn subscribes_to(&self, _: &taji_chart::PaneEvent) -> bool {
            false
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
        fn min_size(&self) -> taji_chart::MinSize {
            taji_chart::MinSize {
                width: taji_chart::AxisMin::Absolute(100.0),
                height: taji_chart::AxisMin::Absolute(100.0),
            }
        }
    }

    // ── Primary_chart_pane_id lift ────────────────
    //
    // `primary_chart_pane_id` lives on `Desk`, so the active desk's
    // chart pane is always discoverable after a desk switch.

    #[test]
    fn desk_primary_chart_pane_id_defaults_to_none() {
        let (_tmp, layout) = fresh_pane_layout();
        let desk = Desk::new(layout);
        assert!(desk.primary_chart_pane_id.is_none());
    }

    #[test]
    fn set_primary_chart_pane_id_writes_field() {
        let (_tmp, layout) = fresh_pane_layout();
        let mut desk = Desk::new(layout);
        let some_id: PaneId = 42;
        desk.set_primary_chart_pane_id(some_id);
        assert_eq!(desk.primary_chart_pane_id, Some(some_id));
    }

    #[test]
    fn primary_chart_pane_id_returns_active_desks_field() {
        let (_tmp_a, layout_a) = fresh_pane_layout();
        let (_tmp_b, layout_b) = fresh_pane_layout();
        let mut stack = Desks::empty();
        stack.add(Desk::new(layout_a));
        stack.desks.push(Desk::new(layout_b));

        let id_a: PaneId = 7;
        let id_b: PaneId = 99;
        stack.desks[0].set_primary_chart_pane_id(id_a);
        stack.desks[1].set_primary_chart_pane_id(id_b);

        // Active is the first-inserted desk by construction.
        assert_eq!(stack.primary_chart_pane_id(), Some(id_a));

        // Switch active to the second desk and re-check. Direct field
        // write avoids pulling in the `set_active` event-publish machinery
        // — the accessor's contract is "return the active desk's field",
        // not "fire focus changed."
        stack.active_id = Some(stack.desks[1].id);
        assert_eq!(stack.primary_chart_pane_id(), Some(id_b));
    }

    // ── `primary_chart_pane_id` maintenance on pane REMOVE ──
    //
    // The kernel `.expect()`s a live chart pane at `primary_chart_pane_id()`.
    // The *add* path maintained `primary_chart_pane_id`; the *remove* path
    // never did, so closing the primary chart pane dangled the id and
    // panicked. These guard the repoint + refuse behavior.

    fn chart_pane_box(id: PaneId) -> Box<dyn taji_chart::Pane> {
        use taji_chart::{ChartBinding, ChartEngine, ChartPane};
        use taji_types::Timeframe;
        Box::new(ChartPane::new(
            id,
            ChartEngine::new(800.0, 600.0),
            ChartBinding::new(item("AAPL"), Timeframe::FiveMinute),
        ))
    }

    /// A desk over `panes`, laid out by `preset`, with `primary` its chart pane.
    fn desk_of(
        preset: Preset,
        panes: Vec<(PaneId, Box<dyn taji_chart::Pane>)>,
        primary: PaneId,
    ) -> Desk {
        let mut layout = PaneLayout::create();
        let ids: Vec<PaneId> = panes.iter().map(|(id, _)| *id).collect();
        for (id, pane) in panes {
            layout.insert_pane_with(id, move |_| pane);
        }
        let mut split = 100;
        let tree = crate::tree::preset(preset, &ids, || {
            split += 1;
            split
        });
        let mut desk = Desk::new(layout);
        desk.set_workspace_layout(tree)
            .expect("the panes were inserted");
        desk.set_primary_chart_pane_id(primary);
        desk
    }

    #[test]
    fn closing_a_non_primary_pane_keeps_the_primary_chart_pane_id() {
        let mut desk = desk_of(
            Preset::ThreeCol,
            vec![
                (1, chart_pane_box(1)),
                (2, chart_pane_box(2)),
                (3, chart_pane_box(3)),
            ],
            2,
        );
        desk.focus(2).unwrap();
        desk.close_pane(3).unwrap();
        assert_eq!(
            desk.primary_chart_pane_id,
            Some(2),
            "not repointed to the first chart"
        );
    }

    #[test]
    fn closing_the_primary_chart_pane_repoints_to_the_first_surviving_chart() {
        let mut desk = desk_of(
            Preset::ThreeCol,
            vec![
                (1, Box::new(splitter_test_pane(1))),
                (2, chart_pane_box(2)),
                (3, chart_pane_box(3)),
            ],
            3,
        );
        desk.close_pane(3).unwrap();
        assert_eq!(desk.primary_chart_pane_id, Some(2));
        let grid = desk.layout.as_grid().unwrap();
        assert!(grid.chart_pane(2).is_some() && grid.pane(3).is_none());
    }

    /// The crate refuses no last chart: a layout of non-chart panes alone has
    /// no chart pane.
    #[test]
    fn closing_the_sole_chart_pane_leaves_no_chart_pane() {
        let mut desk = desk_of(
            Preset::TwoCol,
            vec![(1, chart_pane_box(1)), (2, Box::new(splitter_test_pane(2)))],
            1,
        );
        desk.close_pane(1).unwrap();
        assert_eq!(desk.primary_chart_pane_id, None);
        assert_eq!(desk.layout.as_grid().unwrap().pane_ids(), vec![2]);
    }

    // ── `Desk.annotations` per-(desk, symbol) storage ──

    /// A freshly-minted desk starts with an empty annotation map. The user
    /// has drawn nothing; the substrate is purely additive.
    #[test]
    fn desk_new_annotations_default_empty() {
        let (_tmp, layout) = fresh_pane_layout();
        let desk = Desk::new(layout);
        assert!(
            desk.annotations.is_empty(),
            "freshly-minted Desk must have an empty annotations map"
        );
    }

    /// Per-(desk, symbol) isolation: inserting an `AnnotationSet` into one
    /// desk must not leak into a sibling desk. Each desk owns an
    /// independent map (the storage partition is `(desk, symbol)`).
    #[test]
    fn annotations_are_per_desk_isolated() {
        let (_tmp_a, layout_a) = fresh_pane_layout();
        let (_tmp_b, layout_b) = fresh_pane_layout();
        let mut desk_a = Desk::new(layout_a);
        let desk_b = Desk::new(layout_b);

        let sym: taji_brokerage::Subject = "equity:AAPL".parse().unwrap();
        desk_a.annotations.insert(
            sym.clone(),
            taji_chart_objects::AnnotationSet::new(sym.clone()),
        );

        // Desk A has the set; desk B's map is untouched (independent maps).
        assert!(desk_a.annotations.contains_key(&sym));
        assert!(
            !desk_b.annotations.contains_key(&sym),
            "inserting into desk A must not populate desk B"
        );
        assert!(desk_b.annotations.is_empty());
    }

    /// An item is parsed once, upper-casing its key: a set inserted under
    /// `equity:aapl` is reachable as `equity:AAPL`.
    #[test]
    fn annotations_lookup_is_by_item() {
        let (_tmp, layout) = fresh_pane_layout();
        let mut desk = Desk::new(layout);
        let item = |text: &str| text.parse::<taji_brokerage::Subject>().unwrap();

        desk.annotations.insert(
            item("equity:aapl"),
            taji_chart_objects::AnnotationSet::new(item("equity:aapl")),
        );

        let found = desk.annotations.get(&item("equity:AAPL")).expect("the set");
        assert_eq!(found.symbol.to_string(), "equity:AAPL");
    }
}
